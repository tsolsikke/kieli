//! Kieli の Wayland の接続層。
//!
//! 別のプロセスの IME として、標準の input-method-v2 と virtual-keyboard-v1 でコンポジタ(Seinas)につなぐ。
//! 設計は `docs/stage2-design.md` にある。入力文脈がアクティブなら、kieli-core でローマ字をひらがなにし、未確定文字と確定を送る(第 2 段階の 2-3)。

pub mod app;
pub mod exit;
pub mod ime;
pub mod keymap;
pub mod log;
pub mod memfd;
pub mod repeat;
pub mod routes;
pub mod signals;
pub mod switch;
pub mod wait;
