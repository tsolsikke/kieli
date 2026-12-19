//! 異常の形(第 2 段階の 2-5。`docs/stage2-design.md` の 4、6 の C7・C14)。
//!
//! 切断・壊れた keymap・終わりにしないシグナル(EINTR)で、決めた終わりの値とログの文で終わるか、止まらず空回りしないか。
//! ログに、打ったキー・未確定文字・確定した文字が出ないか。

mod fake;

use std::thread;
use std::time::{Duration, Instant};

use kieli_wayland::memfd::MAX_KEYMAP_BYTES;

use fake::{Config, Fake, Kieli, Order, Seen, assert_only_known_messages, wait_exit};

const KEY_A: u32 = 30;
const KEY_K: u32 = 37;
const KEY_ENTER: u32 = 28;
const KEY_ZENKAKU_HANKAKU: u32 = 41;

/// `wl_keyboard` の keymap_format。
const FORMAT_NO_KEYMAP: u32 = 0;
const FORMAT_XKB_V1: u32 = 1;

const CONNECTED: &str = "connected to the compositor";
const READY: &str = "the input method is ready";
const DISCONNECTED: &str = "the connection to the compositor was closed";

/// 切断を受けてから終わるまでの上限。切断で止まらず、すぐに終わること。
const PROMPT: Duration = Duration::from_secs(2);

/// 1 秒あたりに使ってよい CPU の時間(ティック。ふつうは 1 ティックが 10 ms)。空回りすると 100 ティック近くになる。
const IDLE_TICKS_PER_SECOND: u64 = 10;

/// 入力文脈をアクティブにする(モードは直接入力のまま)。
fn start(name: &str, args: &[&str]) -> (Fake, Kieli) {
    start_with(name, args, &[])
}

fn start_with(name: &str, args: &[&str], envs: &[(&str, &str)]) -> (Fake, Kieli) {
    let config = Config {
        repeat: (50, 100),
        ..Config::ime_socket()
    };
    let keymap = config.keymap.clone();
    let fake = Fake::start(name, config);
    let kieli = fake.spawn_kieli_with(args, envs);
    assert_eq!(fake.next(), Seen::InputMethod);
    assert_eq!(fake.next(), Seen::Grab);
    assert_eq!(fake.next(), Seen::VirtualKeyboard);
    assert_eq!(fake.next(), Seen::VirtualKeymap(keymap));
    fake.order(Order::Activate);
    fake.order(Order::Done);
    (fake, kieli)
}

fn tap(fake: &Fake, key: u32) {
    fake.order(Order::Key(key, true));
    fake.order(Order::Key(key, false));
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

/// 切断して、すぐに終わりの値 13 で終わり、ログが「つないだ・準備ができた・切れた」の 3 行だけであることを確かめる。
fn disconnect_and_check(fake: Fake, kieli: Kieli) {
    let ordered = Instant::now();
    fake.order(Order::Disconnect);
    let (code, stderr) = wait_exit(kieli);
    let took = ordered.elapsed();
    assert_eq!(code, Some(13), "{stderr}");
    assert!(took < PROMPT, "切断から終わるまでに {took:?} かかった");
    let lines: Vec<&str> = stderr
        .lines()
        .map(|line| line.trim_start_matches("kieli-wayland: "))
        // 切れたときの行には、OS のエラーの種類(BrokenPipe など)が添わることがある。
        .map(|line| match line.rfind(" (") {
            Some(at) if line.ends_with(')') => &line[..at],
            _ => line,
        })
        .collect();
    assert_eq!(lines, [CONNECTED, READY, DISCONNECTED], "{stderr}");
}

/// 終わりの値 14 で、`line` の文を含むログを出して終わることを確かめる。
fn expect_failure(kieli: Kieli, line: &str) -> String {
    let (code, stderr) = wait_exit(kieli);
    assert_eq!(code, Some(14), "{stderr}");
    assert!(stderr.contains(line), "{stderr}");
    assert_only_known_messages(&stderr);
    stderr
}

// ---- (1) 切断 ----

#[test]
fn a_disconnection_with_a_preedit_ends_without_carrying_it() {
    let (fake, kieli) = start("cut-preedit", &[]);
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    tap(&fake, KEY_K);
    tap(&fake, KEY_A);
    wait_preedit(&fake, "か");
    disconnect_and_check(fake, kieli);
}

#[test]
fn a_disconnection_while_repeating_ends_promptly() {
    let (fake, kieli) = start("cut-repeat", &[]);
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    fake.order(Order::Key(KEY_A, true));
    wait_preedit(&fake, "あああ");
    // 繰り返しの締切が poll の期限になっていても、切断を受けたら、締切を待たずに終わる。
    disconnect_and_check(fake, kieli);
}

#[test]
fn a_disconnection_while_the_application_holds_a_key_ends_promptly() {
    let (fake, kieli) = start("cut-held", &[]);
    // 直接入力のモードの a は、アプリへ渡る。押したまま切る(離すのは Seinas の役目。4.1)。
    fake.order(Order::Key(KEY_A, true));
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_A, 1));
    disconnect_and_check(fake, kieli);
}

