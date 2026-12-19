# 第 2 段階の手の確かめの手順書(運用者の方へ)

WSLg の中の Seinas(入れ子)に kieli-wayland をつなぎ、キーを手で打って確かめる手順です。自動の確かめ(`tools/real-seinas.py`)では、キーを Seinas のテスト用の入力インターフェースから送ります。この手順では、Windows のキーボードから、WSLg と Seinas を通って届く道を確かめます。

対応する完了条件は、C1・C2・C4・C5・C7・C8・C9・C13 です(`docs/stage2-acceptance.md`)。結果は、最後の「記録の欄」に書いてください(書いたものを Claude Code に伝えてもらえれば、記録に写します)。

所要時間の見込みは、40〜60 分です(推測)。

## 0. 準備

版は、自動の確かめと同じものを使います。

- Kieli:241f5a1 以降の main。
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

3. 端末 3 で、kieli-wayland をつなぐ。

   ```bash
   cd ~/workspace/hack-labs/kieli && WAYLAND_DISPLAY=seinas-0-ime target/debug/kieli-wayland
   ```

期待すること:

- 端末 3 に、`kieli-wayland: connected to the compositor` と `kieli-wayland: the input method is ready` が出る。
- 端末 2 に、`window: text-input enter` が出る。

確かめること:

- 端末 3 に `kieli-wayland: no key in the keymap switches the input mode` が出たら、WSLg から届いた keymap が日本語の配列でなく、切り替えのキーがありません。記録の欄の手順 1 に書いてください。
- そのときは、端末 3 を Ctrl+C で止め、次のコマンドで起こし直す。以後の手順の「半角/全角」は、Menu キー(アプリケーションキー)に読み替えます。

  ```bash
  cd ~/workspace/hack-labs/kieli && WAYLAND_DISPLAY=seinas-0-ime target/debug/kieli-wayland --switch-keys examples/kieli-wayland/switch-keys-us.conf
  ```

## 2. テスト用のアプリで打つ(C1・C2・C4)

Seinas のウィンドウの中の、アプリ A のウィンドウをクリックして、キーボードのフォーカスを渡してから打ちます。

| 番号 | 打つキー | 期待すること(画面と端末 2) |
| --- | --- | --- |
| 2-1 | `a` `b` `c` | 直接入力のモード。端末 2 に `window: key 30 pressed`・`released` などの組が出る。未確定文字は出ない |
| 2-2 | Shift を押しながら `a` | 端末 2 に、Shift(42)の押下、`key 30` の押下と解放、Shift の解放が、この順に出る |
| 2-3 | 半角/全角、`k` `a` `n` `j` `i` | ウィンドウに、未確定文字が「ｋ」「か」「かｎ」「かｎｊ」「かんじ」と変わって出る(端末 2 の `window: preedit …`) |
| 2-4 | Enter | 「かんじ」が確定する(端末 2 の `window: applied commit かんじ`)。Enter のキーはアプリへ届かない(`window: key 28` が出ない) |
| 2-5 | `k` `y` Backspace | 未確定文字が「ｋｙ」から「ｋ」に戻る |
| 2-6 | `a` Esc | 「か」の後に、未確定文字が消える(`window: preedit ` が空で出る) |
| 2-7 | 半角/全角、`x` | 直接入力に戻り、`window: key 45` の押下と解放が届く |

## 3. 本物のアプリで打つ(C1・C6)

1. 端末 2 で Ctrl+C を押し、アプリ A を閉じる。
2. 端末 2 で、gtk4-demo の入力欄を出す。

   ```bash
   WAYLAND_DISPLAY=seinas-0 GDK_BACKEND=wayland gtk4-demo --run=entry_undo
   ```

3. 入力欄をクリックしてから、次を打つ。

| 番号 | 打つキー | 期待すること(画面) |
| --- | --- | --- |
| 3-1 | 半角/全角、`n` `i` `h` `o` `n` `g` `o`、Enter | 入力欄に「にほんご」が入る。打っている間は、未確定文字に下線などが付く(gtk の描き方による) |
| 3-2 | `k` `a`、Ctrl+A | 「か」が確定してから、欄の全部(「にほんごか」)が選ばれる |
| 3-3 | 右(→)で選択を外してから、`k` `a`、Ctrl+Left | 「か」が確定してから、カーソルが語の頭へ動く |

4. gtk4-demo を閉じ、端末 2 で foot を出して、同じことを試す。

   ```bash
   WAYLAND_DISPLAY=seinas-0 foot
   ```

   foot の中で、`cat` を動かしてから打つ。

   - 3-1 と同じ打ち方で、端末に「にほんご」が出ること。
   - `k` `a`、Ctrl+C で、「か」が出てから cat が止まること。

5. foot を閉じる。

## 4. フォーカスの切り替え(C5)

1. 端末 2 と端末 4 で、テスト用のアプリを 2 つ出す(端末 4 は `--title B`)。

   ```bash
   cd ~/workspace/hack-labs/kieli-deps/seinas && WAYLAND_DISPLAY=seinas-0 target/debug/test-client window --show-text --title A
   ```

2. 次を打つ。

