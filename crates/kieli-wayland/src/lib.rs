//! Kieli の Wayland の接続層。
//!
//! 別のプロセスの IME として、標準の input-method-v2 と virtual-keyboard-v1 でコンポジタ(Seinas)につなぐ。
//! 設計は `docs/stage2-design.md` にある。今は第 2 段階の 2-1・2-2・2-3b で、キーは変換せずに、そのままアプリへ戻す。

pub mod app;
pub mod exit;
pub mod keymap;
pub mod log;
pub mod memfd;
pub mod routes;
pub mod signals;
pub mod switch;
pub mod wait;
