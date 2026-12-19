//! コンポジタにつなぎ、input method・keyboard の grab・virtual-keyboard を扱う(`docs/stage2-design.md` の 2)。
//!
//! grab で受けたキーを keymap で kieli-core の Event にし、入力文脈がアクティブなら kieli-core で変換して、
//! 未確定文字と確定を input-method の要求で送る。消費しなかったキーは、virtual-keyboard でアプリへ戻す
//! (入力文脈と kieli-core のつなぎは [`crate::ime`])。
//! keymap は xkbcommon で解釈し、届いたバイト列を自分の memfd に写して virtual-keyboard へ渡す。
//! 送りが詰まったときの扱い(2.5)と、押下と離しの配り先の記録(2.2)を持つ。

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::time::Instant;

use kieli_core::{Event, OutcomeKind};

use rustix::event::PollFlags;
use wayland_client::backend::WaylandError;
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_keyboard::{KeyState, KeymapFormat};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, DispatchError, EventQueue, QueueHandle, WEnum};
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_keyboard_grab_v2::{
    self, ZwpInputMethodKeyboardGrabV2,
};
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_manager_v2::ZwpInputMethodManagerV2;
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_v2::{
    self, ZwpInputMethodV2,
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;

use crate::exit::Exit;
use crate::ime::{Ime, Request};
use crate::keymap::{Keyboard, KeymapError};
use crate::log::{Message, log, log_io};
use crate::memfd;
use crate::repeat::{self, RepeatInfo, Repeater};
use crate::routes::{KeyRoutes, Route};
use crate::signals::{self, StopSignal};
use crate::switch::SwitchKeys;
use crate::wait::{self, SystemPoller, Waited, Waiting};

/// 送り待ちの量の上限の既定値(バイト。最後に送り終えてから、Kieli が出した要求の大きさの合計)。
///
/// virtual-keyboard の key の要求(20 バイト)で約 3,300 個、人が打つ速さ(1 秒に 10 回の押下と解放)で
/// 約 160 秒ぶん。ここまでコンポジタが読まなければ、止まっていると見なして終わる。
pub const DEFAULT_MAX_PENDING_BYTES: usize = 64 * 1024;

pub use crate::wait::{DEFAULT_RETRY_INTERVAL, SendWait};

/// 起動のときの設定。
#[derive(Debug, Clone)]
pub struct Options {
    /// 切り替えのキーの割り当て。`None` なら、受け取った keymap に合わせた既定([`SwitchKeys::default_for`])。
    pub switch_keys: Option<SwitchKeys>,
    /// 送り残しがあるときの待ち方。`None` なら、POLLOUT を待ち、poll が POLLOUT を受け付けなければ(EINVAL)、
    /// 1 度だけ retry へ切り替える(`docs/stage2-design.md` の 8.3)。
    pub send_wait: Option<SendWait>,
    /// 送り待ちの量の上限(バイト)。
    pub max_pending_bytes: usize,
    /// テストのときだけ使う:SIGUSR1 に何もしない処理を入れる(EINTR の確かめ。`docs/stage2-design.md` の 4.4)。
    pub noop_sigusr1: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            switch_keys: None,
            send_wait: None,
            max_pending_bytes: DEFAULT_MAX_PENDING_BYTES,
            noop_sigusr1: false,
        }
    }
}

/// keymap を読めなかったときのログの文。`pread` が無い(ENOSYS)ときは、それと分かる文にする。
fn unreadable_keymap_message(error: &io::Error) -> Message {
    if error.raw_os_error() == Some(libc::ENOSYS) {
        Message::KeymapPreadUnsupported
    } else {
        Message::KeymapUnreadable
    }
}

/// 要求の大きさ(バイト。Wayland のメッセージの頭の 8 バイトと、fd でない引数 1 つにつき 4 バイト)。
const KEY_REQUEST_BYTES: usize = 8 + 3 * 4;
const MODIFIERS_REQUEST_BYTES: usize = 8 + 4 * 4;
const KEYMAP_REQUEST_BYTES: usize = 8 + 2 * 4;
const COMMIT_REQUEST_BYTES: usize = 8 + 4;

/// 文字列を 1 つ持つ要求の大きさ(長さの 4 バイトと、終わりの NUL を含めて 4 バイトにそろえた文字列)。
fn string_request_bytes(text: &str, other_args: usize) -> usize {
    8 + 4 + (text.len() + 1).div_ceil(4) * 4 + other_args * 4
}

