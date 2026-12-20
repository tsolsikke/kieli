# 第 2 段階の 2-6:受け入れの確かめの記録(2026-12-19)

版を固めて、本物の入れ子の Seinas での自動の確かめ(`tools/real-seinas.py`)を全部回し、C8 の本物での確かめと、遅れの測定(C10)を行った結果です。C1〜C15 の全体の表は `docs/stage2-acceptance.md` にあります。

## 版

| もの | 版 |
| --- | --- |
| Kieli | 241f5a1(作業ツリーの変更なし) |
| kieli-wayland | debug ビルド(`target/debug/kieli-wayland`)、release ビルド(遅れの測定だけ)、musl の静的ビルド(`tools/build-musl.sh`。libxkbcommon 1.6.0。static-pie、1,420,944 バイト、SHA-256 の頭は a6067282d89e36e7) |
| Seinas | main の 764ee1b(`~/workspace/hack-labs/kieli-deps/seinas`。v0.4.1 の 66104bd の後の 4 つのコミット。テスト用のアプリの `--content-type` の口が入っている)。Smithay は Seinas の局所パッチの版(f4cbe3dd)で、keymap の変更を grab へ送る 8a270232 は、まだ取り込んでいない |
| テスト用のアプリ | Seinas 764ee1b の `test-client window`(`--keyboard`・`--text-input`・`--content-type`) |
| 本物のアプリ | foot 1.16.2(Ubuntu の 1.16.2-2ubuntu0.1)、gtk4-demo 4.14.5(gtk-4-examples と libgtk-4-1 の 4.14.5+ds-0ubuntu0.10) |
| ホスト | WSL2(Linux 6.18.58.1-microsoft-standard-WSL2) |

## 結果

全部通った。

| 回したもの | kieli-wayland | 結果 |
| --- | --- | --- |
| `--scenario all`(passthrough・text-input・repeat・failures・c8) | debug | 30 件 ok |
| `--scenario all` | musl の静的ビルド | 30 件 ok |
| `--scenario gtk`(gtk4-demo の entry_undo) | debug | 4 件 ok |
| `--scenario foot` | debug | 3 件 ok |
| `--scenario latency` | debug・release | 判定しない(下の表) |

偽のコンポジタのテストを含む `cargo test --workspace`(156 件。kieli-wayland は 101 件)と `tools/check.sh` も通った。`tools/check-sabotage.sh` の 18 件の壊し方は、2-5 の 7e90edb で確かめたまま。CI は 7e90edb で success。

## C8:パスワードの欄(偽と本物)

| 確かめたこと | 偽(`crates/kieli-wayland/tests/text_input.rs` の `c8_a_password_field_is_direct_and_the_mode_comes_back`、`ime.rs` のユニットテスト) | 本物(c8 の場面) |
| --- | --- | --- |
| 入力の種類を伝える形 | 偽のコンポジタが content_type(purpose 8)と done を送る | テスト用のアプリが `--content-type password,hidden-text,sensitive-data`(hint 192、purpose 8)で text-input を有効にし、Seinas が IME へ送る |
| パスワードの欄では、ひらがなのモードでもキーがそのまま届き、未確定文字が出ない | a が virtual-keyboard で押下と解放の組で届く | a と k が `window: key 30 pressed`・`released`・`key 37 pressed`・`released` の順で届き、`window: preedit` は出ない。半角/全角はアプリへ届かない |
| ふつうの欄に戻すと、元のモード(ひらがな)で変換する | content_type を purpose 0 に戻すと、a で未確定文字「あ」 | アプリの標準入力の `content-type normal` で戻すと、a で `window: preedit あ`、Enter で `window: applied commit あ` |
| もう一度パスワードの欄にすると、直接入力に戻る | (確かめていない) | `content-type password,hidden-text,sensitive-data` で戻すと、i が `window: key 23` で届き、未確定文字は出ない |

(2026-12-21 に取り消し)制限:Seinas は、アプリが入力欄を有効にした後で IME がつながったときに、その欄の content_type を IME へ送らない(Seinas の側の課題)。そのため、c8 の場面は、kieli-wayland を先につないでから、アプリを起こす。逆の順(アプリが先)では、パスワードの欄でも変換してしまう(推測。この記録では試していない)。

