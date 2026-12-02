//! 偽のコンポジタで、kieli-core とつないだ動きを確かめる(第 2 段階の 2-3。`docs/stage2-design.md` の 3・6)。
//!
//! keymap は jp106(半角/全角は evdev の 41)。起動したときは直接入力のモードなので、半角/全角でひらがなにする。

mod fake;

use std::time::Duration;

use fake::{Config, Fake, Kieli, Order, Seen, assert_only_known_messages, wait_exit};

const KEY_ESC: u32 = 1;
const KEY_BACKSPACE: u32 = 14;
const KEY_Y: u32 = 21;
const KEY_I: u32 = 23;
const KEY_ENTER: u32 = 28;
const KEY_A: u32 = 30;
const KEY_K: u32 = 37;
const KEY_ZENKAKU_HANKAKU: u32 = 41;
const KEY_SPACE: u32 = 57;
const KEY_F7: u32 = 65;
const KEY_LEFT: u32 = 105;
/// jp106 の modifiers の Control の mask。
const CONTROL: u32 = 4;
/// text-input-v3 の content_purpose の password。
const PURPOSE_PASSWORD: u32 = 8;

const QUIET: Duration = Duration::from_millis(150);

fn start(name: &str) -> (Fake, Kieli) {
    let config = Config::ime_socket();
    let keymap = config.keymap.clone();
    let fake = Fake::start(name, config);
    let kieli = fake.spawn_kieli(&[]);
    assert_eq!(fake.next(), Seen::InputMethod);
    assert_eq!(fake.next(), Seen::Grab);
    assert_eq!(fake.next(), Seen::VirtualKeyboard);
    assert_eq!(fake.next(), Seen::VirtualKeymap(keymap));
    (fake, kieli)
}

fn finish(fake: Fake, kieli: Kieli) {
    fake.order(Order::Disconnect);
    let (code, stderr) = wait_exit(kieli);
    assert_eq!(code, Some(13), "{stderr}");
    assert_only_known_messages(&stderr);
}

fn tap(fake: &Fake, key: u32) {
    fake.order(Order::Key(key, true));
    fake.order(Order::Key(key, false));
}

/// 入力文脈をアクティブにする(activate と done)。
fn activate(fake: &Fake) {
    fake.order(Order::Activate);
    fake.order(Order::Done);
}

/// 未確定文字の更新と commit が届くことを確かめる。
fn expect_preedit(fake: &Fake, text: &str, serial: u32) {
    let end = text.len() as i32;
    assert_eq!(fake.next(), Seen::Preedit(String::from(text), end, end));
    assert_eq!(fake.next(), Seen::Commit(serial));
}

/// 確定が届くことを確かめる(確定の後の未確定文字は空)。
fn expect_commit(fake: &Fake, text: &str, serial: u32) {
    assert_eq!(fake.next(), Seen::CommitString(String::from(text)));
    assert_eq!(fake.next(), Seen::Preedit(String::new(), 0, 0));
    assert_eq!(fake.next(), Seen::Commit(serial));
}

#[test]
fn c1_typing_shows_the_preedit_and_enter_commits() {
    let (fake, kieli) = start("c1");
    activate(&fake);
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    tap(&fake, KEY_K);
    expect_preedit(&fake, "ｋ", 1);
    tap(&fake, KEY_A);
    expect_preedit(&fake, "か", 1);
    tap(&fake, KEY_ENTER);
    expect_commit(&fake, "か", 1);
    // 消費したキーは、押下も「離した」も、アプリへ渡らない。
    fake.nothing_for(QUIET);
    finish(fake, kieli);
}

#[test]
fn c2_backspace_and_escape() {
    let (fake, kieli) = start("c2");
    activate(&fake);
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    tap(&fake, KEY_K);
    expect_preedit(&fake, "ｋ", 1);
    tap(&fake, KEY_Y);
    expect_preedit(&fake, "ｋｙ", 1);
    // 保留のローマ字の最後の 1 文字を消す。
    tap(&fake, KEY_BACKSPACE);
    expect_preedit(&fake, "ｋ", 1);
    tap(&fake, KEY_A);
    expect_preedit(&fake, "か", 1);
    tap(&fake, KEY_ESC);
    expect_preedit(&fake, "", 1);
    fake.nothing_for(QUIET);
    finish(fake, kieli);
}

#[test]
fn c3_keys_without_text_changes_send_nothing() {
    let (fake, kieli) = start("c3");
    activate(&fake);
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    tap(&fake, KEY_A);
    expect_preedit(&fake, "あ", 1);
    // 取っておいたキー(F7・Space・左)は、消費して何も送らない(返事の代わりの空の commit も送らない)。
    for key in [KEY_F7, KEY_SPACE, KEY_LEFT] {
        tap(&fake, key);
    }
    fake.nothing_for(QUIET);
    tap(&fake, KEY_ENTER);
    expect_commit(&fake, "あ", 1);
    finish(fake, kieli);
}