/// `WAYLAND_DISPLAY` のコンポジタにつないで、終わるまで動く。
pub fn run(options: Options) -> Exit {
    let connection = match Connection::connect_to_env() {
        Ok(connection) => connection,
        Err(_) => {
            log(Message::CannotConnect);
            return Exit::CannotConnect;
        }
    };
    log(Message::Connected);
    let installed = signals::install().and_then(|()| {
        if options.noop_sigusr1 {
            signals::install_noop_sigusr1()
        } else {
            Ok(())
        }
    });
    if let Err(error) = installed {
        log_io(Message::SignalsNotInstalled, &error);
        return Exit::Failure;
    }
    let mut queue = connection.new_event_queue();
    let handle = queue.handle();
    let display = connection.display();
    display.get_registry(&handle, ());
    // registry の global が出そろったことを、sync の返事で知る(中で待つ roundtrip は使わない)。
    display.sync(&handle, ());
    let mut state = State::new(options);
    event_loop(&connection, &mut queue, &mut state)
}

/// grab のキーの扱い。
struct State {
    options: Options,
    exit: Option<Exit>,
    seat: Option<WlSeat>,
    input_method_manager: Option<ZwpInputMethodManagerV2>,
    virtual_keyboard_manager: Option<ZwpVirtualKeyboardManagerV1>,
    input_method: Option<ZwpInputMethodV2>,
    virtual_keyboard: Option<ZwpVirtualKeyboardV1>,
    keyboard: Option<Keyboard>,
    /// 今の keymap で使う切り替えのキーの割り当て。
    switch_keys: SwitchKeys,
    /// virtual-keyboard へ渡した keymap の memfd。flush し終えるまで閉じない。
    sent_keymap: Option<OwnedFd>,
    /// 押したキーの配り先。
    routes: KeyRoutes,
    /// 最後に送り終えてから出した要求の大きさの合計(送り待ちの量の上の見積もり)。
    pending_bytes: usize,
    /// 送りが詰まっている(flush が「今は送れない」を返した)。
    stalled: bool,
    /// 今の待ち方。
    waiting: Waiting,
    /// 入力文脈と、seat の入力モード(done の数も持つ)。
    ime: Ime,
    /// IME が消費したキーの繰り返し。
    repeater: Repeater,
}

impl State {
    fn new(options: Options) -> Self {
        let waiting = Waiting {
            mode: options.send_wait.unwrap_or(SendWait::PollOut),
            explicit: options.send_wait.is_some(),
        };
        Self {
            options,
            exit: None,
            seat: None,
            input_method_manager: None,
            virtual_keyboard_manager: None,
            input_method: None,
            virtual_keyboard: None,
            keyboard: None,
            switch_keys: SwitchKeys::none(),
            sent_keymap: None,
            routes: KeyRoutes::default(),
            pending_bytes: 0,
            stalled: false,
            waiting,
            ime: Ime::new(),
            repeater: Repeater::default(),
        }
    }

    fn finish(&mut self, exit: Exit) {
        if self.exit.is_none() {
            self.exit = Some(exit);
        }
    }

    /// global が出そろったら、input method を頼み、keyboard を grab する。
    fn start(&mut self, handle: &QueueHandle<Self>) {
        let (Some(seat), Some(manager)) = (&self.seat, &self.input_method_manager) else {
            log(if self.seat.is_none() {
                Message::NoSeat
            } else {
                Message::NoInputMethodGlobal
            });
            self.finish(Exit::NotAnInputMethodSocket);
            return;
        };
        if self.virtual_keyboard_manager.is_none() {
            log(Message::NoVirtualKeyboardGlobal);
            self.finish(Exit::NotAnInputMethodSocket);
            return;
        }
        let input_method = manager.get_input_method(seat, handle, ());
        input_method.grab_keyboard(handle, ());
        self.input_method = Some(input_method);
        // virtual-keyboard は、grab の keymap が届いてから作る。IME として受け入れられなかったとき(unavailable)、
        // Seinas は grab の要求を捨てるので keymap は届かず、認可の無い virtual-keyboard を作らずに済む。
    }