// ---- (2) 壊れた keymap ----

#[test]
fn a_keymap_not_in_the_xkb_format_ends_the_ime() {
    let (fake, kieli) = start("keymap-format", &[]);
    let bytes = fake::keymap_bytes("jp106", "jp");
    let size = bytes.len() as u32;
    fake.order(Order::KeymapRaw(FORMAT_NO_KEYMAP, bytes, size));
    expect_failure(kieli, "the keymap is not in the xkb format");
}

#[test]
fn an_empty_keymap_ends_the_ime() {
    let (fake, kieli) = start("keymap-empty", &[]);
    fake.order(Order::KeymapRaw(FORMAT_XKB_V1, b"x".to_vec(), 0));
    expect_failure(kieli, "cannot read the keymap");
}

#[test]
fn a_keymap_larger_than_its_file_ends_the_ime_without_a_crash() {
    // 名乗る大きさが fd の中身より大きい(上限の 1 MiB より小さい)。mmap で読むと、ファイルの終わりより先の
    // ページで SIGBUS になる。pread で読めば、足りないという誤りになる。
    let (fake, kieli) = start("keymap-short", &[]);
    let bytes = fake::keymap_bytes("jp106", "jp");
    let size = (bytes.len() + 64 * 1024) as u32;
    assert!(size as usize <= MAX_KEYMAP_BYTES);
    fake.order(Order::KeymapRaw(FORMAT_XKB_V1, bytes, size));
    expect_failure(kieli, "cannot read the keymap");
}

/// 本物の keymap の後ろを NUL で埋めて、`len` バイトにする(XKB は、初めの NUL までを読む)。
fn padded_keymap(len: usize) -> Vec<u8> {
    let mut bytes = fake::keymap_bytes("jp106", "jp");
    bytes.resize(len, 0);
    bytes
}

#[test]
fn a_keymap_over_the_limit_ends_the_ime_and_one_at_the_limit_is_taken() {
    // 上限ちょうど(1 MiB)は受け取り、virtual-keyboard へ渡す。
    let (fake, kieli) = start("keymap-limit", &[]);
    let bytes = padded_keymap(MAX_KEYMAP_BYTES);
    let size = bytes.len() as u32;
    fake.order(Order::KeymapRaw(FORMAT_XKB_V1, bytes.clone(), size));
    assert_eq!(fake.next(), Seen::VirtualKeymap(bytes));
    // 上限を 1 バイト越えるものは、中身が正しくても、読む前に断る。
    let bytes = padded_keymap(MAX_KEYMAP_BYTES + 1);
    let size = bytes.len() as u32;
    fake.order(Order::KeymapRaw(FORMAT_XKB_V1, bytes, size));
    expect_failure(kieli, "cannot read the keymap");
}

#[test]
fn a_broken_keymap_while_repeating_and_holding_ends_the_ime() {
    let (fake, kieli) = start("keymap-while-held", &[]);
    // アプリへ渡したキー(直接入力の k)を押したまま、ひらがなにして a を押し続ける。
    fake.order(Order::Key(KEY_K, true));
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_K, 1));
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    fake.order(Order::Key(KEY_A, true));
    wait_preedit(&fake, "あああ");
    fake.order(Order::Keymap(b"xkb_keymap {\0".to_vec()));
    expect_failure(kieli, "xkbcommon cannot compile the keymap");
}

// ---- (3) EINTR ----

/// `kieli` へ SIGUSR1 を、`interval` ごとに `count` 回送る。
fn sigusr1(kieli: &Kieli, count: usize, interval: Duration) {
    for _ in 0..count {
        // SAFETY: 自分が起こした子のプロセスの pid へ、シグナルを送るだけ。
        assert_eq!(
            unsafe { libc::kill(kieli.pid() as libc::pid_t, libc::SIGUSR1) },
            0
        );
        thread::sleep(interval);
    }
}

#[test]
fn signals_that_do_not_stop_the_ime_neither_stop_nor_spin_it_while_idle() {
    let (fake, kieli) = start("eintr-idle", &["--test-noop-sigusr1"]);
    // 何も待っていない poll(期限なし)の途中に、1 秒の間、5 ms ごとにシグナルを送る。
    let before = kieli.cpu_ticks();
    sigusr1(&kieli, 200, Duration::from_millis(5));
    let used = kieli.cpu_ticks() - before;
    println!("シグナルを送った 1 秒で使った CPU: {used} ティック");
    assert!(
        used <= IDLE_TICKS_PER_SECOND,
        "空回りしている({used} ティック)"
    );
    // その後も、キーを受けて変換する。
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    tap(&fake, KEY_A);
    wait_preedit(&fake, "あ");
    disconnect_and_check(fake, kieli);
}