#[test]
fn c5_deactivate_cancels_and_the_mode_is_kept() {
    let (fake, kieli) = start("c5");
    activate(&fake);
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    tap(&fake, KEY_A);
    expect_preedit(&fake, "あ", 1);
    // 入力先を失ったら取り消し、何も送らない(アプリは text-input の leave で消す)。
    fake.order(Order::Deactivate);
    fake.order(Order::Done);
    fake.nothing_for(QUIET);
    // 新しい入力先では、前の未確定文字を持ち越さず、入力モードは引き継ぐ。serial は受けた done の数(3)。
    activate(&fake);
    tap(&fake, KEY_I);
    expect_preedit(&fake, "い", 3);
    finish(fake, kieli);
}

#[test]
fn c6_an_unused_key_is_sent_after_the_commit() {
    let (fake, kieli) = start("c6");
    activate(&fake);
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    tap(&fake, KEY_A);
    expect_preedit(&fake, "あ", 1);
    // Ctrl+A:commit_string → 未確定文字の消去 → commit(serial) → virtual-keyboard の key の順(決定 8)。
    fake.order(Order::Modifiers(CONTROL, 0, 0, 0));
    assert_eq!(fake.next(), Seen::VirtualModifiers(CONTROL, 0, 0, 0));
    tap(&fake, KEY_A);
    expect_commit(&fake, "あ", 1);
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_A, 1));
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_A, 0));
    fake.order(Order::Modifiers(0, 0, 0, 0));
    assert_eq!(fake.next(), Seen::VirtualModifiers(0, 0, 0, 0));
    finish(fake, kieli);
}

#[test]
fn c8_a_password_field_is_direct_and_the_mode_comes_back() {
    let (fake, kieli) = start("c8");
    activate(&fake);
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    // パスワードの欄:キーはそのままアプリへ渡る。
    fake.order(Order::ContentType(0, PURPOSE_PASSWORD));
    fake.order(Order::Done);
    tap(&fake, KEY_A);
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_A, 1));
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_A, 0));
    // ふつうの欄に戻ると、元のモード(ひらがな)で変換する。
    fake.order(Order::ContentType(0, 0));
    fake.order(Order::Done);
    tap(&fake, KEY_A);
    expect_preedit(&fake, "あ", 3);
    finish(fake, kieli);
}

#[test]
fn c12_outside_a_field_keys_pass_and_only_the_switch_key_is_consumed() {
    let (fake, kieli) = start("c12");
    // text-input を使わないアプリ(入力文脈がアクティブにならない):変換せず、キーはそのまま渡る。
    tap(&fake, KEY_A);
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_A, 1));
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_A, 0));
    // 切り替えのキーだけは消費して、入力モードを変える(押下も「離した」も渡らない)。
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    tap(&fake, KEY_A);
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_A, 1));
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_A, 0));
    // 入力欄に入ると、欄の外で切り替えたモード(ひらがな)で変換する。
    activate(&fake);
    tap(&fake, KEY_A);
    expect_preedit(&fake, "あ", 1);
    finish(fake, kieli);
}

#[test]
fn a_release_goes_where_its_press_went_across_activation() {
    // 2-3b から回したもの:消費した押下の「離した」が、アプリへ漏れない。
    let (fake, kieli) = start("release-routes");
    // 欄の外で切り替えのキーを押し(消費)、押したまま入力欄に入ってから離しても、「離した」は渡らない。
    fake.order(Order::Key(KEY_ZENKAKU_HANKAKU, true));
    activate(&fake);
    fake.order(Order::Key(KEY_ZENKAKU_HANKAKU, false));
    fake.nothing_for(QUIET);
    // 入力欄で文字を押し(消費)、押したまま入力欄を出てから離しても、「離した」は渡らない。
    fake.order(Order::Key(KEY_A, true));
    expect_preedit(&fake, "あ", 1);
    fake.order(Order::Deactivate);
    fake.order(Order::Done);
    fake.order(Order::Key(KEY_A, false));
    fake.nothing_for(QUIET);
    // 欄の外で押して(アプリへ渡した)、入力欄に入ってから離すと、「離した」はアプリへ渡る。
    fake.order(Order::Key(KEY_K, true));
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_K, 1));
    activate(&fake);
    fake.order(Order::Key(KEY_K, false));
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_K, 0));
    finish(fake, kieli);
}
