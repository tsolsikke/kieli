//! Kieli の Wayland の接続層。
//!
//! 別のプロセスの IME として、標準の input-method-v2 と virtual-keyboard-v1 でコンポジタ(Seinas)につなぐ。
//! 設計は `docs/stage2-design.md` にある。今は、受け取った keymap の解釈と、キーから kieli-core の Event への
//! 対応(第 2 段階の 2-2)だけがある。

pub mod keymap;
pub mod switch;
