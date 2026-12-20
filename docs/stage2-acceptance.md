# 第 2 段階の確かめ(受け入れの判定の材料)

第 2 段階(kieli-wayland と、Seinas との統合)の完了条件 C1〜C15(`docs/stage2-design.md` の 6)と、それぞれを何で確かめたかの表です。

この表は 2026-12-21 の時点のものです。第 2 段階を完了とするかは、運用者の手の確かめ(`docs/stage2-manual-check.md`)の後に、レビューの側が決めます。

## 1. 確かめに使ったもの

| 呼び方 | 中身 |
| --- | --- |
| 偽 | 偽のコンポジタ(`crates/kieli-wayland/tests/fake/mod.rs`)に kieli-wayland の実行ファイルをつなぐテストと、kieli-wayland のユニットテスト。`cargo test` と `tools/check.sh` で動く(CI でも動く) |
| 本物 | `tools/real-seinas.py`。本物の入れ子の Seinas(親は seinas-standalone の fake screen)に kieli-wayland をつなぎ、テスト用の入力インターフェースからキーを送る。場面の名前を「本物の c8」のように書く |
| 手 | 運用者が、WSLg の中の Seinas で、キーを手で打って確かめる(`docs/stage2-manual-check.md` の手順の番号) |

版は、2026-12-19 の確かめのもの(`docs/records/2026-12-19-stage2-2-6-real-seinas.md`):

- Kieli は 241f5a1。
- Seinas は main の 764ee1b。
- foot は 1.16.2、gtk4-demo は 4.14.5。

本物の場面は、debug ビルドと、musl の静的ビルドの両方で、全部通った。

## 2. C1〜C15

