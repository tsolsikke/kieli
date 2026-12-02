# 第 2 段階の 2-3:本物の Seinas での確かめの記録(2026-12-02)

`tools/real-seinas.py`(text-input の場面と passthrough の場面)で、本物の入れ子の Seinas に kieli-wayland をつなぎ、
テスト用のアプリにひらがなを入力して確かめた結果です。

## 版

| もの | 版 |
| --- | --- |
| Kieli | dc54b5d(kieli-wayland のコードは 499159c と同じ。debug ビルド) |
| Seinas | v0.4.1(66104bd。Seinas の作業中のフォルダとは別に clone した `~/workspace/hack-labs/kieli-deps/seinas` で、`cargo build --locked -p seinas-standalone -p seinas -p seinas-test-clients` と `tools/fetch-fonts.sh`) |
| アプリ | Seinas のテスト用のアプリ `test-client window --text-input`・`--keyboard`(Seinas と同じ v0.4.1) |
| Rust | 1.97.1 |

本物の text-input-v3 対応アプリ(foot、gtk-4-examples)は、手元の WSL に入っていないので、この記録には無い
(`docs/stage2-design.md` の 6.1)。

## 結果

全部通った。

| 項目 | 確かめたこと | 結果 |
| --- | --- | --- |
| C12 | text-input を使わないウィンドウでは、キーがそのまま届き、半角/全角だけは消費される(押下も「離した」も届かない) | ok |
| C12 | 欄の外で切り替えたモード(ひらがな)のまま、text-input のウィンドウで変換する | ok |
| C1 | k・a が未確定文字「ｋ」「か」になり、Enter で「か」が確定してアプリに効く(使ったキーはアプリに届かない) | ok |
| C2 | k・y の後の Backspace で「ｋ」に戻り(保留から消す)、Esc で未確定文字が空になる | ok |
| C3 | 未確定文字があるときの F7・Space・左は、何も起こさず、その後も変換が続く(直接の道に戻らない) | ok |
| C6 | 「あ」の後の Ctrl+A で、アプリには `commit あ` → `text-input done` → `applied commit あ` → `key 30 pressed` の順に届く | ok |
| C5 | ウィンドウ A に「あ」があるときに B を開くと、A の未確定文字が消え(`reset preedit`)、B ではひらがなのまま打てる。Alt+F6 で A に戻ると B の未確定文字が消え、A で打った「か」だけが A に入る | ok |
| ログ | kieli-wayland のログは決まった文だけ | ok |
| 2-1 の確かめ | キーが変わらずに届く、キーが kieli-wayland を通る、2 つ目は unavailable、緊急解除で終わる、解除の後は直接届く | ok |

C6 のアプリの行(届いた順):

```text
window: modifiers 4 0 0 0
window: preedit
window: commit あ
window: text-input done
window: applied commit あ
window: key 30 pressed
```

C8(パスワードの欄)は、テスト用のアプリに content_type を設定する口(Seinas の側の R1)が無いので、本物では確かめていない。
偽のコンポジタでは確かめた(`crates/kieli-wayland/tests/text_input.rs` の `c8_a_password_field_is_direct_and_the_mode_comes_back`)。

始めたプロセス(終わるときに pid で止めた):passthrough の場面は 1075112・1075114・1075115(kieli-wayland の 1075118・1075119 は
自分で終わった)。text-input の場面は 1075121・1075123・1075124・1075127(kieli-wayland。SIGTERM で終わらせた)・1075128・1075131。

## 本物のアプリ(foot と gtk-4-examples。2026-12-02 の続き)

運用者が WSL に foot と gtk-4-examples を入れた後に、`tools/real-seinas.py --scenario gtk` と `--scenario foot` で確かめた。

| もの | 版 |
| --- | --- |
| Kieli | 8978d97(kieli-wayland のコードは 499159c と同じ。debug ビルド) |
| Seinas | v0.4.1(66104bd。上と同じ clone) |
| foot | 1.16.2-2ubuntu0.1(`dpkg -s foot` の Version) |
| gtk-4-examples(gtk4-demo) | 4.14.5+ds-0ubuntu0.10(`dpkg -s gtk-4-examples` の Version。libgtk-4-1 も同じ版) |

