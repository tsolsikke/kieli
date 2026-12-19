//! SIGTERM・SIGINT で、きれいに終わるためのシグナルの扱い(第 2 段階の 2-3b)。
//!
//! 処理の関数は、atomic な印を立てるだけにする(async-signal-safe)。SA_RESTART は付けないので、poll の途中で
//! シグナルが届くと、poll は EINTR で戻る。イベントループは、そのときと、回の初めに印を見て、立っていれば終わる。
//!
//! 限り:印を見てから poll に入るまでの短い間にシグナルが届くと、その poll は次に何か起きるまで戻らない
//! (ppoll を使えば無くせるが、ZeikOS には ppoll が無い)。

use std::io;
use std::sync::atomic::{AtomicI32, Ordering};

/// 終わるように頼むシグナル。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopSignal {
    /// SIGTERM。
    Term,
    /// SIGINT。
    Int,
}

/// 届いたシグナルの番号(届いていなければ 0)。
static RECEIVED: AtomicI32 = AtomicI32::new(0);

extern "C" fn on_signal(signal: libc::c_int) {
    RECEIVED.store(signal, Ordering::SeqCst);
}

/// SIGTERM と SIGINT に、処理の関数を入れる。
pub fn install() -> io::Result<()> {
    for signal in [libc::SIGTERM, libc::SIGINT] {
        // SAFETY: sigaction の構造体を 0 で始め、処理の関数と空の mask を入れて渡す。SA_RESTART は付けない。
        // 処理の関数は atomic な書き込みだけをする。
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
            action.sa_flags = 0;
            libc::sigemptyset(&mut action.sa_mask);
            if libc::sigaction(signal, &action, std::ptr::null_mut()) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }
    Ok(())
}

extern "C" fn ignore(_: libc::c_int) {}

/// テストのときだけ使う:SIGUSR1 に、何もしない処理の関数を入れる(SA_RESTART は付けない)。
///
/// 終わりにしないシグナルで poll が EINTR で戻っても、止まったり空回りしたりしないことを確かめるため
/// (`docs/stage2-design.md` の 4.4)。ふだんの起動では入れない(隠した起動の指定 `--test-noop-sigusr1` のときだけ)。
pub fn install_noop_sigusr1() -> io::Result<()> {
    // SAFETY: install と同じ。処理の関数は何もしない。
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = ignore as extern "C" fn(libc::c_int) as libc::sighandler_t;
        action.sa_flags = 0;
        libc::sigemptyset(&mut action.sa_mask);
        if libc::sigaction(libc::SIGUSR1, &action, std::ptr::null_mut()) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// 終わるように頼むシグナルが届いたか。
pub fn received() -> Option<StopSignal> {
    match RECEIVED.load(Ordering::SeqCst) {
        libc::SIGTERM => Some(StopSignal::Term),
        libc::SIGINT => Some(StopSignal::Int),
        _ => None,
    }
}
