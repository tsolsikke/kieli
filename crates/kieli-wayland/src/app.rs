//! コンポジタにつなぎ、input method・keyboard の grab・virtual-keyboard を扱う(`docs/stage2-design.md` の 2)。
//!
//! 今(第 2 段階の 2-1・2-2)は、変換をせず、grab で受けたキーを全部そのまま virtual-keyboard でアプリへ戻す。
//! keymap は xkbcommon で解釈し、届いたバイト列を自分の memfd に写して virtual-keyboard へ渡す。

use std::collections::HashSet;
use std::io;
use std::os::fd::{AsFd, OwnedFd};

use rustix::event::{PollFd, PollFlags};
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
use crate::keymap::{Keyboard, KeymapError};
use crate::log::{Message, log, log_io};
use crate::memfd;
use crate::switch::SwitchKeys;

/// 起動のときの設定。
#[derive(Debug, Clone)]
pub struct Options {
    /// 切り替えのキーの割り当て。`None` なら、受け取った keymap に合わせた既定([`SwitchKeys::default_for`])。
    pub switch_keys: Option<SwitchKeys>,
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
    /// virtual-keyboard でアプリへ「押した」を渡したキー(evdev の番号)。「離した」は、ここにあるものだけ渡す。
    forwarded: HashSet<u32>,
    /// 受けた done の数(commit の serial)。
    done_count: u32,
    /// grab の repeat_info(1 秒あたりの回数、始めるまでのミリ秒)。繰り返しは 2-4 で入れる。
    repeat_info: Option<(i32, i32)>,
}

impl State {
    fn new(options: Options) -> Self {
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
            forwarded: HashSet::new(),
            done_count: 0,
            repeat_info: None,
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
                log_io(Message::KeymapUnreadable, &error);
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
        // fd は、送った要求を flush し終えるまで閉じない(event_loop が flush の後に閉じる)。
        self.sent_keymap = Some(copy);
        self.keyboard = Some(keyboard);
        if first {
            log(Message::Ready);
        }
    }

    /// grab でキーが届いた。今は全部そのまま virtual-keyboard で戻す。
    fn on_key(&mut self, time: u32, key: u32, state: WEnum<KeyState>) {
        let Some(virtual_keyboard) = &self.virtual_keyboard else {
            return;
        };
        match state {
            WEnum::Value(KeyState::Pressed) => {
                self.forwarded.insert(key);
                virtual_keyboard.key(time, key, KeyState::Pressed.into());
            }
            WEnum::Value(KeyState::Released) if self.forwarded.remove(&key) => {
                virtual_keyboard.key(time, key, KeyState::Released.into());
            }
            _ => {}
        }
    }

    fn on_modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        if let Some(keyboard) = &mut self.keyboard {
            keyboard.update_modifiers(depressed, latched, locked, group);
        }
        if let Some(virtual_keyboard) = &self.virtual_keyboard {
            virtual_keyboard.modifiers(depressed, latched, locked, group);
        }
    }
}

/// 自分で poll を回すイベントループ(`docs/stage2-design.md` の 2.5)。
fn event_loop(connection: &Connection, queue: &mut EventQueue<State>, state: &mut State) -> Exit {
    loop {
        if let Err(error) = queue.dispatch_pending(state) {
            return dispatch_failed(error);
        }
        if let Some(exit) = state.exit {
            // 終わる前に、送れるものは送っておく(切れていれば何もしない)。
            let _ = connection.flush();
            return exit;
        }
        let want_write = match connection.flush() {
            Ok(()) => {
                // keymap の fd は、flush し終えたので閉じてよい。
                state.sent_keymap = None;
                false
            }
            // 送り残しがある間だけ、POLLOUT も待つ(Linux)。送りの詰まりの扱いは 2-3b で固める。
            Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => true,
            Err(error) => return wayland_failed(error),
        };
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let mut flags = PollFlags::IN;
        if want_write {
            flags |= PollFlags::OUT;
        }
        let ready = {
            let fd = guard.connection_fd();
            let mut fds = [PollFd::new(&fd, flags)];
            match rustix::event::poll(&mut fds, None) {
                Ok(_) => fds[0].revents(),
                Err(rustix::io::Errno::INTR) => continue,
                Err(error) => {
                    log_io(Message::Disconnected, &error.into());
                    return Exit::Disconnected;
                }
            }
        };
        if ready.intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR) {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return wayland_failed(error),
            }
        }
    }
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
            zwp_input_method_v2::Event::Done => {
                state.done_count = state.done_count.wrapping_add(1);
            }
            // activate・deactivate・surrounding_text・content_type などは、2-3 で扱う。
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
                state.repeat_info = Some((rate, delay));
            }
            _ => {}
        }
    }
}

wayland_client::delegate_noop!(State: ignore WlSeat);
wayland_client::delegate_noop!(State: ZwpInputMethodManagerV2);
wayland_client::delegate_noop!(State: ZwpVirtualKeyboardManagerV1);
wayland_client::delegate_noop!(State: ZwpVirtualKeyboardV1);