#[test]
fn signals_that_do_not_stop_the_ime_do_not_starve_the_repeat() {
    let (fake, kieli) = start("eintr-repeat", &["--test-noop-sigusr1"]);
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    fake.order(Order::Key(KEY_A, true));
    wait_preedit(&fake, "あ");
    // 繰り返しの間隔(20 ms)より短い 5 ms ごとにシグナルを送る。poll が EINTR で戻るたびに期限を数え直すと、
    // 締切が来ないまま、繰り返しが止まる。
    let sender = {
        let pid = kieli.pid() as libc::pid_t;
        thread::spawn(move || {
            for _ in 0..200 {
                // SAFETY: 自分が起こした子のプロセスの pid へ、シグナルを送るだけ。
                unsafe { libc::kill(pid, libc::SIGUSR1) };
                thread::sleep(Duration::from_millis(5));
            }
        })
    };
    // 1 秒の間に、100 ms の後 20 ms ごと(およそ 45 回)。少なくとも 20 回は繰り返すこと。
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut updates = 0;
    while let Some(item) = fake.next_within(deadline.saturating_duration_since(Instant::now())) {
        if matches!(item, Seen::Preedit(..)) {
            updates += 1;
        }
    }
    sender.join().unwrap();
    println!("シグナルを送った 1 秒の繰り返し: {updates} 回");
    assert!(updates >= 20, "繰り返しが止まった({updates} 回)");
    fake.order(Order::Key(KEY_A, false));
    disconnect_and_check(fake, kieli);
}

#[test]
fn the_noop_signal_option_is_hidden_from_the_usage() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_kieli-wayland"))
        .arg("--help")
        .output()
        .unwrap();
    let usage = String::from_utf8(output.stdout).unwrap();
    assert!(usage.contains("--send-wait"), "{usage}");
    assert!(!usage.contains("sigusr1"), "{usage}");
}

// ---- (5) C14:ログに入力の中身が出ない ----

/// 打った文字・未確定文字・確定した文字が、ログに出ないことを確かめる。
/// `WAYLAND_DEBUG` を付けても(通信の中身を出す、ライブラリの機能)、出ないこと。
fn no_input_in_the_log(name: &str, envs: &[(&str, &str)]) -> String {
    let (fake, kieli) = start_with(name, &[], envs);
    // 直接入力のモードの k(アプリへ渡る)。
    tap(&fake, KEY_K);
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_K, 1));
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_K, 0));
    // ひらがなで「か」を打って確定する。
    tap(&fake, KEY_ZENKAKU_HANKAKU);
    tap(&fake, KEY_K);
    tap(&fake, KEY_A);
    wait_preedit(&fake, "か");
    tap(&fake, KEY_ENTER);
    loop {
        if let Seen::CommitString(text) = fake.next() {
            assert_eq!(text, "か");
            break;
        }
    }
    fake.order(Order::Disconnect);
    let (code, stderr) = wait_exit(kieli);
    assert_eq!(code, Some(13), "{stderr}");
    for secret in ["か", "ｋ", "preedit", "commit_string", "keysym", "Char("] {
        assert!(
            !stderr.contains(secret),
            "ログに「{secret}」が出た:\n{stderr}"
        );
    }
    assert_only_known_messages(&stderr);
    stderr
}

#[test]
fn the_log_has_no_keys_preedit_or_committed_text() {
    no_input_in_the_log("log-secret", &[]);
}

const DEBUG_REMOVED: &str =
    "WAYLAND_DEBUG was set and has been removed so that input does not reach the log";

#[test]
fn the_log_has_no_input_even_with_wayland_debug() {
    for value in ["1", "client"] {
        let stderr = no_input_in_the_log("log-secret-debug", &[("WAYLAND_DEBUG", value)]);
        // 外したことの 1 行が、ちょうど 1 回、最初に出る。通信の行(wl_ で始まるオブジェクトの名前)は出ない。
        let lines: Vec<&str> = stderr.lines().collect();
        assert_eq!(
            lines[0],
            format!("kieli-wayland: {DEBUG_REMOVED}"),
            "{stderr}"
        );
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.contains(DEBUG_REMOVED))
                .count(),
            1,
            "{stderr}"
        );
        assert!(!stderr.contains("wl_"), "{stderr}");
    }
}

#[test]
fn without_wayland_debug_nothing_is_said_about_it() {
    let stderr = no_input_in_the_log("log-no-debug", &[]);
    assert!(!stderr.contains("WAYLAND_DEBUG"), "{stderr}");
}

#[test]
fn the_ime_runs_on_a_single_thread() {
    // WAYLAND_DEBUG を外す所(main の最初)の前提:kieli-wayland は、スレッドを作らない。動いている間の数で確かめる。
    let (fake, kieli) = start("one-thread", &[]);
    let status = std::fs::read_to_string(format!("/proc/{}/status", kieli.pid())).unwrap();
    assert!(status.lines().any(|line| line == "Threads:\t1"), "{status}");
    disconnect_and_check(fake, kieli);
}
