# Kieli

Kieli は、Rust で作る日本語 IME です。既存の IME(Anthy など)の移植ではなく、一から実装します。

## 今の段階

第 1 段階(kieli-core と kieli-cli)ができ、第 2 段階(kieli-wayland と Seinas との統合)の途中です。kieli-core で、ローマ字からひらがなへの変換と、編集・確定・取消が動きます(かな漢字変換はまだ無い)。kieli-cli で、1 行ずつ読む形で試せます。kieli-wayland は、Seinas に IME としてつなぎ、入力欄ではローマ字をひらがなにして、未確定文字と確定をアプリへ送ります(第 2 段階の 2-3。かな漢字変換と、キーの繰り返しはまだ無い)。設計は `docs/design.md`(第 1 段階)と `docs/stage2-design.md`(第 2 段階)にあります。

| 段階 | 内容 | 判定 |
| --- | --- | --- |
| 第 1 段階 | kieli-core と kieli-cli で、ローマ字からひらがなへの変換と、編集・確定・取消 | Kieli の初版の完成 |
| 第 2 段階 | kieli-wayland を足し、Linux の上の Seinas とつなぐ | Seinas との統合の完了(初版とは別に判定する) |
| 第 3 段階以降 | 辞書、かな漢字変換、候補ウィンドウ。Windows の TSF の接続層は、さらに後 | — |

最初に動作を保証する範囲は、Linux と ZeikOS の上の [Seinas](https://github.com/tsolsikke/seinas)(Wayland のコンポジタ)です。

## 構成

| crate | 役割 |
| --- | --- |
| `crates/kieli-core` | 変換の規則と、入力セッションの状態。`no_std` + `alloc`。Wayland・fd・serial・COM・描画・OS 固有のキーコードを持ち込まない |
| `crates/kieli-cli` | kieli-core の最初の利用者。ホストの端末で、1 行ずつ読む形で試す |
| `crates/kieli-wayland` | 別のプロセスの IME として、標準の input-method-v2 と virtual-keyboard-v1 でコンポジタにつなぐ。Kieli 専用のプロトコルは作らない |

ほかの OS には、kieli-core の上に OS ごとの接続層を作ります(将来の Windows 11 の TSF など)。

## ビルドとテスト

Rust の版は `rust-toolchain.toml` で固定しています(Seinas と同じ 1.97.1)。

```bash
cargo build
```

kieli-cli は、標準入力から 1 行ずつ読み、1 つの入力ごとに結果を 1 行で出します(書き方は `docs/design.md` の 10)。見本の入力と、試す手順は `docs/try-kieli-cli.md` にあります。第 1 段階の完了条件と、それぞれを何で確かめたかは `docs/stage1-acceptance.md` にあります。

```bash
echo '<Hiragana> "nihongo" <Enter>' | cargo run -q -p kieli-cli
```

検査は、次の 1 つのコマンドでまとめて回せます。CI も同じものを使います。

```bash
tools/check.sh
```

`tools/check.sh` が行うこと:

- `cargo fmt --check`
- `cargo clippy`(警告を誤りとして扱う)
- `cargo test`
- `cargo doc`(`RUSTDOCFLAGS="-D warnings"`)
- kieli-core だけを、std の無い target(`x86_64-unknown-none`)でビルドする。target が入っていなければ、入れずに落ちる
- kieli-core の依存が、`tools/core-deps.allow` の一覧の中だけであること。Wayland・OS・描画の crate が入ったら落ちる

`tools/check-sabotage.sh` は、上の検査を 1 つずつわざと壊し、それぞれが落ちることを確かめます(作業ツリーには触らず、コピーの中で行う)。

## kieli-wayland を動かす

`WAYLAND_DISPLAY` に、コンポジタの IME のためのソケット(入れ子の Seinas では `seinas-0-ime`)を入れて起動します。

```bash
WAYLAND_DISPLAY=seinas-0-ime target/debug/kieli-wayland
```

- 接続が切れたら(Seinas の緊急解除 Alt+Shift+F12、Seinas の終わり)、つなぎ直さずに終わります。起こし直すのは手で行います。
- 終わりの値:0 は SIGTERM・SIGINT で頼まれて終わった、2 は起動のオプションの誤り、10 はつなげない、11 は IME のための global が無い、12 はほかの IME がつないでいる(unavailable)、13 は接続が切れた、14 は続けられない誤り(プロトコルのエラー、keymap を扱えない、poll の誤り)、15 はコンポジタが要求を読まず、送り待ちの量が上限を越えた。
- 送りが詰まったときの待ち方は、`--send-wait pollout`(ソケットの POLLOUT を待つ。Linux 向け)と `--send-wait retry`(POLLOUT を使わず 10 ms ごとに送り直す。ZeikOS 向け)。付けなければ POLLOUT を待ち、poll が POLLOUT を受け付けなければ(EINVAL)retry に切り替えます。送り待ちの量の上限は `--max-pending-bytes`(既定は 65536 バイト)。
- 切り替えのキーの既定は、keymap が日本語の配列のときだけ(半角/全角・カタカナ/ひらがな・英数・無変換)です。us 配列などでは、`--switch-keys examples/kieli-wayland/switch-keys-us.conf` のように割り当てを渡します。
- ログには、決まった文だけを出します(キーや文字は出しません)。

本物の Seinas(入れ子)での確かめは `tools/real-seinas.py` で、musl の静的ビルドは `tools/build-musl.sh` で行います。結果の記録は `docs/records/` にあります。

## ライセンス

MIT ライセンスです(`LICENSE`)。
