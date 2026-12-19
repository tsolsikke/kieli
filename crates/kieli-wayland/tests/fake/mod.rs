//! テストのための、偽のコンポジタ(`docs/stage2-design.md` の 9 の決定 6)。
//!
//! wayland-server で、`wl_seat`・`zwp_input_method_manager_v2`・`zwp_virtual_keyboard_manager_v1` だけを持つ。
//! 別のスレッドで動き、テストから命令(キーを送る、keymap を替える、接続を切る)を受け、kieli-wayland から
//! 届いた要求(virtual-keyboard の keymap・key・modifiers など)を記録して渡す。

#![allow(dead_code)]

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags};
use wayland_protocols_misc::zwp_input_method_v2::server::zwp_input_method_keyboard_grab_v2::{
    self, ZwpInputMethodKeyboardGrabV2,
};
use wayland_protocols_misc::zwp_input_method_v2::server::zwp_input_method_manager_v2::{
    self, ZwpInputMethodManagerV2,
};
use wayland_protocols_misc::zwp_input_method_v2::server::zwp_input_method_v2::{
    self, ZwpInputMethodV2,
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::server::zwp_virtual_keyboard_manager_v1::{
    self, ZwpVirtualKeyboardManagerV1,
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::server::zwp_virtual_keyboard_v1::{
    self, ZwpVirtualKeyboardV1,
};
use wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use wayland_server::protocol::wl_keyboard::{KeyState, KeymapFormat};
use wayland_server::protocol::wl_seat::{self, WlSeat};
use wayland_server::{
    Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, ListeningSocket, New,
};
use xkbcommon::xkb;

/// どれだけ待つか(kieli-wayland が動くのを待つ上限)。
pub const WAIT: Duration = Duration::from_secs(10);

/// 偽のコンポジタの作り。
#[derive(Debug, Clone)]
pub struct Config {
    /// input-method の global を見せる。
    pub input_method: bool,
    /// virtual-keyboard の global を見せる。
    pub virtual_keyboard: bool,
    /// `get_input_method` を断る(`unavailable` を送る。ほかの IME がつないでいるときのまね)。
    pub refuse: bool,
    /// grab へ送る keymap(終わりの NUL を含むバイト列)。
    pub keymap: Vec<u8>,
    /// grab へ送る repeat_info(1 秒あたりの回数、始めるまでのミリ秒)。
    pub repeat: (i32, i32),
}

impl Config {
    /// IME のためのソケットのまね(jp106 の keymap)。
    pub fn ime_socket() -> Self {
        Self {
            input_method: true,
            virtual_keyboard: true,
            refuse: false,
            keymap: keymap_bytes("jp106", "jp"),
            repeat: (25, 600),
        }
    }
}

/// テストから偽のコンポジタへの命令。
#[derive(Debug, Clone)]
pub enum Order {
    /// grab へキーを送る(evdev の番号、押したか)。
    Key(u32, bool),
    /// grab へ modifiers を送る。
    Modifiers(u32, u32, u32, u32),
    /// grab へ新しい keymap を送る。
    Keymap(Vec<u8>),
    /// grab へ、形式(`wl_keyboard` の keymap_format の数)と大きさを決めて keymap を送る(壊れた keymap のまね)。
    /// バイト列を書いた memfd を渡し、大きさは `size` を名乗る。
    KeymapRaw(u32, Vec<u8>, u32),
    /// クライアントの接続を切る(緊急解除と同じく、エラーを送らずに閉じる)。
    Disconnect,
    /// grab へ、キーの押下と解放の組を `count` 回続けて送る(evdev の番号)。
    Taps(u32, usize),
    /// true の間、クライアントから届く要求を読まない(kieli-wayland の送りを詰まらせる)。false で読み直す。
    Stall(bool),
    /// input method へ activate を送る(done は別に送る)。
    Activate,
    /// input method へ deactivate を送る(done は別に送る)。
    Deactivate,
    /// input method へ content_type(hint、purpose)を送る(done は別に送る)。
    ContentType(u32, u32),
    /// input method へ done を送る。
    Done,
}

/// kieli-wayland から届いたもの。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    /// `get_input_method`。
    InputMethod,
    /// `grab_keyboard`。
    Grab,
    /// `create_virtual_keyboard`。
    VirtualKeyboard,
    /// virtual-keyboard の keymap(届いた fd から読んだバイト列)。
    VirtualKeymap(Vec<u8>),
    /// virtual-keyboard の key(evdev の番号、state)。
    VirtualKey(u32, u32),
    /// virtual-keyboard の modifiers。
    VirtualModifiers(u32, u32, u32, u32),
    /// input method の commit_string。
    CommitString(String),
    /// input method の set_preedit_string(文字、cursor_begin、cursor_end)。
    Preedit(String, i32, i32),
    /// input method の commit(serial)。
    Commit(u32),
}

/// 動いている偽のコンポジタ。
pub struct Fake {
    pub socket: PathBuf,
    pub dir: PathBuf,
    orders: Sender<Order>,
    seen: Receiver<Seen>,
    thread: Option<JoinHandle<()>>,
    stop: Sender<()>,
}

impl Fake {
    /// 偽のコンポジタを起こす。ソケットは、テストごとの新しいディレクトリに置く。
    pub fn start(name: &str, config: Config) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join("fake-compositor")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("fake-ime");
        let listener = ListeningSocket::bind_absolute(socket.clone()).unwrap();
        let (orders, order_rx) = mpsc::channel();
        let (seen_tx, seen) = mpsc::channel();
        let (stop, stop_rx) = mpsc::channel();
        let thread = thread::spawn(move || serve(listener, config, order_rx, seen_tx, stop_rx));
        Self {
            socket,
            dir,
            orders,
            seen,
            thread: Some(thread),
            stop,
        }
    }

    pub fn order(&self, order: Order) {
        self.orders.send(order).unwrap();
    }

    /// 次に届いたものを待つ。
    pub fn next(&self) -> Seen {
        match self.seen.recv_timeout(WAIT) {
            Ok(seen) => seen,
            Err(RecvTimeoutError::Timeout) => panic!("kieli-wayland から何も届かない"),
            Err(RecvTimeoutError::Disconnected) => panic!("偽のコンポジタが止まった"),
        }
    }

    /// `duration` の間に届いたものを返す(届かなければ `None`)。
    pub fn next_within(&self, duration: Duration) -> Option<Seen> {
        self.seen.recv_timeout(duration).ok()
    }

    /// 少し待っても、何も届かないことを確かめる。
    pub fn nothing_for(&self, duration: Duration) {
        if let Ok(seen) = self.seen.recv_timeout(duration) {
            panic!("届かないはずのものが届いた: {seen:?}");
        }
    }

    /// kieli-wayland を、この偽のコンポジタにつなぐ形で起こす。
    pub fn spawn_kieli(&self, args: &[&str]) -> Kieli {
        self.spawn_kieli_with(args, &[])
    }

    /// `spawn_kieli` と同じ。環境変数 `envs` を足す。
    pub fn spawn_kieli_with(&self, args: &[&str], envs: &[(&str, &str)]) -> Kieli {
        let child = Command::new(env!("CARGO_BIN_EXE_kieli-wayland"))
            .args(args)
            .envs(envs.iter().copied())
            .env("WAYLAND_DISPLAY", &self.socket)
            .env("XDG_RUNTIME_DIR", &self.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        Kieli::new(child)
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// 動いている kieli-wayland。標準エラーは、別のスレッドで 1 行ずつ読む。
pub struct Kieli {
    child: Child,
    lines: Receiver<String>,
    all: Arc<Mutex<Vec<String>>>,
    reader: Option<JoinHandle<()>>,
}

impl Kieli {
    pub fn new(mut child: Child) -> Self {
        let stderr = child.stderr.take().unwrap();
        let (sender, lines) = mpsc::channel();
        let all = Arc::new(Mutex::new(Vec::new()));
        let kept = all.clone();
        let reader = thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                kept.lock().unwrap().push(line.clone());
                let _ = sender.send(line);
            }
        });
        Self {
            child,
            lines,
            all,
            reader: Some(reader),
        }
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// 標準エラーに `text` を含む行が出たか(待たない)。
    pub fn has_said(&self, text: &str) -> bool {
        while self.lines.try_recv().is_ok() {}
        self.all
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.contains(text))
    }

    /// 標準エラーに `text` を含む行が出るまで待つ。
    pub fn wait_for(&self, text: &str) {
        let deadline = Instant::now() + WAIT;
        while !self.has_said(text) {
            if Instant::now() > deadline {
                panic!("kieli-wayland が「{text}」を出さない");
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// 動いていれば true。
    pub fn is_running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    /// 使った CPU の時間(utime と stime の合計。単位はクロックのティック)。
    pub fn cpu_ticks(&self) -> u64 {
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", self.pid())).unwrap();
        // コマンドの名前の括弧の後ろから数える(14 番目が utime、15 番目が stime)。
        let fields: Vec<&str> = stat[stat.rfind(')').unwrap() + 2..].split(' ').collect();
        fields[11].parse::<u64>().unwrap() + fields[12].parse::<u64>().unwrap()
    }
}

/// kieli-wayland が終わるのを待ち、終わりの値と標準エラーを返す。終わらなければ止めて、テストを落とす。
pub fn wait_exit(mut kieli: Kieli) -> (Option<i32>, String) {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(status) = kieli.child.try_wait().unwrap() {
            if let Some(reader) = kieli.reader.take() {
                reader.join().unwrap();
            }
            let stderr = kieli.all.lock().unwrap().join("\n");
            return (status.code(), stderr);
        }
        if Instant::now() > deadline {
            let _ = kieli.child.kill();
            let _ = kieli.child.wait();
            let stderr = kieli.all.lock().unwrap().join("\n");
            panic!("kieli-wayland が終わらない。標準エラー:\n{stderr}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// xkb の名前から keymap を作り、終わりの NUL を付けたバイト列にする(Seinas が配るものと同じ形)。
pub fn keymap_bytes(model: &str, layout: &str) -> Vec<u8> {
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let keymap = xkb::Keymap::new_from_names(
        &context,
        "evdev",
        model,
        layout,
        "",
        None,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .expect("xkb のファイル(/usr/share/X11/xkb)が要る");
    let mut bytes = keymap
        .get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
        .into_bytes();
    bytes.push(0);
    bytes
}

struct State {
    config: Config,
    seen: Sender<Seen>,
    grab: Option<ZwpInputMethodKeyboardGrabV2>,
    input_method: Option<ZwpInputMethodV2>,
    serial: u32,
}

impl State {
    fn record(&self, seen: Seen) {
        let _ = self.seen.send(seen);
    }

    fn send_keymap(&self, grab: &ZwpInputMethodKeyboardGrabV2, bytes: &[u8]) {
        let fd = kieli_wayland::memfd::keymap_memfd(bytes).unwrap();
        grab.keymap(KeymapFormat::XkbV1, fd.as_fd(), bytes.len() as u32);
    }

    fn next_serial(&mut self) -> u32 {
        self.serial += 1;
        self.serial
    }
}

struct Data;

impl ClientData for Data {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}

fn serve(
    listener: ListeningSocket,
    config: Config,
    orders: Receiver<Order>,
    seen: Sender<Seen>,
    stop: Receiver<()>,
) {
    let mut display = Display::<State>::new().unwrap();
    let mut handle = display.handle();
    handle.create_global::<State, WlSeat, ()>(1, ());
    if config.input_method {
        handle.create_global::<State, ZwpInputMethodManagerV2, ()>(1, ());
    }
    if config.virtual_keyboard {
        handle.create_global::<State, ZwpVirtualKeyboardManagerV1, ()>(1, ());
    }
    let mut state = State {
        config,
        seen,
        grab: None,
        input_method: None,
        serial: 0,
    };
    let mut clients: Vec<Client> = Vec::new();
    let mut stalled = false;
    loop {
        if stop.try_recv().is_ok() {
            return;
        }
        while let Ok(Some(stream)) = listener.accept() {
            clients.push(handle.insert_client(stream, Arc::new(Data)).unwrap());
        }
        while let Ok(order) = orders.try_recv() {
            match order {
                Order::Key(key, pressed) => {
                    if let Some(grab) = state.grab.clone() {
                        let serial = state.next_serial();
                        let key_state = if pressed {
                            KeyState::Pressed
                        } else {
                            KeyState::Released
                        };
                        grab.key(serial, 0, key, key_state);
                    }
                }
                Order::Modifiers(depressed, latched, locked, group) => {
                    if let Some(grab) = state.grab.clone() {
                        let serial = state.next_serial();
                        grab.modifiers(serial, depressed, latched, locked, group);
                    }
                }
                Order::Keymap(bytes) => {
                    if let Some(grab) = state.grab.clone() {
                        state.send_keymap(&grab, &bytes);
                    }
                }
                Order::KeymapRaw(format, bytes, size) => {
                    if let Some(grab) = state.grab.clone() {
                        let fd = kieli_wayland::memfd::keymap_memfd(&bytes).unwrap();
                        grab.keymap(format.try_into().expect("keymap_format"), fd.as_fd(), size);
                    }
                }
                Order::Disconnect => {
                    for client in clients.drain(..) {
                        handle
                            .backend_handle()
                            .kill_client(client.id(), DisconnectReason::ConnectionClosed);
                        // wayland-backend は、届いたものがあるときにしか、切ったクライアントを片付けない
                        // (片付けるまでソケットが閉じない)。Seinas の reap_dead_clients と同じく、すぐ片付けさせる。
                        let _ = display
                            .backend()
                            .dispatch_single_client(&mut state, client.id());
                    }
                    state.grab = None;
                }
                Order::Taps(key, count) => {
                    if let Some(grab) = state.grab.clone() {
                        for _ in 0..count {
                            let serial = state.next_serial();
                            grab.key(serial, 0, key, KeyState::Pressed);
                            let serial = state.next_serial();
                            grab.key(serial, 0, key, KeyState::Released);
                        }
                    }
                }
                Order::Stall(on) => stalled = on,
                Order::Activate => {
                    if let Some(input_method) = &state.input_method {
                        input_method.activate();
                    }
                }
                Order::Deactivate => {
                    if let Some(input_method) = &state.input_method {
                        input_method.deactivate();
                    }
                }
                Order::ContentType(hint, purpose) => {
                    if let Some(input_method) = &state.input_method {
                        // hint と purpose の型(text-input-v3 の enum)は、数から作る。
                        input_method.content_type(
                            hint.try_into().expect("content_hint"),
                            purpose.try_into().expect("content_purpose"),
                        );
                    }
                }
                Order::Done => {
                    if let Some(input_method) = &state.input_method {
                        input_method.done();
                    }
                }
            }
        }
        if !stalled {
            display.dispatch_clients(&mut state).unwrap();
        }
        display.flush_clients().unwrap();
        let timeout = rustix::event::Timespec {
            tv_sec: 0,
            tv_nsec: 5_000_000,
        };
        if stalled {
            // 読まない間は、届いた要求で起こされないよう、待ち受けのソケットだけを待つ。
            let mut fds = [PollFd::new(&listener, PollFlags::IN)];
            let _ = rustix::event::poll(&mut fds, Some(&timeout));
        } else {
            let backend = display.backend().poll_fd();
            let mut fds = [
                PollFd::new(&listener, PollFlags::IN),
                PollFd::new(&backend, PollFlags::IN),
            ];
            let _ = rustix::event::poll(&mut fds, Some(&timeout));
        }
    }
}

fn read_fd(fd: OwnedFd, size: u32) -> Vec<u8> {
    let mut bytes = vec![0; size as usize];
    File::from(fd).read_exact_at(&mut bytes, 0).unwrap();
    bytes
}

impl GlobalDispatch<WlSeat, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WlSeat>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let seat = data_init.init(resource, ());
        seat.capabilities(wl_seat::Capability::Keyboard);
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlSeat,
        _: wl_seat::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl GlobalDispatch<ZwpInputMethodManagerV2, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ZwpInputMethodManagerV2>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZwpInputMethodManagerV2, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpInputMethodManagerV2,
        request: zwp_input_method_manager_v2::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let zwp_input_method_manager_v2::Request::GetInputMethod { input_method, .. } = request {
            let input_method = data_init.init(input_method, ());
            state.record(Seen::InputMethod);
            if state.config.refuse {
                input_method.unavailable();
            } else {
                state.input_method = Some(input_method);
            }
        }
    }
}

impl Dispatch<ZwpInputMethodV2, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpInputMethodV2,
        request: zwp_input_method_v2::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwp_input_method_v2::Request::GrabKeyboard { keyboard } => {
                let grab = data_init.init(keyboard, ());
                state.record(Seen::Grab);
                // 断った IME の grab には、何も送らない(Seinas も、断った IME の要求を捨てる)。
                if !state.config.refuse {
                    let bytes = state.config.keymap.clone();
                    state.send_keymap(&grab, &bytes);
                    let (rate, delay) = state.config.repeat;
                    grab.repeat_info(rate, delay);
                    state.grab = Some(grab);
                }
            }
            zwp_input_method_v2::Request::CommitString { text } => {
                state.record(Seen::CommitString(text));
            }
            zwp_input_method_v2::Request::SetPreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => state.record(Seen::Preedit(text, cursor_begin, cursor_end)),
            zwp_input_method_v2::Request::Commit { serial } => state.record(Seen::Commit(serial)),
            _ => {}
        }
    }
}

impl Dispatch<ZwpInputMethodKeyboardGrabV2, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ZwpInputMethodKeyboardGrabV2,
        _: zwp_input_method_keyboard_grab_v2::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl GlobalDispatch<ZwpVirtualKeyboardManagerV1, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ZwpVirtualKeyboardManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZwpVirtualKeyboardManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpVirtualKeyboardManagerV1,
        request: zwp_virtual_keyboard_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let zwp_virtual_keyboard_manager_v1::Request::CreateVirtualKeyboard { id, .. } = request
        {
            data_init.init(id, ());
            state.record(Seen::VirtualKeyboard);
        }
    }
}

