//! ログ。
//!
//! ふだんのログに、キー・keysym・未確定文字・確定した文字・周りの文字を出さない(`docs/stage2-design.md` の
//! 5 の S16、6 の C14)。そのため、出せる文は [`Message`] の決まった文だけにし、入力から作った値を文に入れない。
//! 添えてよいのは、OS のエラーの種類([`std::io::ErrorKind`])だけ。

use std::io;

/// ログに出せる文。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    /// コンポジタにつないだ。
    Connected,
    /// input method と keyboard の grab と virtual-keyboard ができ、キーを受けられる。
    Ready,
    /// `WAYLAND_DISPLAY` のソケットにつなげない。
    CannotConnect,
    /// seat が無い。
    NoSeat,
    /// input-method-v2 の global が無い(IME のためのソケットでない、キーボードの無い seat など)。
    NoInputMethodGlobal,
    /// virtual-keyboard-v1 の global が無い。
    NoVirtualKeyboardGlobal,
    /// ほかの IME がつないでいる(`unavailable` を受けた)。
    Unavailable,
    /// コンポジタとの接続が切れた(緊急解除、コンポジタの終わりなど)。
    Disconnected,
    /// コンポジタからプロトコルのエラーを受けた。
    ProtocolError,
    /// grab で届いた keymap が XKB の形式でない。
    KeymapNotXkb,
    /// grab で届いた keymap を読めない。
    KeymapUnreadable,
    /// grab で届いた keymap を、`pread` が無いので読めない(ENOSYS。今の ZeikOS)。
    KeymapPreadUnsupported,
    /// grab で届いた keymap を、XKB で解釈できない。
    KeymapRejected,
    /// virtual-keyboard へ渡す keymap の memfd を作れない。
    KeymapCopyFailed,
    /// 切り替えのキーが、今の keymap の中に 1 つも無い。
    NoSwitchKeys,
    /// コンポジタが要求を読まず、送りが詰まった(送れるようになるまで待つ)。
    SendStalled,
    /// 詰まっていた送りが、送り終わった。
    SendResumed,
    /// 送り待ちの量が上限を越えた(コンポジタが止まっていると見なして終わる)。
    SendQueueFull,
    /// poll が、EINTR のほかの誤りを返した。
    PollFailed,
    /// poll が、ソケットの POLLOUT を受け付けない(EINVAL)ので、期限つきの poll での送り直しに切り替えた。
    PollOutUnsupported,
    /// grab で届いた `repeat_info` の rate か delay が負(壊れた値として扱い、キーを繰り返さない)。
    RepeatInfoInvalid,
    /// 起動したときに `WAYLAND_DEBUG` があったので、自分の環境から外した(通信の中身をログに出さないため)。
    WaylandDebugRemoved,
    /// SIGTERM で終わる。
    StoppedBySigterm,
    /// SIGINT で終わる。
    StoppedBySigint,
    /// シグナルの処理の関数を入れられない。
    SignalsNotInstalled,
}

impl Message {
    /// 出せる文の全部(テストで、ログの行がこの中のどれかであることを確かめる)。
    pub const ALL: [Message; 25] = [
        Message::Connected,
        Message::Ready,
        Message::CannotConnect,
        Message::NoSeat,
        Message::NoInputMethodGlobal,
        Message::NoVirtualKeyboardGlobal,
        Message::Unavailable,
        Message::Disconnected,
        Message::ProtocolError,
        Message::KeymapNotXkb,
        Message::KeymapUnreadable,
        Message::KeymapPreadUnsupported,
        Message::KeymapRejected,
        Message::KeymapCopyFailed,
        Message::NoSwitchKeys,
        Message::SendStalled,
        Message::SendResumed,
        Message::SendQueueFull,
        Message::PollFailed,
        Message::PollOutUnsupported,
        Message::RepeatInfoInvalid,
        Message::WaylandDebugRemoved,
        Message::StoppedBySigterm,
        Message::StoppedBySigint,
        Message::SignalsNotInstalled,
    ];

    /// 文。
    pub fn text(self) -> &'static str {
        match self {
            Message::Connected => "connected to the compositor",
            Message::Ready => "the input method is ready",
            Message::CannotConnect => "cannot connect to the compositor",
            Message::NoSeat => "the compositor offers no seat",
            Message::NoInputMethodGlobal => {
                "the compositor does not offer zwp_input_method_manager_v2 (is WAYLAND_DISPLAY the socket for the input method?)"
            }
            Message::NoVirtualKeyboardGlobal => {
                "the compositor does not offer zwp_virtual_keyboard_manager_v1"
            }
            Message::Unavailable => "another input method is running (unavailable)",
            Message::Disconnected => "the connection to the compositor was closed",
            Message::ProtocolError => "the compositor sent a protocol error",
            Message::KeymapNotXkb => "the keymap is not in the xkb format",
            Message::KeymapUnreadable => "cannot read the keymap",
            Message::KeymapPreadUnsupported => {
                "the keymap could not be read: pread is not supported"
            }
            Message::KeymapRejected => "xkbcommon cannot compile the keymap",
            Message::KeymapCopyFailed => "cannot make the keymap for the virtual keyboard",
            Message::NoSwitchKeys => "no key in the keymap switches the input mode",
            Message::SendStalled => "the compositor does not read the requests; waiting to send",
            Message::SendResumed => "the waiting requests were sent",
            Message::SendQueueFull => {
                "too many requests wait for the compositor; the compositor seems to be stuck"
            }
            Message::PollFailed => "poll failed",
            Message::PollOutUnsupported => {
                "poll does not take POLLOUT on the socket; the requests are sent again every 10 ms instead"
            }
            Message::RepeatInfoInvalid => {
                "the compositor sent a negative repeat_info; held keys are not repeated"
            }
            Message::WaylandDebugRemoved => {
                "WAYLAND_DEBUG was set and has been removed so that input does not reach the log"
            }
            Message::StoppedBySigterm => "stopped by SIGTERM",
            Message::StoppedBySigint => "stopped by SIGINT",
            Message::SignalsNotInstalled => "cannot install the signal handlers",
        }
    }
}

/// 文を 1 行出す。
pub fn log(message: Message) {
    eprintln!("kieli-wayland: {}", message.text());
}

/// 文と、OS のエラーの種類を 1 行出す。
pub fn log_io(message: Message, error: &io::Error) {
    eprintln!("kieli-wayland: {} ({:?})", message.text(), error.kind());
}
