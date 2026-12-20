# 第 2 段階の手の確かめの手順書(運用者の方へ)

WSLg の中の Seinas(入れ子)に kieli-wayland をつなぎ、キーを手で打って確かめる手順です。自動の確かめ(`tools/real-seinas.py`)では、キーを Seinas のテスト用の入力インターフェースから送ります。この手順では、Windows のキーボードから、WSLg と Seinas を通って届く道を確かめます。

対応する完了条件は、C1・C2・C4・C5・C7・C8・C9・C13 です(`docs/stage2-acceptance.md`)。結果は、最後の「記録の欄」に書いてください(書いたものを Claude Code に伝えてもらえれば、記録に写します)。

## 当日の流れ

| 段 | 手順 | 時間の見込み(推測) | 終わりで止めてよいか |
| --- | --- | --- | --- |
| 準備 | 0(ビルドは前の日に済ませてよい) | 5〜10 分 | よい |
| 前半 | 1 起動、2 テスト用のアプリ、3 gtk4-demo と foot | 15〜20 分 | よい |
| 後半 | 4 フォーカス、5 緊急解除、6 パスワードの欄、7 押しっぱなし | 15〜20 分 | 手順ごとに止めてよい |
| 最後 | 8 Windows の IME、9 片付け | 5〜10 分 | ― |

- 合わせて 40〜60 分です(推測)。
- 要るウィンドウ:WSL の端末が 4 つ(タブでよい)と、Seinas のウィンドウが 1 つ。アプリのウィンドウは、Seinas のウィンドウの中に出ます。
- 途中で止めるときは、手順 9 の片付けをします。再開するときは、手順 1 で起動し直し、Menu キーを 1 回打ってひらがなのモードにしてから、続きの手順に入ります(手順 2・3・8 から始めるときは、直接入力から始めるので、Menu キーを打ちません)。
- 記録の欄に書くのは、手順ごとに ○ か × と、気づいたことの 1 行だけで十分です。全部が期待どおりなら「○」だけでかまいません。× のときは、番号(2-3 など)と、実際に起きたことを 1 行で書いてください。
- 切り替えのキーは **Menu キー(アプリケーションキー)** です。WSLg は us 配列の keymap を渡すので(2026-12-20 に確かめた)、Kieli の既定の 半角/全角 は使えません。
- モード(直接入力・ひらがな)は、アプリを替えても引き継がれます。どちらか分からなくなったら、`a` を打って、「あ」が出ればひらがなです(Esc で消せます)。

## 0. 準備

版は、自動の確かめと同じものを使います。

- Kieli:main の最新(kieli-wayland のコードは 241f5a1 から変わっていない)。
- Seinas:main の 764ee1b。

1. Seinas をビルドする。Seinas の作業中のフォルダは使わず、Kieli の確かめ用の clone を使います。

   ```bash
   cd ~/workspace/hack-labs/kieli-deps/seinas && git checkout 764ee1b && cargo build --locked -p seinas -p seinas-test-clients && tools/fetch-fonts.sh
   ```

2. kieli-wayland をビルドする。

   ```bash
   cd ~/workspace/hack-labs/kieli && cargo build -p kieli-wayland
   ```

3. WSL の端末を 4 つ開く(Windows Terminal のタブでかまいません)。以下では、端末 1〜4 と呼びます。

4. Windows の IME(Microsoft IME など)は、手順 8 までは「半角英数」(IME がオフ)にしておく。

## 1. 起動する

1. 端末 1 で、入れ子の Seinas を起動する。800x600 のウィンドウが開きます。

   ```bash
   cd ~/workspace/hack-labs/kieli-deps/seinas && target/debug/seinas --fonts target/fonts
   ```

2. 端末 2 で、テスト用のアプリを出す。`--show-text` で、確定した文字と未確定文字が、ウィンドウの中に描かれます。

   ```bash
   cd ~/workspace/hack-labs/kieli-deps/seinas && WAYLAND_DISPLAY=seinas-0 target/debug/test-client window --show-text --title A
   ```