impl Dispatch<ZwpVirtualKeyboardV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpVirtualKeyboardV1,
        request: zwp_virtual_keyboard_v1::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwp_virtual_keyboard_v1::Request::Keymap { fd, size, .. } => {
                state.record(Seen::VirtualKeymap(read_fd(fd, size)));
            }
            zwp_virtual_keyboard_v1::Request::Key { key, state: s, .. } => {
                state.record(Seen::VirtualKey(key, s));
            }
            zwp_virtual_keyboard_v1::Request::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            } => state.record(Seen::VirtualModifiers(
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            )),
            _ => {}
        }
    }
}

/// 標準エラーの行が、どれも kieli-wayland の決まった文(と、OS のエラーの種類)だけであることを確かめる
/// (C14。入力の中身をログに出さない)。
pub fn assert_only_known_messages(stderr: &str) {
    let known: Vec<&str> = kieli_wayland::log::Message::ALL
        .iter()
        .map(|message| message.text())
        .collect();
    for line in stderr.lines() {
        let body = line
            .strip_prefix("kieli-wayland: ")
            .unwrap_or_else(|| panic!("決まった形でない行: {line}"));
        let text = match body.rfind(" (") {
            Some(at) if body.ends_with(')') && !known.contains(&body) => &body[..at],
            _ => body,
        };
        assert!(known.contains(&text), "決まった文でない行: {line}");
    }
}
