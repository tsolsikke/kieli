//! kieli-wayland:Kieli を、Wayland のコンポジタの IME として動かす。
//!
//! `WAYLAND_DISPLAY` に、コンポジタの IME のためのソケット(入れ子の Seinas では `seinas-0-ime`)を入れて起動する。
//! 接続が切れたら(緊急解除、コンポジタの終わり)、つなぎ直さずに終わる(`docs/stage2-design.md` の 4)。
//! 終わりの値は `kieli_wayland::exit::Exit` にある。

use std::process::ExitCode;

use kieli_wayland::app::{self, DEFAULT_RETRY_INTERVAL, Options, SendWait};
use kieli_wayland::exit::Exit;
use kieli_wayland::switch::SwitchKeys;

const USAGE: &str = "使い方: kieli-wayland [--switch-keys FILE | --no-switch-keys] [--send-wait pollout|retry]
                     [--max-pending-bytes N]
WAYLAND_DISPLAY のコンポジタに、IME としてつなぎます。
  --switch-keys FILE     入力モードの切り替えのキーを、FILE の割り当てにする(例は examples/kieli-wayland/)
  --no-switch-keys       切り替えのキーを割り当てない
  --send-wait pollout    送りが詰まったら、ソケットの POLLOUT を待つ(Linux 向け)
  --send-wait retry      送りが詰まったら、POLLOUT を使わず、10 ms ごとに送り直す(ZeikOS 向け)
                         付けなければ POLLOUT を待ち、poll が POLLOUT を受け付けなければ retry に切り替える
  --max-pending-bytes N  送り待ちの量の上限(バイト。既定は 65536)。越えたら終わる(終わりの値 15)
既定の切り替えのキーは、keymap が日本語の配列のときだけ、半角/全角・カタカナ/ひらがな・英数・無変換です。
ほかの配列(us など)には既定がありません。";

fn main() -> ExitCode {
    let options = match parse_args(std::env::args().skip(1)) {
        Ok(Some(options)) => options,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("kieli-wayland: {message}\n{USAGE}");
            return ExitCode::from(Exit::Usage.code());
        }
    };
    ExitCode::from(app::run(options).code())
}

/// 起動のオプションを読む。`--help` なら `None`。
fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Option<Options>, String> {
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--no-switch-keys" => options.switch_keys = Some(SwitchKeys::none()),
            // テストのときだけ使う、隠した指定(使い方の文には載せない。`docs/stage2-design.md` の 4.4)。
            "--test-noop-sigusr1" => options.noop_sigusr1 = true,
            "--send-wait" => {
                options.send_wait = match args.next().as_deref() {
                    Some("pollout") => Some(SendWait::PollOut),
                    Some("retry") => Some(SendWait::Retry(DEFAULT_RETRY_INTERVAL)),
                    _ => {
                        return Err(String::from(
                            "--send-wait には、pollout か retry を付けてください",
                        ));
                    }
                };
            }
            "--max-pending-bytes" => {
                options.max_pending_bytes = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .filter(|&value| value > 0)
                    .ok_or("--max-pending-bytes には、1 以上の整数を付けてください")?;
            }
            "--switch-keys" => {
                let path = args
                    .next()
                    .ok_or("--switch-keys には、設定のファイルを付けてください")?;
                let text = std::fs::read_to_string(&path)
                    .map_err(|error| format!("設定のファイルを読めません({:?})", error.kind()))?;
                options.switch_keys = Some(SwitchKeys::parse(&text).map_err(|error| {
                    format!("設定のファイルの {} 行目を読めません", error.line)
                })?);
            }
            _ => return Err(String::from("知らないオプションがあります")),
        }
    }
    Ok(Some(options))
}