3. kieli-wayland をつなぐ前に、キーの届き方を見る。Seinas のウィンドウの中のアプリ A をクリックしてから、次の 2 つを打ち、端末 2 に出た行を見ます。

   | 番号 | 打つキー | 期待すること(端末 2) |
   | --- | --- | --- |
   | 1-1 | Menu キー | `window: key 127 pressed` と `released` が出る |
   | 1-2 | 半角/全角 | `window: key 41 pressed` が出るかどうかを記録する(出ても出なくてもよい。us 配列では、ただの `` ` `` のキー) |

4. 端末 3 で、kieli-wayland をつなぐ。

   ```bash
   cd ~/workspace/hack-labs/kieli && WAYLAND_DISPLAY=seinas-0-ime target/debug/kieli-wayland --switch-keys examples/kieli-wayland/switch-keys-us.conf
   ```

期待すること:

- 端末 3 に、`kieli-wayland: connected to the compositor` と `kieli-wayland: the input method is ready` が出る。
- 端末 2 に、`window: text-input enter` が出る。

Menu キーが無いとき、または 1-1 で `key 127` が出なかったときだけ、変換キーを使います。4 の代わりに次の 2 つを打ち、以後の「Menu」を「変換」に読み替えます(手順 5-3 で起こし直すときも、2 つ目のコマンドを使います)。

```bash
printf 'toggle = Henkan_Mode\n' > ~/workspace/hack-labs/kieli/target/switch-keys-henkan.conf
```

```bash
cd ~/workspace/hack-labs/kieli && WAYLAND_DISPLAY=seinas-0-ime target/debug/kieli-wayland --switch-keys target/switch-keys-henkan.conf
```

## 2. テスト用のアプリで打つ(C1・C2・C4)

Seinas のウィンドウの中の、アプリ A のウィンドウをクリックして、キーボードのフォーカスを渡してから打ちます。

| 番号 | 打つキー | 期待すること(画面と端末 2) |
| --- | --- | --- |
| 2-1 | `a` `b` `c` | 直接入力のモード。端末 2 に `window: key 30 pressed`・`released` などの組が出る。未確定文字は出ない |
| 2-2 | Shift を押しながら `a` | 端末 2 に、Shift(42)の押下、`key 30` の押下と解放、Shift の解放が、この順に出る |
| 2-3 | Menu、`k` `a` `n` `j` `i` | ウィンドウに、未確定文字が「ｋ」「か」「かｎ」「かんｊ」「かんじ」と変わって出る(端末 2 の `window: preedit …`) |
| 2-4 | Enter | 「かんじ」が確定する(端末 2 の `window: applied commit かんじ`)。Enter のキーはアプリへ届かない(`window: key 28` が出ない) |
| 2-5 | `k` `y` Backspace | 未確定文字が「ｋｙ」から「ｋ」に戻る |
| 2-6 | `a` Esc | 「か」の後に、未確定文字が消える(`window: preedit ` が空で出る) |
| 2-7 | Menu、`x` | 直接入力に戻り、`window: key 45` の押下と解放が届く。Menu のキー(`key 127`)は届かない |

## 3. 本物のアプリで打つ(C1・C6)

1. 端末 2 で Ctrl+C を押し、アプリ A を閉じる。
2. 端末 2 で、gtk4-demo の入力欄を出す。

   ```bash
   WAYLAND_DISPLAY=seinas-0 GDK_BACKEND=wayland GSK_RENDERER=cairo gtk4-demo --run=entry_undo
   ```

3. 入力欄をクリックしてから、次を打つ。

| 番号 | 打つキー | 期待すること(画面) |
| --- | --- | --- |
| 3-1 | Menu(ひらがなにする)、`n` `i` `h` `o` `n` `g` `o`、Enter | 入力欄に「にほんご」が入る。打っている間は、未確定文字に下線などが付く(gtk の描き方による) |
| 3-2 | `k` `a`、Ctrl+A | 「か」が確定してから、欄の全部(「にほんごか」)が選ばれる |
| 3-3 | 右(→)で選択を外してから、`k` `a`、Ctrl+Left | 「か」が確定して欄が「にほんごかか」になり、カーソルが前へ動く |

4. gtk4-demo を閉じ、端末 2 で、foot の中で `cat` を動かす。

   ```bash
   WAYLAND_DISPLAY=seinas-0 foot --hold cat
   ```

5. foot をクリックしてから、次を打つ(モードはひらがなのまま。Menu は打たない)。

| 番号 | 打つキー | 期待すること(画面) |
| --- | --- | --- |
| 3-4 | `n` `i` `h` `o` `n` `g` `o`、Enter | 「にほんご」が出る |
| 3-5 | `k` `a`、Ctrl+A | 「か」が先に出て、その後ろに `^A` が出る(「にほんごか^A」) |
| 3-6 | Menu(直接入力にする)、`x` を 2 秒押し続ける | `xxxx…` と伸び、離すと止まる。速さが不自然でない(foot が繰り返す。Kieli と二重にならない。C9) |
| 3-7 | Menu | ひらがなに戻す(手順 4 のため) |

6. foot を閉じる(タイトルバーの ×)。

## 4. フォーカスの切り替え(C5)

1. 端末 2 で、テスト用のアプリ A を出す。

   ```bash
   cd ~/workspace/hack-labs/kieli-deps/seinas && WAYLAND_DISPLAY=seinas-0 target/debug/test-client window --show-text --title A
   ```

2. 端末 4 で、テスト用のアプリ B を出す。

   ```bash
   cd ~/workspace/hack-labs/kieli-deps/seinas && WAYLAND_DISPLAY=seinas-0 target/debug/test-client window --show-text --title B
   ```

3. 次を打つ(モードはひらがなのまま)。B が A に重なっていたら、B のタイトルバーを引いてずらします。

| 番号 | 打つキー | 期待すること |
| --- | --- | --- |
| 4-1 | A をクリック、`a` | A に未確定文字「あ」が出る |
| 4-2 | Alt+F6 | B に切り替わる。A の未確定文字が消える(端末 2 の `window: reset preedit`)。Alt+F6 は、入れ子の Seinas のウィンドウの切り替え(Alt+Tab は Windows が先に使う) |
| 4-3 | `i` | B に「い」が出る(モードはひらがなのまま) |
| 4-4 | Alt+F6、`k` `a`、Enter | A に「か」が確定し、B に「い」の続きや確定が入らない |

## 5. 緊急解除とつなぎ直し(C7)

| 番号 | 打つキーと操作 | 期待すること |
| --- | --- | --- |
| 5-1 | A で、`a` を押し続ける(繰り返しで「あああ…」が伸びている間に)。そのまま Alt+Shift+F12 を押す | 端末 3 の kieli-wayland が、`kieli-wayland: the connection to the compositor was closed` を出して終わる(続けて端末 3 で `echo $?` を打つと 13)。A の未確定文字が消える。端末 1 のログに `released with the emergency key` が出る |
| 5-2 | `a` を離し、`x` を打つ | A に `window: key 45` の押下と解放が直接届く。未確定文字は出ない |
| 5-3 | 端末 3 で、手順 1 の 4 のコマンドで kieli-wayland を起こし直す | `the input method is ready` が出る。端末 2 に `window: text-input enter` が出る |
| 5-4 | A をクリック、`a`、Menu、`k` `a`、Enter | `a` は直接届き(新しい kieli-wayland は直接入力から始まる)、その後「か」が確定する |

## 6. パスワードの欄(C8)

kieli-wayland を先につないでおき(手順 5 の後のまま)、パスワードの欄のアプリを出します。アプリを先に出すと、Seinas が入力の種類を kieli-wayland へ送らないためです(制限)。

1. 端末 4 のアプリ B を Ctrl+C で閉じ、パスワードの欄のアプリを出す。

   ```bash
   cd ~/workspace/hack-labs/kieli-deps/seinas && WAYLAND_DISPLAY=seinas-0 target/debug/test-client window --show-text --title P --content-type password,hidden-text,sensitive-data
   ```

2. 次を打つ。

| 番号 | 打つキーと操作 | 期待すること |
| --- | --- | --- |
| 6-1 | P をクリック。ひらがなのモードのまま、`a` `k` | 端末 4 に `window: key 30`・`window: key 37` の押下と解放が出る。未確定文字は出ない |
| 6-2 | 端末 4 に `content-type normal` と打って Enter。P をクリックし直して `a` | 端末 4 に `window: content-type 0 0` が出る。P に「あ」の未確定文字が出る(元のひらがなのモードで変換する)。見たら Esc で消す |

## 7. 押しっぱなし(C9)

端末 4 のアプリ P を Ctrl+C で閉じ、アプリ A をクリックして確かめます(モードはひらがなのまま)。

| 番号 | 打つキー | 期待すること |
| --- | --- | --- |
| 7-1 | ひらがなで、`a` を 2 秒押し続ける | 少し待ってから「あああ…」と伸びる(Seinas の既定は、600 ms の後、1 秒に 25 回)。離すと止まる。速さが、Windows のふだんの繰り返しと比べて不自然でないか |
| 7-2 | そのまま Backspace を押し続ける | 未確定文字が 1 字ずつ減り、空になったら止まる。A の確定した文字は消えない(Backspace はアプリへ届かない) |
| 7-3 | Menu を 2 秒押し続けてから離し、`x` | モードは 1 回だけ切り替わって直接入力になる(`window: key 45` が届き、未確定文字は出ない) |
| 7-4 | 直接入力のモードで、`x` を 2 秒押し続ける | 端末 2 には、`window: key 45 pressed` が 1 回と、離したときの `released` が 1 回だけ出る(Kieli は、アプリへ渡したキーを繰り返さない。繰り返すのはアプリの役目で、テスト用のアプリは繰り返しを描かない。アプリの繰り返しは 3-6 で見た) |

## 8. Windows の IME との二重変換(C13)

結果は前もって分かっていないので、○・× でなく、次のどれになったかを書きます。

- (ア)Kieli の未確定文字だけが出る、または直接入力の文字が届く(二重にならない)。
- (イ)Windows の IME の候補や未確定文字だけが、Seinas のウィンドウの上などに出る。
- (ウ)その両方が出る(二重変換)。

アプリ A で確かめます(7-3 の後なので、Kieli は直接入力のモード)。

| 番号 | 打つキーと操作 | 記録すること |
| --- | --- | --- |
| 8-1 | Seinas のウィンドウをクリックし、Windows の IME をオンにする(タスクバーの「あ」の表示)。`k` `a` | (ア)〜(ウ)のどれか(Kieli は直接入力) |
| 8-2 | Esc、Menu(Kieli をひらがなにする)、`k` `a` | (ア)〜(ウ)のどれか(Kieli もひらがな) |
| 8-3 | Esc、半角/全角 | Windows の IME の表示(「あ」と「A」)が変わったか。端末 2 に `window: key 41` が出たか |
| 8-4 | Windows の IME をオフに戻し、`a` | Kieli のひらがなで「あ」が出る(手順 2 と同じに戻る)。出なければ Menu を 1 回打って、もう一度 `a` |

(イ)か(ウ)になったときは、Windows の IME をオフにして使う、という運用の制限になるかを、レビューの側と決めます。

## 9. 片付け

1. 端末 2〜4 のアプリと kieli-wayland を、Ctrl+C で止める。
2. Seinas のウィンドウを閉じる(端末 1 の seinas が終わる)。

## 記録の欄

手順ごとに、○ か × と、気づいたことの 1 行で十分です(手順 8 だけは ア・イ・ウ)。

| 手順 | ○・× | 気づいたこと(1 行) |
| --- | --- | --- |
| 1 起動とキーの届き方(Menu の `key 127` が出たか。半角/全角の `key 41` が出たか。変換キーに替えたか) | | |
| 2 テスト用のアプリ(2-1〜2-7) | | |
| 3 gtk4-demo と foot(3-1〜3-7) | | |
| 4 フォーカスの切り替え(4-1〜4-4) | | |
| 5 緊急解除とつなぎ直し(5-1〜5-4) | | |
| 6 パスワードの欄(6-1・6-2) | | |
| 7 押しっぱなし(7-1〜7-4。繰り返しの速さの感じ) | | |
| 8 Windows の IME(8-1・8-2 は ア・イ・ウ。8-3 はどちらに効いたか。8-4) | | |
| 確かめた日、Windows の版、Windows の IME の名前、キーボードの種類 | ― | |
