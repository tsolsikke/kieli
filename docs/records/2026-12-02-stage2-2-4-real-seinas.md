# 第 2 段階の 2-4:キーの繰り返しの確かめの記録(2026-12-02)

`tools/real-seinas.py`(passthrough・text-input・repeat の場面)で、本物の入れ子の Seinas に kieli-wayland をつないで確かめた結果です。

## 版

| もの | 版 |
| --- | --- |
| Kieli | 87c6998(作業ツリーの変更なし。debug ビルド) |
| Seinas | v0.4.1(66104bd。`~/workspace/hack-labs/kieli-deps/seinas`。repeat_info は 1 秒に 25 回、始めるまで 600 ms) |
| アプリ | Seinas のテスト用のアプリ `test-client window --text-input`・`--keyboard`(v0.4.1) |

## 結果

全部通った。repeat の場面:

| 確かめたこと | 結果 |
| --- | --- |
| a を 1.6 秒押し続けると、未確定文字が 1 字ずつ増える(更新 26 回) | ok |
| Backspace を押し続けると、未確定文字が空になったら止まり、Backspace はアプリへ渡らない | ok |
| 未確定文字があるときの左は、押し続けても繰り返さない(決定 9 の案 B) | ok |
| Shift を押しながら a を押し続け、途中で Shift を離すと、以後の繰り返しは「あ」になる(最後の未確定文字は「ＡＡＡＡＡＡＡＡＡＡＡあああああああああああああ」。決定 9 の案 Y) | ok |

passthrough(2-1)と text-input(2-3)の場面も、前の記録のとおり全部通った(2-4 で、前のものが壊れていない)。

偽のコンポジタのテスト(`crates/kieli-wayland/tests/repeat.rs`。repeat_info は 1 秒に 50 回、100 ms):文字の繰り返しと離したときの停止、Backspace が空で止まってアプリへ渡らないこと、左・Space・F7 を繰り返さないこと、切り替えのキーの長押しで 1 回だけ切り替わること、Shift の変化で繰り返す文字が変わること、Ctrl を押して繰り返せないキーになったら適用せずに止まり、「離した」もアプリへ渡らないこと。

始めたプロセス(終わるときに pid で止めた):passthrough は 1154944・1154946・1154947(kieli-wayland の 1154950・1154951 は自分で終わった)、text-input は 1154953・1154955・1154956・1154959・1154960・1154963、repeat は 1154967・1154969・1154970・1154973。
