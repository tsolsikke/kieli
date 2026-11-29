//! 終わりの値。

/// kieli-wayland の終わりの値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// 起動のオプションの誤り。
    Usage = 2,
    /// コンポジタにつなげない。
    CannotConnect = 10,
    /// IME のための global が無い(IME のためのソケットでない、など)。
    NotAnInputMethodSocket = 11,
    /// ほかの IME がつないでいる(`unavailable`)。
    Unavailable = 12,
    /// 接続が切れた(緊急解除、コンポジタの終わりなど。つなぎ直さない)。
    Disconnected = 13,
    /// プロトコルのエラーや、keymap を扱えないなど、続けられない誤り。
    Failure = 14,
}

impl Exit {
    /// 終わりの値の数。
    pub fn code(self) -> u8 {
        self as u8
    }
}