    /// grab で keymap が届いた。
    fn on_keymap(
        &mut self,
        handle: &QueueHandle<Self>,
        format: WEnum<KeymapFormat>,
        fd: OwnedFd,
        size: u32,
    ) {
        if format != WEnum::Value(KeymapFormat::XkbV1) {
            log(Message::KeymapNotXkb);
            self.finish(Exit::Failure);
            return;
        }
        let bytes = match memfd::read_keymap(fd, size as usize) {
            Ok(bytes) => bytes,
            Err(error) => {
                match unreadable_keymap_message(&error) {
                    Message::KeymapUnreadable => log_io(Message::KeymapUnreadable, &error),
                    message => log(message),
                }
                self.finish(Exit::Failure);
                return;
            }
        };
        let keyboard = match Keyboard::from_bytes(bytes) {
            Ok(keyboard) => keyboard,
            Err(KeymapError::NotUtf8 | KeymapError::Rejected) => {
                log(Message::KeymapRejected);
                self.finish(Exit::Failure);
                return;
            }
        };
        let copy = match memfd::keymap_memfd(keyboard.bytes()) {
            Ok(fd) => fd,
            Err(error) => {
                log_io(Message::KeymapCopyFailed, &error);
                self.finish(Exit::Failure);
                return;
            }
        };
        let switch_keys = match &self.options.switch_keys {
            Some(keys) => keys.clone(),
            None => SwitchKeys::default_for(&keyboard),
        };
        if !switch_keys.any_in(&keyboard) {
            log(Message::NoSwitchKeys);
        }
        self.switch_keys = switch_keys;
        let first = self.virtual_keyboard.is_none();
        let virtual_keyboard = match (
            &self.virtual_keyboard,
            &self.seat,
            &self.virtual_keyboard_manager,
        ) {
            (Some(virtual_keyboard), _, _) => virtual_keyboard.clone(),
            (None, Some(seat), Some(manager)) => {
                let virtual_keyboard = manager.create_virtual_keyboard(seat, handle, ());
                self.virtual_keyboard = Some(virtual_keyboard.clone());
                virtual_keyboard
            }
            _ => return,
        };
        virtual_keyboard.keymap(
            KeymapFormat::XkbV1.into(),
            copy.as_fd(),
            keyboard.bytes().len() as u32,
        );
        self.queued(KEYMAP_REQUEST_BYTES);
        // fd は、送った要求を flush し終えるまで閉じない(event_loop が flush の後に閉じる)。
        self.sent_keymap = Some(copy);
        self.keyboard = Some(keyboard);
        // keymap が替わったら、繰り返しを止める。
        self.repeater.stop();
        if first {
            log(Message::Ready);
        }
    }

    /// grab でキーが届いた。押下は kieli-core へ渡し、消費しなかったものを virtual-keyboard で戻す。
    /// 離したことは、押したときと同じ先へ配る。
    fn on_key(&mut self, time: u32, key: u32, state: WEnum<KeyState>) {
        let Some(virtual_keyboard) = self.virtual_keyboard.clone() else {
            return;
        };
        match state {
            WEnum::Value(KeyState::Pressed) => {
                let event = self
                    .keyboard
                    .as_ref()
                    .and_then(|keyboard| keyboard.translate(key, &self.switch_keys));
                let (route, requests) = self.ime.key_press(event);
                self.routes.press(key, route);
                // 始めるのは、消費して、繰り返してよい操作で、未確定文字が変わったときだけ(3.7)。ほかのキーを押したら止める。
                let repeats = route == Route::Consumed
                    && event.as_ref().is_some_and(repeat::repeatable)
                    && self.ime.last_kind() == Some(OutcomeKind::Updated)
                    && self
                        .keyboard
                        .as_ref()
                        .is_some_and(|keyboard| keyboard.repeats(key));
                match event {
                    Some(event) if repeats => self.repeater.start(key, event, Instant::now()),
                    _ => self.repeater.stop(),
                }
                self.send(&requests, |this| {
                    virtual_keyboard.key(time, key, KeyState::Pressed.into());
                    this.queued(KEY_REQUEST_BYTES);
                });
            }
            WEnum::Value(KeyState::Released) => {
                if self.repeater.key() == Some(key) {
                    self.repeater.stop();
                }
                match self.routes.release(key) {
                    Some(Route::Application) => {
                        virtual_keyboard.key(time, key, KeyState::Released.into());
                        self.queued(KEY_REQUEST_BYTES);
                    }
                    // 消費した押下の「離した」と、押したことを覚えていないキーの「離した」は、どこへも渡さない。
                    Some(Route::Consumed) | None => {}
                }
            }
            _ => {}
        }
    }

    /// 繰り返しの締切が来ていれば、1 回繰り返す(`docs/stage2-design.md` の 3.7)。
    ///
    /// 今の XKB の状態で Event を作り直し、前の判定([`repeat::repeatable`])が偽なら、適用せずに止める。
    /// 適用した結果が、消費して未確定文字が変わったもの(`Updated`)でなければ止める。どの場合も、キーはアプリへ渡さない
    /// (押下と「離した」の配り先は、押したときの記録のまま)。
    fn repeat_due(&mut self, now: Instant) {
        let Some(key) = self.repeater.due(now) else {
            return;
        };
        let Some(event) = self.repeat_event(key).filter(repeat::repeatable) else {
            self.repeater.stop();
            return;
        };
        let (route, requests) = self.ime.key_press(Some(event));
        let requests: Vec<Request> = requests
            .into_iter()
            .filter(|request| *request != Request::ForwardKey)
            .collect();
        self.send(&requests, |_| {});
        if route != Route::Consumed || self.ime.last_kind() != Some(OutcomeKind::Updated) {
            self.repeater.stop();
        }
    }

