//! 送りが詰まったときの扱い(第 2 段階の 2-3b。`docs/stage2-design.md` の 2.5、9 の決定 1)。
//!
//! 偽のコンポジタが、kieli-wayland から届く要求を読まない形で、送りを詰まらせる。
//! kieli-wayland は、詰まっている間に止まったり空回りしたりせず、読み直されたら、詰まっていた要求を順に送り終える。
//! 送り待ちの量が上限を越えたら、名前のある行を出して、終わりの値 15 で終わる。

mod fake;

use std::thread;
use std::time::{Duration, Instant};

use fake::{Config, Fake, Kieli, Order, Seen, assert_only_known_messages, wait_exit};

const KEY_A: u32 = 30;
const STALLED: &str = "the compositor does not read the requests; waiting to send";
const RESUMED: &str = "the waiting requests were sent";
const FULL: &str = "too many requests wait for the compositor; the compositor seems to be stuck";

/// 詰まっている間に、1 秒あたりに使ってよい CPU の時間(ティック。ふつうは 1 ティックが 10 ms)。
/// 空回りすると、1 秒あたり 100 ティック近くになる。
const IDLE_TICKS_PER_SECOND: u64 = 10;

fn ready(fake: &Fake, keymap: &[u8]) {
    assert_eq!(fake.next(), Seen::InputMethod);
    assert_eq!(fake.next(), Seen::Grab);
    assert_eq!(fake.next(), Seen::VirtualKeyboard);
    assert_eq!(fake.next(), Seen::VirtualKeymap(keymap.to_vec()));
}

/// 読まない形にしてから、kieli-wayland が詰まったと言うまで、押下と解放の組を送る。送った組の数を返す。
fn stall(fake: &Fake, kieli: &Kieli) -> usize {
    fake.order(Order::Stall(true));
    let mut taps = 0;
    let deadline = Instant::now() + fake::WAIT;
    while !kieli.has_said(STALLED) {
        assert!(
            Instant::now() < deadline,
            "送りが詰まらない({taps} 組を送った)"
        );
        fake.order(Order::Taps(KEY_A, 200));
        taps += 200;
        thread::sleep(Duration::from_millis(20));
    }
    println!("詰まるまでに送った組: {taps}");
    taps
}

/// 詰まっている間、`seconds` 秒で使った CPU の時間が、空回りでないことを確かめる。
fn assert_idle_while_stalled(kieli: &Kieli, seconds: u64) {
    let before = kieli.cpu_ticks();
    thread::sleep(Duration::from_secs(seconds));
    let used = kieli.cpu_ticks() - before;
    println!("詰まっている {seconds} 秒で使った CPU: {used} ティック");
    assert!(
        used <= IDLE_TICKS_PER_SECOND * seconds,
        "詰まっている間に空回りしている({seconds} 秒で {used} ティック)"
    );
}

/// 詰まらせて、止まらず空回りせず、読み直されたら全部を順に送り終えることを確かめる。
fn stall_and_resume(name: &str, args: &[&str]) {
    let config = Config::ime_socket();
    let keymap = config.keymap.clone();
    let fake = Fake::start(name, config);
    let kieli = fake.spawn_kieli(args);
    ready(&fake, &keymap);

    let taps = stall(&fake, &kieli);
    assert_idle_while_stalled(&kieli, 1);

    fake.order(Order::Stall(false));
    // 詰まっていた要求(部分送信の残りを含む)が、欠けず、重ならず、順に届く。
    for index in 0..taps {
        assert_eq!(
            fake.next(),
            Seen::VirtualKey(KEY_A, 1),
            "{index} 組目の押下"
        );
        assert_eq!(
            fake.next(),
            Seen::VirtualKey(KEY_A, 0),
            "{index} 組目の解放"
        );
    }
    kieli.wait_for(RESUMED);

    // 詰まりが解けた後も、ふつうに動く。
    fake.order(Order::Taps(KEY_A, 1));
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_A, 1));
    assert_eq!(fake.next(), Seen::VirtualKey(KEY_A, 0));

    fake.order(Order::Disconnect);
    let (code, stderr) = wait_exit(kieli);
    assert_eq!(code, Some(13), "{stderr}");
    assert_only_known_messages(&stderr);
}