| 番号 | 打つキー | 期待すること |
| --- | --- | --- |
| 4-1 | A をクリック、半角/全角で、ひらがなにする。`a` | A に未確定文字「あ」が出る |
| 4-2 | Alt+F6 | B に切り替わる。A の未確定文字が消える(端末 2 の `window: reset preedit`)。Alt+F6 は、入れ子の Seinas のウィンドウの切り替え(Alt+Tab は Windows が先に使う) |
| 4-3 | `i` | B に「い」が出る(モードはひらがなのまま) |
| 4-4 | Alt+F6、`k` `a`、Enter | A に「か」が確定し、B に「い」の続きや確定が入らない |

## 5. 緊急解除とつなぎ直し(C7)

| 番号 | 打つキーと操作 | 期待すること |
| --- | --- | --- |
| 5-1 | A で、ひらがなにして `a` を押し続ける(繰り返しで「あああ…」が伸びている間に)。そのまま Alt+Shift+F12 を押す | 端末 3 の kieli-wayland が、`kieli-wayland: the connection to the compositor was closed` を出して終わる(Linux の端末では、`echo $?` で 13)。A の未確定文字が消える。端末 1 のログに `released with the emergency key` が出る |
| 5-2 | `a` を離し、`x` を打つ | A に `window: key 45` の押下と解放が直接届く。未確定文字は出ない |
| 5-3 | 端末 3 で、手順 1 の 3 のコマンドで kieli-wayland を起こし直す | `the input method is ready` が出る。端末 2 に `window: text-input enter` が出る |
| 5-4 | `a`、半角/全角、`k` `a`、Enter | `a` は直接届き(新しい kieli-wayland は直接入力から始まる)、その後「か」が確定する |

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
| 6-2 | 端末 4 に `content-type normal` と打って Enter。P をクリックし直して `a` | 端末 4 に `window: content-type 0 0` が出る。P に「あ」の未確定文字が出る(元のひらがなのモードで変換する) |

## 7. 押しっぱなし(C9)

アプリ A で確かめます。

| 番号 | 打つキー | 期待すること |
| --- | --- | --- |
| 7-1 | ひらがなで、`a` を 2 秒押し続ける | 少し待ってから「あああ…」と伸びる(Seinas の既定は、600 ms の後、1 秒に 25 回)。離すと止まる。速さが、Windows のふだんの繰り返しと比べて不自然でないか |
| 7-2 | そのまま Backspace を押し続ける | 未確定文字が 1 字ずつ減り、空になったら止まる。A の確定した文字は消えない(Backspace はアプリへ届かない) |
| 7-3 | 半角/全角を 2 秒押し続ける | モードは 1 回だけ切り替わる(押し続けても、何度も切り替わらない) |
| 7-4 | 直接入力のモードで、`x` を 2 秒押し続ける | 端末 2 には、`window: key 45 pressed` が 1 回と、離したときの `released` が 1 回だけ出る(Kieli は、アプリへ渡したキーを繰り返さない。繰り返すのはアプリの役目で、テスト用のアプリは繰り返しを描かない)。手順 3 の foot で同じことをすると、foot が `x` を繰り返し、二重にならない |

## 8. Windows の IME との二重変換(C13)

Windows の IME を「ひらがな」(IME がオン)にしてから、Seinas のウィンドウの中のアプリ A で打ちます。

| 番号 | 打つキーと操作 | 期待すること |
| --- | --- | --- |
| 8-1 | Windows の IME をオンにする(タスクバーの「あ」の表示)。Seinas のウィンドウをクリックしてから、`a` | 次のどれになったかを記録する。(ア)Kieli の未確定文字だけが出る、または直接入力の `a` が届く(二重にならない)。(イ)Windows の IME の候補や未確定文字が、Seinas のウィンドウの上に出る。(ウ)その両方が出る(二重変換) |
| 8-2 | 半角/全角 | Windows の IME と Kieli の、どちらのモードが切り替わったかを記録する(Windows の側が先に取ると、Kieli に届かないことがある) |
| 8-3 | Windows の IME をオフに戻し、半角/全角、`a` | Kieli のひらがなで「あ」が出る(手順 2 と同じに戻る) |

(イ)か(ウ)になったときは、Windows の IME をオフにして使う、という運用の制限になるかを、レビューの側と決めます。

## 9. 片付け

1. 端末 2〜4 のアプリと kieli-wayland を、Ctrl+C で止める。
2. Seinas のウィンドウを閉じる(端末 1 の seinas が終わる)。

## 記録の欄

| 手順 | 結果(ok・NG・気づいたこと) |
| --- | --- |
| 1 起動(keymap が日本語の配列だったか。`--switch-keys` を使ったか) | |
| 2 テスト用のアプリ(2-1〜2-7) | |
| 3 gtk4-demo と foot(3-1〜3-3、foot) | |
| 4 フォーカスの切り替え(4-1〜4-4) | |
| 5 緊急解除とつなぎ直し(5-1〜5-4) | |
| 6 パスワードの欄(6-1・6-2) | |
| 7 押しっぱなし(7-1〜7-4。繰り返しの速さの感じ) | |
| 8 Windows の IME(8-1 は ア・イ・ウ のどれか。8-2 はどちらが切り替わったか) | |
| 確かめた日、Windows の版、Windows の IME の名前 | |