    /// 繰り返すキーの Event を、今の XKB の状態(修飾キーを含む)で作り直す(決定 9 の案 Y)。
    fn repeat_event(&self, key: u32) -> Option<Event> {
        self.keyboard.as_ref()?.translate(key, &self.switch_keys)
    }

    /// 要求を、並んだ順に送る。[`Request::ForwardKey`] では `forward` を呼ぶ。
    fn send(&mut self, requests: &[Request], mut forward: impl FnMut(&mut Self)) {
        for request in requests {
            match request {
                Request::CommitString(text) => {
                    if let Some(input_method) = &self.input_method {
                        input_method.commit_string(text.clone());
                    }
                    self.queued(string_request_bytes(text, 0));
                }
                Request::SetPreedit(text) => {
                    if let Some(input_method) = &self.input_method {
                        // カーソルは未確定文字の終わり(UTF-8 のバイト。上限が 1,024 バイトなので i32 に収まる)。
                        let end = text.len() as i32;
                        input_method.set_preedit_string(text.clone(), end, end);
                    }
                    self.queued(string_request_bytes(text, 2));
                }
                Request::Commit(serial) => {
                    if let Some(input_method) = &self.input_method {
                        input_method.commit(*serial);
                    }
                    self.queued(COMMIT_REQUEST_BYTES);
                }
                Request::ForwardKey => forward(self),
            }
        }
    }

    fn on_modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        if let Some(keyboard) = &mut self.keyboard {
            keyboard.update_modifiers(depressed, latched, locked, group);
        }
        if let Some(virtual_keyboard) = self.virtual_keyboard.clone() {
            virtual_keyboard.modifiers(depressed, latched, locked, group);
            self.queued(MODIFIERS_REQUEST_BYTES);
        }
    }

    /// 要求を 1 つ出した。送り待ちの量が上限を越えたら、終わる。
    fn queued(&mut self, bytes: usize) {
        self.pending_bytes = self.pending_bytes.saturating_add(bytes);
        if self.pending_bytes > self.options.max_pending_bytes {
            if self.exit.is_none() {
                log(Message::SendQueueFull);
            }
            self.finish(Exit::Stalled);
        }
    }

    /// flush の結果を覚える。送り終えたら true、まだ送り残しがあれば false。
    fn flushed(&mut self, result: Result<(), WaylandError>) -> Result<bool, WaylandError> {
        match result {
            Ok(()) => {
                if self.stalled {
                    log(Message::SendResumed);
                    self.stalled = false;
                }
                self.pending_bytes = 0;
                // keymap の fd は、flush し終えたので閉じてよい。
                self.sent_keymap = None;
                Ok(true)
            }
            Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => {
                if !self.stalled {
                    log(Message::SendStalled);
                    self.stalled = true;
                }
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
}

/// 自分で poll を回すイベントループ(`docs/stage2-design.md` の 2.5)。
///
/// - 送り残しが無いときは、ソケットの POLLIN だけを、期限なしで待つ。
/// - 送り残しがあるときは、[`SendWait::PollOut`] なら POLLOUT も待ち、[`SendWait::Retry`] なら期限つきで
///   POLLIN だけを待って、起きるたびに flush を試し直す(待ち方の決まりは [`wait::wait`])。
/// - SIGTERM・SIGINT が届いたら、回の初めか、poll が EINTR で戻ったときに気づいて、終わる。
fn event_loop(connection: &Connection, queue: &mut EventQueue<State>, state: &mut State) -> Exit {
    let mut poller = SystemPoller;
    loop {
        if let Some(signal) = signals::received() {
            return stopped(signal);
        }
        if let Err(error) = queue.dispatch_pending(state) {
            return dispatch_failed(error);
        }
        if let Some(exit) = state.exit {
            // 終わる前に、送れるものは送っておく(切れていれば何もしない)。
            let _ = connection.flush();
            return exit;
        }
        let sent = match state.flushed(connection.flush()) {
            Ok(sent) => sent,
            Err(error) => return wayland_failed(error),
        };
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let deadline = state.repeater.deadline();
        let waited = {
            let fd = guard.connection_fd();
            wait::wait(
                &mut poller,
                fd,
                sent,
                &mut state.waiting,
                deadline,
                signals::received,
            )
        };
        let ready = match waited {
            Waited::Ready(ready) => ready,
            Waited::Stop(signal) => return stopped(signal),
            Waited::Failed(error) => {
                log_io(Message::PollFailed, &error.into());
                return Exit::Failure;
            }
        };
        if ready.intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR) {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return wayland_failed(error),
            }
        } else {
            drop(guard);
        }
        state.repeat_due(Instant::now());
    }
}