#[test]
fn a_stalled_send_waits_with_pollout_and_resumes() {
    stall_and_resume("stall-pollout", &[]);
}

#[test]
fn a_stalled_send_waits_with_retries_and_resumes() {
    // ZeikOS 向けの動き方(POLLOUT を使わず、期限つきの poll で送り直す)を、Linux の上で確かめる。
    stall_and_resume("stall-retry", &["--send-wait", "retry"]);
}

/// 詰まったまま送り続けると、上限を越えて終わる。
fn overflow(name: &str, args: &[&str]) {
    let config = Config::ime_socket();
    let keymap = config.keymap.clone();
    let fake = Fake::start(name, config);
    let mut kieli = fake.spawn_kieli(args);
    ready(&fake, &keymap);
    stall(&fake, &kieli);
    let deadline = Instant::now() + fake::WAIT;
    while kieli.is_running() {
        assert!(Instant::now() < deadline, "上限を越えても終わらない");
        fake.order(Order::Taps(KEY_A, 200));
        thread::sleep(Duration::from_millis(20));
    }
    let (code, stderr) = wait_exit(kieli);
    assert_eq!(code, Some(15), "{stderr}");
    assert!(stderr.contains(FULL), "{stderr}");
    assert_only_known_messages(&stderr);
}

// 上限は既定の値(64 KiB)のまま確かめる。上限は、最後に送り終えてから出した要求の合計なので、
// 1 度に届いたキーの多さ(このテストでは 200 組 = 8,000 バイト)より小さくすると、詰まる前に越える。
#[test]
fn too_many_waiting_requests_end_the_ime_with_pollout() {
    overflow("overflow-pollout", &[]);
}

#[test]
fn too_many_waiting_requests_end_the_ime_with_retries() {
    overflow("overflow-retry", &["--send-wait", "retry"]);
}

#[test]
fn the_limit_can_be_changed() {
    // 上限を、1 度に届くキーより小さくすると、詰まる前でも越えて終わる(上限の値が効いていること)。
    let config = Config::ime_socket();
    let keymap = config.keymap.clone();
    let fake = Fake::start("small-limit", config);
    let kieli = fake.spawn_kieli(&["--max-pending-bytes", "4096"]);
    ready(&fake, &keymap);
    fake.order(Order::Taps(KEY_A, 200));
    let (code, stderr) = wait_exit(kieli);
    assert_eq!(code, Some(15), "{stderr}");
    assert!(stderr.contains(FULL), "{stderr}");
}

/// 詰まっている間に接続が切れても、止まらずに終わる。
fn disconnect_while_stalled(name: &str, args: &[&str]) {
    let config = Config::ime_socket();
    let keymap = config.keymap.clone();
    let fake = Fake::start(name, config);
    let kieli = fake.spawn_kieli(args);
    ready(&fake, &keymap);
    stall(&fake, &kieli);
    fake.order(Order::Disconnect);
    let (code, stderr) = wait_exit(kieli);
    assert_eq!(code, Some(13), "{stderr}");
    assert_only_known_messages(&stderr);
}

#[test]
fn a_disconnection_while_stalled_ends_the_ime_with_pollout() {
    disconnect_while_stalled("stall-disconnect-pollout", &[]);
}

#[test]
fn a_disconnection_while_stalled_ends_the_ime_with_retries() {
    disconnect_while_stalled("stall-disconnect-retry", &["--send-wait", "retry"]);
}

#[test]
fn sigterm_while_stalled_ends_the_ime_cleanly() {
    // 詰まって POLLOUT を待っている poll も、SIGTERM の EINTR で戻り、終わる。
    let config = Config::ime_socket();
    let keymap = config.keymap.clone();
    let fake = Fake::start("stall-sigterm", config);
    let kieli = fake.spawn_kieli(&[]);
    ready(&fake, &keymap);
    stall(&fake, &kieli);
    // SAFETY: 自分が起こした子のプロセスの pid へ、シグナルを送るだけ。
    assert_eq!(
        unsafe { libc::kill(kieli.pid() as libc::pid_t, libc::SIGTERM) },
        0
    );
    let (code, stderr) = wait_exit(kieli);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stderr.contains("stopped by SIGTERM"), "{stderr}");
}
