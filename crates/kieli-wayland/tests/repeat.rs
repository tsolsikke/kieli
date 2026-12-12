//! IME が消費したキーの繰り返し(第 2 段階の 2-4。`docs/stage2-design.md` の 3.7、9 の決定 3・決定 9)。
//!
//! repeat_info は、1 秒に 50 回(20 ms ごと)、始めるまで 100 ms にする。

mod fake;

use std::time::Duration;

use kieli_wayland::log::Message;

use fake::{Config, Fake, Kieli, Order, Seen, assert_only_known_messages, wait_exit};

const KEY_BACKSPACE: u32 = 14;
const KEY_I: u32 = 23;
const KEY_A: u32 = 30;
const KEY_ZENKAKU_HANKAKU: u32 = 41;
const KEY_SPACE: u32 = 57;
const KEY_F7: u32 = 65;
const KEY_LEFT: u32 = 105;
const SHIFT: u32 = 1;
const CONTROL: u32 = 4;

/// 繰り返しが止まったと見なすまで待つ時間(間隔の 20 ms より十分長い)。
const QUIET: Duration = Duration::from_millis(250);

/// 入力文脈をアクティブにし、ひらがなのモードにする。
fn start(name: &str) -> (Fake, Kieli) {
    start_with(name, (50, 100))
}

/// `start` と同じ。grab へ送る repeat_info を `repeat` にする。
fn start_with(name: &str, repeat: (i32, i32)) -> (Fake, Kieli) {
    let config = Config {
        repeat,
        ..Config::ime_socket()
    };
    let keymap = config.keymap.clone();
    let fake = Fake::start(name, config);
    let kieli = fake.spawn_kieli(&[]);
    assert_eq!(fake.next(), Seen::InputMethod);
    assert_eq!(fake.next(), Seen::Grab);
    assert_eq!(fake.next(), Seen::VirtualKeyboard);
    assert_eq!(fake.next(), Seen::VirtualKeymap(keymap));
    fake.order(Order::Activate);
    fake.order(Order::Done);
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    (fake, kieli)
}

fn finish(fake: Fake, kieli: Kieli) -> String {
    fake.order(Order::Disconnect);
    let (code, stderr) = wait_exit(kieli);
    assert_eq!(code, Some(13), "{stderr}");
    assert_only_known_messages(&stderr);
    stderr
}

fn tap(fake: &Fake, key: u32) {
    fake.order(Order::Key(key, true));
    fake.order(Order::Key(key, false));
}

/// 届いたものを、`QUIET` の間なにも届かなくなるまで集める。止まらずに届き続けるなら、落とす。
fn collect(fake: &Fake) -> Vec<Seen> {
    let mut seen = Vec::new();
    while let Some(item) = fake.next_within(QUIET) {
        seen.push(item);
        assert!(seen.len() <= 200, "繰り返しが止まらない: {:?}", seen.last());
    }
    seen
}

