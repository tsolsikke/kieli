# 第 2 段階の 2-5:異常の形の確かめの記録(2026-12-19)

切断・緊急解除・Seinas の再起動・壊れた keymap・終わりにしないシグナル(EINTR)・ログの中身(C7・C14)を、偽のコンポジタのテストと、本物の入れ子の Seinas(`tools/real-seinas.py`)で確かめた結果です。

## 版

| もの | 版 |
| --- | --- |
| Kieli | 88cd007(作業ツリーの変更なし。debug ビルド) |
| Seinas | v0.4.1(66104bd。`~/workspace/hack-labs/kieli-deps/seinas`) |
| アプリ | Seinas のテスト用のアプリ `test-client window --text-input`・`--keyboard`(v0.4.1) |

## 2-5 で見つけて直したもの

新しいテストで、次の 3 つが見つかった。どれも直した後に、テストと壊し方(`tools/check-sabotage.sh`)で固めた。

| 見つけたこと | 直し方 | テストと壊し方 |
| --- | --- | --- |
| 繰り返しの間隔(20 ms)より短い間隔で、終わりにしないシグナルが届き続けると、キーの繰り返しが止まる(1 秒で 0 回)。poll が EINTR で戻るたびに、同じ残りの時間でやり直していた | 締切の時刻を渡し、やり直すたびに残りを数え直す。retry の 10 ms の期限も同じ形にした(設計文書の 4.4) | `signals_that_do_not_stop_the_ime_do_not_starve_the_repeat`、`wait.rs` のユニットテスト 2 つ。壊し方 `eintr_stale` |
| 名乗る大きさが fd の中身より大きい keymap が届くと、ログを出さずにシグナルで落ちる(mmap で、ファイルの終わりより先のページを読むため。SIGBUS と推測) | mmap をやめて `pread` だけで読み、足りなければ決まった文を出して終わりの値 14 で終わる。大きさの上限は 1 MiB(設計文書の 2.4) | `a_keymap_larger_than_its_file_ends_the_ime_without_a_crash`、`a_keymap_over_the_limit_ends_the_ime_and_one_at_the_limit_is_taken`。壊し方 `keymap_mmap` |
| `WAYLAND_DEBUG=1` で起こすと、wayland-backend が、未確定文字・確定した文字を含む通信を標準エラーへ出す | main の最初の文で `WAYLAND_DEBUG` を外し、外したことだけを決まった文で 1 行出す(設計文書の C14) | `the_log_has_no_input_even_with_wayland_debug`、`without_wayland_debug_nothing_is_said_about_it`、`the_ime_runs_on_a_single_thread`。壊し方 `wayland_debug` |

## 偽のコンポジタのテスト(`crates/kieli-wayland/tests/failures.rs`)

15 件、全部通った。

| 確かめたこと | 結果 |
| --- | --- |
| 未確定文字があるとき・繰り返しの途中・アプリへ渡したキーを押したまま、の 3 つで切断すると、2 秒以内に終わりの値 13 で終わり、ログは「つないだ・準備ができた・切れた」の 3 行だけ | ok |
| keymap の形式が XKB でない・大きさ 0・大きさがファイルより大きい・上限(1 MiB)を越える・繰り返しと押したままのキーがあるときに壊れた keymap が届く、で、終わりの値 14 と決まった文で終わる。上限ちょうどは受け取る | ok |
| 何も待っていないときに、5 ms ごとに SIGUSR1 を 1 秒送っても、空回りしない(CPU は 0 ティック)。その後も変換する | ok |
| 繰り返しの途中に、5 ms ごとに SIGUSR1 を 1 秒送っても、繰り返しが続く | ok |
| テストのときだけの起動の指定(`--test-noop-sigusr1`)は、使い方の文に出ない | ok |
| 打った文字・未確定文字・確定した文字が、ログに出ない(`WAYLAND_DEBUG` なし、`1`、`client`)。外したことの 1 行は、設定されていたときだけ出る | ok |
| kieli-wayland のスレッドは 1 つ(`WAYLAND_DEBUG` を外す所の前提) | ok |

送りの詰まり(EAGAIN・部分送信・送り待ちの上限・詰まった中の切断)は、2-3b の `tests/send_stall.rs` で確かめたもののまま。

## 本物の Seinas(`tools/real-seinas.py --scenario all`)

26 件、全部通った(passthrough・text-input・repeat は、前の記録のとおり)。足した failures の場面:

| 確かめたこと | 結果 |
| --- | --- |
| 未確定文字(「か」の後に a を押し続けて繰り返している間)があるときの緊急解除(Alt+Shift+F12)で、kieli-wayland は終わりの値 13 ですぐに終わり(解除のキーを送り始めてから終わるまでを測った値は、小数点以下 2 桁で 0.00 秒)、アプリの未確定文字が消える(`reset preedit`) | ok |
| 解除の後は、次のキー(X)が押下と解放の組で直接届き、未確定文字が出ない | ok |
| 解除のすぐ後(待たずに)に kieli-wayland を手で起こし直すと、1 回目でつながる(unavailable は届かなかった) | ok |
| つなぎ直した kieli-wayland は直接入力から始まり(モードも未確定文字も持ち越さない)、変換して確定できる | ok |
| 入れ子の seinas を、控えた pid へ SIGTERM を送って止めると、kieli-wayland は終わりの値 13 で終わる | ok |
| seinas と kieli-wayland を起こし直すと、また変換できる | ok |
| 再起動の後の kieli-wayland を `WAYLAND_DEBUG=1` で起こしても、通信の中身がログに出ず、外したことの 1 行が出る | ok |
| kieli-wayland のログは決まった文だけ | ok |

記録しておくこと(判定はしていない):

- 緊急解除のときに押し続けていた a を離すと、アプリには `keyboard leave`、`keyboard enter keys 30`(押されたままのキーとして a が入る)、`modifiers 0 0 0 0`、`key 30 released` の順に届いた。押下はアプリへ届いていないが、enter のキーの一覧で押されていることが伝わり、解放と組になる。
- 解除の直後のつなぎ直しで unavailable が届くか(設計文書の 4.2 の推測)は、1 回だけ試して、届かなかった。届くことがあるかは、回数を重ねていないので分からない。
- 入れ子の seinas を止めた後も、ソケットのファイル(`seinas-0`・`seinas-0-ime`)は残る。起こし直した seinas は、同じ名前を取り直す。

始めたプロセス(pid で止めた):

- passthrough:265655・265657・265658(kieli-wayland の 265661・265662 は、自分で終わった)
- text-input:265665・265667・265668・265671・265672・265675
- repeat:265680・265682・265683・265686
- failures:
  - 入れ子の seinas の 265690 は、場面の中で SIGTERM で止めた。
  - kieli-wayland の 265694・265695 と、ウィンドウの 265691 は、自分で終わった。
  - kieli-wayland の 265701 は、場面の中で SIGTERM で止めた。
  - 265688・265697・265698 は、終わるときに止めた。