訂正(2026-12-21):上の制限は誤りだった。後からつないだ IME にも、content_type は届く。IME がつながると、アプリは enter を受けて欄を有効にし直し、入力の種類は activate と done の間に届く。Seinas の側で調べ直して分かった(Seinas の 872f6b8 で、`docs/ime.md` の記載を直し、テストを足した)。12-13 の Seinas の確かめで、テストのヘルパーが行を捨てていたための見間違いだった。2026-12-21 に、`tools/real-seinas.py` に c8-late の場面(アプリを先に起こし、後から kieli-wayland をつなぐ)を足し、Seinas 764ee1b のまま通ることを確かめた(2 件と、ログの確かめ 1 件)。content_type を無視するように壊した kieli-wayland では、パスワードの欄に「あ」が出て落ちることも確かめた。

## C10:遅れの測定

測り方(`tools/real-seinas.py --scenario latency`):

- 道具が、親の seinas-standalone の標準入力へキーの行(`key N press` と `key N release`)を書く直前の時刻から、テスト用のアプリが標準出力に書いた行を、道具の読むスレッドが受け取った時刻までを、単調時計で測る。
- この時間には、親と入れ子の 2 つのコンポジタ、パイプの読み書き、Python のスレッドの切り替えが入る。kieli-wayland の分(Seinas → Kieli → Seinas の 1 往復)は、Kieli が無いときとの差で見る。
- 1 回ごとに後片付けをして(X は解放が届くまで待つ。「あ」は Esc で取り消して空の未確定文字が届くまで待つ)、50 ms 空けて、50 回ずつ測る。

| 測ったもの | 届いた行 | debug の中央値 / 90 % 点 / 最大 | release の中央値 / 90 % 点 / 最大 |
| --- | --- | --- | --- |
| Kieli が無いとき(X の押下が Seinas からアプリへ直接届く) | `window: key 45 pressed` | 0.93 / 1.22 / 1.98 ms | 0.88 / 1.11 / 1.41 ms |
| Kieli の直接入力のモード(X が Kieli を通り、virtual-keyboard で戻る) | `window: key 45 pressed` | 1.16 / 1.47 / 1.67 ms | 1.12 / 1.40 / 1.66 ms |
| Kieli のひらがなのモード(a から未確定文字「あ」まで) | `window: preedit あ` | 1.11 / 1.57 / 1.85 ms | 1.09 / 1.39 / 1.50 ms |

Kieli が入ることで増えた分は、中央値で 0.2〜0.3 ms だった(release で、直接入力が 0.24 ms、未確定文字が 0.21 ms)。基準の値は運用者が決めるので、判定はしていない。測っている間のホストの負荷は確かめていない。同じホストでは ZeikOS の QEMU の検査が時々動いており、測った直後(18:04)に qemu のプロセスが 2 つあって、すぐ終わった。そのため、値には、ほかの作業の負荷が混ざっているおそれがある。1 回ごとの値は、道具の出力に全部出した。

## 始めたプロセス(pid で止めた)

道具は、始めた子のプロセスを、終わるときに pid で止める(Popen の terminate)。場面の中で止めたものも、控えた pid で止めた。

- all(debug) の passthrough:終わるときに止めた 271348・271350・271351。自分で終わったか、場面の中で terminate した 271354・271355
- all(debug) の text-input:終わるときに止めた 271358・271360・271361・271365・271368。自分で終わったか、場面の中で terminate した 271364
- all(debug) の repeat:終わるときに止めた 271373・271375・271376・271379
- all(debug) の failures:終わるときに止めた 271381・271390・271391。場面の中で止めた 271383。自分で終わったか、場面の中で terminate した 271384・271387・271388・271394
- all(debug) の c8:終わるときに止めた 271396・271398・271399・271400
- gtk の gtk:終わるときに止めた 271414・271416・271417・271418
- foot の foot:終わるときに止めた 271448・271450・271451・271452
- latency(debug) の latency:終わるときに止めた 271479・271481・271482・271485
- latency(release) の latency:終わるときに止めた 271494・271496・271497・271500
- all(musl) の passthrough:終わるときに止めた 271676・271678・271679。自分で終わったか、場面の中で terminate した 271682・271683
- all(musl) の text-input:終わるときに止めた 271685・271687・271688・271692・271695。自分で終わったか、場面の中で terminate した 271691
- all(musl) の repeat:終わるときに止めた 271699・271701・271702・271705
- all(musl) の failures:終わるときに止めた 271707・271716・271717。場面の中で止めた 271709。自分で終わったか、場面の中で terminate した 271710・271713・271714・271720
- all(musl) の c8:終わるときに止めた 271722・271724・271725・271726