/// 届いた未確定文字の並び。
fn preedits(seen: &[Seen]) -> Vec<String> {
    seen.iter()
        .filter_map(|item| match item {
            Seen::Preedit(text, _, _) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// 未確定文字の更新と commit のほかのもの(virtual-keyboard のキー、確定など)が無いことを確かめる。
fn only_preedits(seen: &[Seen]) {
    for item in seen {
        assert!(
            matches!(item, Seen::Preedit(..) | Seen::Commit(_)),
            "未確定文字の更新のほかのものが届いた: {item:?}"
        );
    }
}

/// 未確定文字が `text` になるまで待ち、続く commit も読む(途中の更新は読み飛ばす)。
fn wait_preedit(fake: &Fake, text: &str) {
    loop {
        if let Seen::Preedit(got, _, _) = fake.next()
            && got == text
        {
            assert!(matches!(fake.next(), Seen::Commit(_)));
            return;
        }
    }
}

#[test]
fn a_held_letter_repeats_and_stops_on_release() {
    let (fake, kieli) = start("repeat-letter");
    fake.order(Order::Key(KEY_A, true));
    std::thread::sleep(Duration::from_millis(400));
    fake.order(Order::Key(KEY_A, false));
    let seen = collect(&fake);
    only_preedits(&seen);
    let texts = preedits(&seen);
    // 押した 1 回と、100 ms の後に 20 ms ごとの繰り返し(400 ms で、およそ 15 回)。
    assert!(texts.len() >= 5, "繰り返しが少ない: {}", texts.len());
    for (index, text) in texts.iter().enumerate() {
        assert_eq!(*text, "あ".repeat(index + 1));
    }
    // 離した後は、繰り返さない。
    fake.nothing_for(QUIET);
    finish(fake, kieli);
}

#[test]
fn a_held_backspace_stops_when_the_preedit_is_empty_and_does_not_reach_the_application() {
    let (fake, kieli) = start("repeat-backspace");
    for _ in 0..3 {
        tap(&fake, KEY_A);
    }
    wait_preedit(&fake, "あああ");
    fake.order(Order::Key(KEY_BACKSPACE, true));
    let seen = collect(&fake);
    // 空になったら止まり、Backspace はアプリへ渡らない(押したままでも)。
    only_preedits(&seen);
    assert_eq!(preedits(&seen), ["ああ", "あ", ""]);
    fake.order(Order::Key(KEY_BACKSPACE, false));
    fake.nothing_for(QUIET);
    finish(fake, kieli);
}

#[test]
fn keys_that_change_no_text_do_not_repeat() {
    let (fake, kieli) = start("repeat-unsupported");
    tap(&fake, KEY_A);
    wait_preedit(&fake, "あ");
    // 未確定文字があるときの左・Space・F7 は、消費するが何もしないので、押し続けても繰り返さない(決定 9)。
    for key in [KEY_LEFT, KEY_SPACE, KEY_F7] {
        fake.order(Order::Key(key, true));
        fake.nothing_for(Duration::from_millis(300));
        fake.order(Order::Key(key, false));
    }
    fake.nothing_for(QUIET);
    finish(fake, kieli);
}

#[test]
fn a_held_switch_key_switches_once() {
    let (fake, kieli) = start("repeat-switch");
    fake.order(Order::Key(KEY_ZENKAKU_HANKAKU, true));
    std::thread::sleep(Duration::from_millis(300));
    fake.order(Order::Key(KEY_ZENKAKU_HANKAKU, false));
    // 1 回だけ切り替わる(ひらがな → 直接入力)。何度も切り替われば、ここで直接入力かどうかが定まらない。
    tap(&fake, KEY_A);
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_A, 1));
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_A, 0));
    finish(fake, kieli);
}

#[test]
fn shift_changes_while_holding_change_the_repeated_letter() {
    // 決定 9(案 Y):繰り返すたびに、今の XKB の状態で Event を作り直す。
    let (fake, kieli) = start("repeat-shift");
    fake.order(Order::Modifiers(SHIFT, 0, 0, 0));
    assert_eq!(fake.next(), Seen::VirtualModifiers(SHIFT, 0, 0, 0));
    fake.order(Order::Key(KEY_A, true));
    wait_preedit(&fake, "ＡＡＡ");
    // Shift を離すと、以後は a(ローマ字の「あ」)。
    fake.order(Order::Modifiers(0, 0, 0, 0));
    let mut after_release = None;
    while after_release.is_none() {
        match fake.next() {
            Seen::Preedit(text, _, _) if text.ends_with('あ') => after_release = Some(text),
            Seen::Preedit(..) | Seen::Commit(_) | Seen::VirtualModifiers(..) => {}
            other => panic!("思わぬもの: {other:?}"),
        }
    }
    // Shift を押し直すと、以後は A。
    fake.order(Order::Modifiers(SHIFT, 0, 0, 0));
    loop {
        match fake.next() {
            Seen::Preedit(text, _, _) if text.ends_with('Ａ') && text.contains('あ') => break,
            Seen::Preedit(..) | Seen::Commit(_) | Seen::VirtualModifiers(..) => {}
            other => panic!("思わぬもの: {other:?}"),
        }
    }
    fake.order(Order::Key(KEY_A, false));
    fake.order(Order::Modifiers(0, 0, 0, 0));
    let seen = collect(&fake);
    // 離した後に届くのは、modifiers を戻したことだけ(A の「離した」はアプリへ渡らない)。
    for item in &seen {
        assert!(
            matches!(
                item,
                Seen::Preedit(..) | Seen::Commit(_) | Seen::VirtualModifiers(..)
            ),
            "{item:?}"
        );
    }
    finish(fake, kieli);
}

