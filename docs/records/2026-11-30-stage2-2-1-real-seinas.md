# 第 2 段階の 2-1:本物の Seinas での確かめの記録(2026-11-30)

`tools/real-seinas.py` で、本物の入れ子の Seinas に kieli-wayland をつないで確かめた結果です。

## 版

| もの | 版 |
| --- | --- |
| Kieli | 76b00a3(kieli-wayland の debug ビルドと、`tools/build-musl.sh` の musl の静的ビルド) |
| Seinas | b7c71d4(origin/main。Seinas の作業中のフォルダとは別に clone した `~/workspace/hack-labs/kieli-deps/seinas` で、`cargo build --locked -p seinas-standalone -p seinas -p seinas-test-clients` と `tools/fetch-fonts.sh`) |
| アプリ | Seinas のテスト用のアプリ `test-client window --keyboard`(Seinas と同じ b7c71d4) |
| Rust | 1.97.1 |
| libxkbcommon | debug:このホストの 1.6.0(Ubuntu 24.04.5)。musl:ソースから作った 1.6.0(静的) |
| musl の kieli-wayland | 1,364,568 バイト、static-pie、SHA-256 `e3b47b62c4fb8d32c16f97bd9ce3d78489e0eb809acfb50cf3b7cd16b454e4a2` |

記録のときの `tools/real-seinas.py` は、76b00a3 の後に作業用の場所の名前に pid を足したもの(確かめる中身は同じ)。

## 組み立て

seinas-standalone(fake screen 640x480、テスト用の入力インターフェース、`--no-ime-socket`)の中に、入れ子の seinas を起こし、入れ子の Seinas に、テスト用のウィンドウと kieli-wayland(`seinas-0-ime`)をつなぐ。キーは親のテスト用の入力インターフェースから送る。Windows の側の画面とキーは使わない。

## 結果

debug と musl の両方で、全部通った。

| 確かめたこと | debug | musl |
| --- | --- | --- |
| キーが変わらずに届く(A の押下と解放、Shift+A) | ok | ok |
| キーは kieli-wayland を通る(SIGSTOP で止めている間は届かず、SIGCONT で動かし直すと届く) | ok | ok |
| 2 つ目の kieli-wayland は unavailable で終わる(終わりの値 12) | ok | ok |
| 緊急解除(Alt+Shift+F12)で終わる(終わりの値 13。入れ子のログに `the input method was released with the emergency key`) | ok | ok |
| 解除の後のキーが、直接ウィンドウに届く | ok | ok |
| kieli-wayland のログは決まった文だけ(5 行) | ok | ok |

始めたプロセス(終わるときに pid で止めた):debug の回は seinas-standalone 124529、seinas 124531、test-client 124532(kieli-wayland 124535・124538 は自分で終わった)。musl の回は 124615、124617、124618(kieli-wayland 124621・124622 は自分で終わった)。

kieli-wayland のログ(1 つ目):

```text
kieli-wayland: connected to the compositor
kieli-wayland: the input method is ready
kieli-wayland: the connection to the compositor was closed (BrokenPipe)
```