/// シグナルで終わる。未確定文字は持ち越さない(今は未確定文字が無い)。
fn stopped(signal: StopSignal) -> Exit {
    log(match signal {
        StopSignal::Term => Message::StoppedBySigterm,
        StopSignal::Int => Message::StoppedBySigint,
    });
    Exit::Stopped
}

fn dispatch_failed(error: DispatchError) -> Exit {
    match error {
        DispatchError::Backend(error) => wayland_failed(error),
        DispatchError::BadMessage { .. } => {
            log(Message::ProtocolError);
            Exit::Failure
        }
    }
}

fn wayland_failed(error: WaylandError) -> Exit {
    match error {
        WaylandError::Io(error) => {
            log_io(Message::Disconnected, &error);
            Exit::Disconnected
        }
        WaylandError::Protocol(_) => {
            log(Message::ProtocolError);
            Exit::Failure
        }
    }
}

impl Dispatch<WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name, interface, ..
        } = event
        {
            match interface.as_str() {
                "wl_seat" if state.seat.is_none() => {
                    state.seat = Some(registry.bind(name, 1, handle, ()));
                }
                "zwp_input_method_manager_v2" if state.input_method_manager.is_none() => {
                    state.input_method_manager = Some(registry.bind(name, 1, handle, ()));
                }
                "zwp_virtual_keyboard_manager_v1" if state.virtual_keyboard_manager.is_none() => {
                    state.virtual_keyboard_manager = Some(registry.bind(name, 1, handle, ()));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<WlCallback, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            state.start(handle);
        }
    }
}

impl Dispatch<ZwpInputMethodV2, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_input_method_v2::Event::Unavailable => {
                log(Message::Unavailable);
                state.finish(Exit::Unavailable);
            }
            // 入力文脈が替わったら、繰り返しを止める。
            zwp_input_method_v2::Event::Activate => {
                state.repeater.stop();
                state.ime.activate();
            }
            zwp_input_method_v2::Event::Deactivate => {
                state.repeater.stop();
                state.ime.deactivate();
            }
            zwp_input_method_v2::Event::ContentType { hint, purpose } => {
                state.ime.content_type(u32::from(hint), u32::from(purpose));
            }
            zwp_input_method_v2::Event::Done => {
                let requests = state.ime.done();
                state.send(&requests, |_| {});
            }
            // surrounding_text・text_change_cause は、今は使わない。
            _ => {}
        }
    }
}

impl Dispatch<ZwpInputMethodKeyboardGrabV2, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwpInputMethodKeyboardGrabV2,
        event: zwp_input_method_keyboard_grab_v2::Event,
        _: &(),
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        match event {
            zwp_input_method_keyboard_grab_v2::Event::Keymap { format, fd, size } => {
                state.on_keymap(handle, format, fd, size);
            }
            zwp_input_method_keyboard_grab_v2::Event::Key {
                time,
                key,
                state: key_state,
                ..
            } => state.on_key(time, key, key_state),
            zwp_input_method_keyboard_grab_v2::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => state.on_modifiers(mods_depressed, mods_latched, mods_locked, group),
            zwp_input_method_keyboard_grab_v2::Event::RepeatInfo { rate, delay } => {
                let valid = state.repeater.set_info(RepeatInfo { rate, delay });
                if !valid {
                    log(Message::RepeatInfoInvalid);
                }
            }
            _ => {}
        }
    }
}

wayland_client::delegate_noop!(State: ignore WlSeat);
wayland_client::delegate_noop!(State: ZwpInputMethodManagerV2);
wayland_client::delegate_noop!(State: ZwpVirtualKeyboardManagerV1);
wayland_client::delegate_noop!(State: ZwpVirtualKeyboardV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_pread_has_its_own_message() {
        let enosys = io::Error::from_raw_os_error(libc::ENOSYS);
        assert_eq!(
            unreadable_keymap_message(&enosys),
            Message::KeymapPreadUnsupported
        );
        let short = io::Error::from(io::ErrorKind::UnexpectedEof);
        assert_eq!(unreadable_keymap_message(&short), Message::KeymapUnreadable);
    }
}