アプリは、入れ子の Seinas のふつうのソケットへつなぎ、`GDK_BACKEND=wayland`・`GSK_RENDERER=cairo`・`WAYLAND_DEBUG=1`・`LANG=C.UTF-8` で起こした。
日本語のフォントは、利用者のフォント(`~/.local/share/fonts` の Noto Sans JP)を使った。

### gtk4-demo(entry_undo の入力欄)

| 項目 | 確かめたこと | 結果 |
| --- | --- | --- |
| C1 | 直接入力のモードで `abc def` を入れ、半角/全角の後の k・a で未確定文字「か」が届き(`preedit_string("か", 3, 3)`)、Enter で「か」が確定する(`commit_string("か")`) | ok(画面:`gtk-1-preedit-ka.png`・`gtk-2-committed-ka.png`) |
| C2 | k・y・Backspace・Esc で、アプリに届いた未確定文字が「ｋ」「ｋｙ」「ｋ」「」の順 | ok |
| C6 | 欄を `abc def` にし直し、「か」の後に Ctrl+A。アプリには `commit_string("か")` → `done` → `key(30, 押した)` の順に届き、`か` を含む `abc defか` の全体が選ばれる(決定 8 の表の正しい順の結果) | ok(画面:`gtk-3-ctrl-a.png`) |
| C6 | 欄を `abc def` にし直し、「か」の後に Ctrl+Left。アプリには `commit_string("か")` → `done` → `key(105, 押した)` の順に届き、欄は `abc defか` のまま、カーソルが左へ動く(逆の順の結果 `abc かdef` にはならない) | ok(画面:`gtk-4-ctrl-left.png`) |

C6(Ctrl+A)のときのアプリの WAYLAND_DEBUG の記録(抜き出し):

```text
zwp_text_input_v3@23.commit_string("か")
zwp_text_input_v3@23.done(21)
wl_keyboard@8.key(106, 5255, 30, 1)
wl_keyboard@8.key(107, 5255, 30, 0)
wl_keyboard@8.key(108, 5255, 29, 0)
```

### foot(端末。中で `stty raw -echo; exec cat > ファイル`)

端末へ届いたバイト列(端末が pty へ書いたもの):`abc def` + `か` + `か` + `0x01` + `か` + `ESC [1;5D`

| 項目 | 確かめたこと | 結果 |
| --- | --- | --- |
| C1 | 直接入力の `abc def` の後に、確定した「か」が端末へ届く。未確定文字は foot が描く | ok(画面:`foot-1-preedit-ka.png`) |
| C6 | 「か」の後の Ctrl+A で、「か」が `0x01` より先に届く | ok |
| C6 | 「か」の後の Ctrl+Left で、「か」が `ESC [1;5D` より先に届く | ok |

### テスト用のアプリとの違い

- 届く順:gtk4-demo も、テスト用のアプリと同じく、未確定文字の消去(`preedit_string("", 0, 0)`)→ `commit_string` → `done` → `wl_keyboard` の key の順だった。設計に関わる違いは無い。
- done の数:gtk4-demo では、text-input の done の serial が速く進む(C6 の時点で 21〜31)。GTK が、カーソルの矩形などで text-input の commit を多く送るため(推測)。Kieli の commit の serial は、Seinas が input method へ送った done の数で、アプリの done の serial とは別のもの。食い違いは起きなかった。
- 未確定文字の見え方:gtk4-demo は下線つきで入力欄の中に、foot は端末のカーソルの所に描く。テスト用のアプリは行で書き出すだけ。
- foot は、確定した文字を pty へ UTF-8 で書き、Ctrl+A を `0x01`、Ctrl+Left を `ESC [1;5D` にする。テスト用のアプリは key の番号を書き出すだけ。
- 入力欄を空にするのに使った Delete(未確定文字が無いとき)は、Kieli が消費せず、アプリへ渡った(第 1 段階の決定のとおり)。

始めたプロセス(終わるときに pid で止めた):gtk の場面は 1081781・1081783・1081784・1081785、foot の場面は 1081803・1081805・1081806・1081829。