#[test]
fn a_modifier_that_makes_the_key_unrepeatable_stops_without_applying() {
    let (fake, kieli) = start("repeat-ctrl");
    fake.order(Order::Key(KEY_A, true));
    wait_preedit(&fake, "ああ");
    // Ctrl を押すと、作り直した Event は Ctrl+A(Kieli が使わないキー)で、前の判定が偽。
    // 適用せずに止まる(確定してから渡す、は起きない)。
    fake.order(Order::Modifiers(CONTROL, 0, 0, 0));
    let seen = collect(&fake);
    for item in &seen {
        assert!(
            matches!(
                item,
                Seen::Preedit(..) | Seen::Commit(_) | Seen::VirtualModifiers(..)
            ),
            "止まらずに適用した: {item:?}"
        );
    }
    // Ctrl を離しても、繰り返しは止まったまま。A の「離した」も、アプリへ渡らない(押したときの配り先のまま)。
    fake.order(Order::Modifiers(0, 0, 0, 0));
    assert_eq!(fake.next(), Seen::VirtualModifiers(0, 0, 0, 0));
    fake.nothing_for(QUIET);
    fake.order(Order::Key(KEY_A, false));
    fake.nothing_for(QUIET);
    finish(fake, kieli);
}

#[test]
fn a_negative_repeat_info_is_logged_and_nothing_repeats() {
    let broken = Message::RepeatInfoInvalid.text();
    for (name, repeat) in [
        ("repeat-negative-rate", (-50, 100)),
        ("repeat-negative-delay", (50, -100)),
    ] {
        let (fake, kieli) = start_with(name, repeat);
        fake.order(Order::Key(KEY_A, true));
        std::thread::sleep(Duration::from_millis(400));
        fake.order(Order::Key(KEY_A, false));
        // 押した 1 回だけで、繰り返さない。
        let seen = collect(&fake);
        only_preedits(&seen);
        assert_eq!(preedits(&seen), ["あ"], "{repeat:?}");
        let stderr = finish(fake, kieli);
        assert_eq!(
            stderr.lines().filter(|line| line.ends_with(broken)).count(),
            1,
            "{repeat:?}: {stderr}"
        );
        // 値そのものは、ログに出さない。
        assert!(
            !stderr.contains("-50") && !stderr.contains("-100"),
            "{stderr}"
        );
    }
    // ふつうの値では、そのログは出ない。
    let (fake, kieli) = start("repeat-valid-info");
    let stderr = finish(fake, kieli);
    assert!(!stderr.contains(broken), "{stderr}");
}

#[test]
fn pressing_another_key_while_repeating_moves_the_repeat_to_the_new_key() {
    let (fake, kieli) = start("repeat-other-key");
    fake.order(Order::Key(KEY_A, true));
    wait_preedit(&fake, "あああ");
    // a を押したまま i を押し続けると、a の繰り返しは止まり、以後は「い」が繰り返す。
    fake.order(Order::Key(KEY_I, true));
    let mut held = None;
    loop {
        match fake.next() {
            Seen::Preedit(text, _, _) if text.ends_with("いいい") => {
                held = held.or(Some(text));
                break;
            }
            Seen::Preedit(text, _, _) if text.ends_with('い') => held = held.or(Some(text)),
            Seen::Preedit(..) | Seen::Commit(_) => {}
            other => panic!("思わぬもの: {other:?}"),
        }
    }
    // 「い」の後ろに「あ」が入らない(a の繰り返しは戻らない)。
    let first = held.unwrap();
    let base = first.trim_end_matches('い');
    fake.order(Order::Key(KEY_I, false));
    let seen = collect(&fake);
    only_preedits(&seen);
    for text in preedits(&seen) {
        assert!(text.starts_with(base), "{text}");
        assert!(text[base.len()..].chars().all(|c| c == 'い'), "{text}");
    }
    // i を離した後は、まだ押している a も繰り返さない。
    fake.nothing_for(QUIET);
    fake.order(Order::Key(KEY_A, false));
    fake.nothing_for(QUIET);
    finish(fake, kieli);
}

#[test]
fn pressing_an_unrepeatable_key_while_repeating_stops_the_repeat() {
    let (fake, kieli) = start("repeat-other-left");
    fake.order(Order::Key(KEY_A, true));
    wait_preedit(&fake, "あああ");
    // a を押したまま左を押し続けると、a の繰り返しは止まり、左は繰り返さない(何も繰り返さない)。
    fake.order(Order::Key(KEY_LEFT, true));
    let seen = collect(&fake);
    // 左を押す前に打った分の更新は届いてよい。左はアプリへ渡らない(消費して何もしない)。
    only_preedits(&seen);
    fake.nothing_for(QUIET);
    fake.order(Order::Key(KEY_LEFT, false));
    fake.nothing_for(QUIET);
    fake.order(Order::Key(KEY_A, false));
    fake.nothing_for(QUIET);
    finish(fake, kieli);
}