| # | 条件(短く) | 偽 | 本物 | 手 | 状態 |
| --- | --- | --- | --- | --- | --- |
| C1 | ローマ字のひらがなが未確定文字として出て、Enter で確定する | `c1_typing_shows_the_preedit_and_enter_commits`、`ime::tests::typing_updates_the_preedit_and_enter_commits` | text-input の C1(テスト用のアプリ)、gtk の C1(gtk4-demo)、foot の C1 | 手順 2・3 | 偽と本物は確かめた。手は運用者の確かめ待ち |
| C2 | Backspace(保留のローマ字から)と Esc が、未確定文字に正しく出る | `c2_backspace_and_escape` | text-input の C2、gtk の C2 | 手順 2 | 偽と本物は確かめた。手は確かめ待ち |
| C3 | 文字を出さないキーで、直接の道に戻らない | `c3_keys_without_text_changes_send_nothing`、`ime::tests::keys_without_text_changes_send_nothing` | text-input の C3(F7・Space・左) | ― | 確かめた |
| C4 | 使わないキーが virtual-keyboard でアプリへ届き、押下と解放が組になる。修飾キーとキーの番号が合う | `keys_come_back_unchanged_through_the_virtual_keyboard`、`a_new_keymap_reaches_the_virtual_keyboard`、`keymap::tests` の 15 件 | passthrough(押下と解放の組、Shift+A。kieli-wayland を止めている間は届かないこと) | 手順 2 | 偽と本物は確かめた |
| C5 | フォーカスの切り替えで未確定文字が取り消され、前のアプリへの応答が新しいアプリへ入らない。モードは引き継ぐ | `c5_deactivate_cancels_and_the_mode_is_kept`、`ime::tests::deactivate_cancels_and_sends_nothing_and_the_mode_is_kept` | text-input の C5(新しいウィンドウ、Alt+F6) | 手順 4 | 偽と本物は確かめた。手は確かめ待ち |
| C6 | 確定してから渡す順(commit_string → commit → virtual-keyboard の key)で、本物のアプリで確定が先に効く | `c6_an_unused_key_is_sent_after_the_commit`、`ime::tests::an_unused_key_commits_first_then_goes_to_the_application` | text-input の C6、gtk の C6(Ctrl+A・Ctrl+Left。アプリの WAYLAND_DEBUG の記録と画面)、foot の C6(Ctrl+A・Ctrl+Left。端末へ届いたバイト列) | 手順 3 | 偽と本物は確かめた |
| C7 | 切断・緊急解除で、アプリに未確定文字や押されたキーが残らず、次のキーが直接届く。繰り返しを止め、持ち越さずに終わる。EAGAIN・部分送信・EINTR で止まらず、空回りしない | `tests/failures.rs` の切断の 3 件と EINTR の 2 件、`tests/send_stall.rs` の 8 件、`wait::tests` の 9 件、`sigterm_ends_the_ime_cleanly`・`sigint_ends_the_ime_cleanly` | passthrough の緊急解除、failures(未確定文字と繰り返しがあるときの緊急解除、解除の直後のつなぎ直し、seinas の再起動) | 手順 5 | 偽と本物は確かめた。手は確かめ待ち |
| C8 | パスワードの欄で直接入力になり、ふつうの欄に戻ると元のモードで変換する | `c8_a_password_field_is_direct_and_the_mode_comes_back`、`ime::tests::a_password_field_is_direct_and_the_mode_comes_back`、`ime::tests::activate_resets_an_earlier_content_type`、`ime::tests::moving_to_a_hidden_field_drops_the_preedit` | c8(テスト用のアプリの `--content-type password,hidden-text,sensitive-data` と、`content-type` の行での切り替え)、c8-late(アプリを先に起こし、後から kieli-wayland をつなぐ) | 手順 6 | 偽と本物は確かめた。つなぐ順の制限は無い(2026-12-21 に取り消した。下の 3) |
| C9 | 消費したキーは repeat_info に従って繰り返し、遅れた分をまとめない。途中で消費しなくなってもアプリへ急に渡さない。切り替えのキーの長押しは 1 回だけ | `tests/repeat.rs` の 9 件、`repeat::tests` の 8 件(時計を差し替えたもの) | repeat(a・Backspace・左・Shift の変化) | 手順 7 | 偽と本物は確かめた。手は確かめ待ち |
| C10 | キーを押してからアプリに未確定文字が出るまでの時間を測る。基準(暫定、2026-12-19):Kieli が足す遅れ(Kieli が無いときとの差)が、中央値で 5 ms 以下、90 % 点で 10 ms 以下 | ― | latency(release、50 回ずつ。2026-12-20、Kieli 3ec89de)。足した遅れは、直接入力が中央値 0.15 ms・90 % 点 0.14 ms、未確定文字が中央値 0.10 ms・90 % 点 0.10 ms | ― | 暫定の基準を満たした(`docs/records/2026-12-20-stage2-2-6-latency-keymap.md`) |
| C11 | keymap の変更で、新しい keymap で読み、virtual-keyboard にも渡す。繰り返しは止まる | `a_new_keymap_reaches_the_virtual_keyboard`、`keymap::tests::a_new_keymap_replaces_the_old_one` | ― | ― | 偽だけ確かめた。本物は持ち越し:Seinas の Smithay に、keymap の変更を grab へ送る 8a270232 が、まだ入っていない(Seinas の `docs/smithay-patches.md` の「取り込む候補」) |
| C12 | text-input を使わないアプリでは変換せず、キーがそのまま届く。欄の外でも、切り替えのキーだけは消費する | `c12_outside_a_field_keys_pass_and_only_the_switch_key_is_consumed`、`ime::tests::outside_a_field_only_the_switch_keys_are_consumed` | text-input の C12 | ― | 確かめた |
| C13 | 入れ子(WSLg)で、親の IME との二重変換が起きない | ― | ― | 手順 8 | 運用者の確かめ待ち |
| C14 | ログに、キー・未確定文字・確定した文字が出ない。ライブラリが標準エラーへ直に書く所も止める | `the_log_has_no_keys_preedit_or_committed_text`、`the_log_has_no_input_even_with_wayland_debug`、`without_wayland_debug_nothing_is_said_about_it`、`the_ime_runs_on_a_single_thread`、どのテストでも見ている `assert_only_known_messages` | どの場面でも、kieli-wayland のログが決まった文だけであること。failures では WAYLAND_DEBUG=1 で起こしても、通信の中身が出ないこと | ― | 確かめた。守るのは Kieli 自身の出力だけで、Seinas やアプリのログは守らない(設計文書の C14) |
| C15 | 検査と CI が通る。kieli-core は no_std と依存の一覧を保つ。kieli-wayland は musl の静的ビルドと実行が通る | `tools/check.sh`(fmt・clippy・test・rustdoc・no_std・kieli-core の依存)、`tools/check-sabotage.sh`(18 件の壊し方) | musl の静的ビルド(`tools/build-musl.sh`)で、all の 30 件が通った | ― | 確かめた。CI は 7e90edb で success |

## 3. 持ち越しと制限

| もの | 中身 | 持ち越す先 |
| --- | --- | --- |
| C11 の本物 | Seinas が Smithay の 8a270232 を取り込むまで、入れ子で親の keymap に置き換わると、Kieli は古い keymap のままキーを読む(設計文書の 2.3) | Seinas の側の作業の後 |
| ZeikOS の上での動き | 届いた keymap は `pread` で読むので、今の ZeikOS(`pread64` が ENOSYS)では読めずに終わる(決まった文を出す)。ZeikOS では、Seinas の IME のソケットの道もまだ通らない | ZeikOS と Seinas の側の作業の後 |
| 手の確かめ | 手順 1〜8 | 運用者の都合に合わせる。12-31 までに済まなければ持ち越す |

取り消したもの:

- C8 の順の制限(2026-12-19 に書いた「アプリが入力欄を有効にした後でつないだ IME には、content_type が届かない」と、「kieli-wayland を先につなぐ」という注意)は、2026-12-21 に取り消した。Seinas の側で調べ直した結果、IME がつながるとアプリが欄を有効にし直し、入力の種類は activate と done の間に届くことが分かった(Seinas の 872f6b8 で、`docs/ime.md` の記載を直し、テストを足した)。12-13 の Seinas の確かめで、テストのヘルパーが行を捨てていたための見間違いだった。Kieli の側でも、c8-late の場面で、Seinas 764ee1b のまま、後からつないだ kieli-wayland でパスワードの欄が直接入力になることを確かめた。
