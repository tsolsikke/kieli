//! イベントループの待ち方(`docs/stage2-design.md` の 2.5・8.3)。
//!
//! poll を [`Poller`] で差し替えられる形にし、EINTR と EINVAL の扱いを、偽の poll のユニットテストで確かめる。
//!
//! 期限は、締切の時刻で持つ。EINTR で poll をやり直すたびに、残りの時間を今の時刻から数え直す
//! (同じ残りの時間でやり直すと、シグナルが続く間、締切が来ない。`docs/stage2-design.md` の 4.4)。

use std::os::fd::BorrowedFd;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags};
use rustix::io::Errno;

use crate::log::{Message, log};
use crate::signals::StopSignal;

/// 送り残しがあるときの待ち方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendWait {
    /// ソケットの POLLOUT も待つ(Linux の既定)。
    PollOut,
    /// POLLOUT を使わず、期限つきの poll の後に flush を試し直す(ZeikOS では、ソケットの POLLOUT が EINVAL になる)。
    Retry(Duration),
}

/// POLLOUT を使わないときに、flush を試し直す間隔の既定値。ZeikOS の時計の分解能(10 ms)に合わせた。
pub const DEFAULT_RETRY_INTERVAL: Duration = Duration::from_millis(10);

/// poll を呼ぶもの。
pub trait Poller {
    /// `fd` を `flags` で待ち、起きた印を返す(期限が来たら空)。
    fn poll(
        &mut self,
        fd: BorrowedFd<'_>,
        flags: PollFlags,
        timeout: Option<Duration>,
    ) -> Result<PollFlags, Errno>;

    /// 今の時刻(テストで差し替える)。
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// 本物の poll。
pub struct SystemPoller;

impl Poller for SystemPoller {
    fn poll(
        &mut self,
        fd: BorrowedFd<'_>,
        flags: PollFlags,
        timeout: Option<Duration>,
    ) -> Result<PollFlags, Errno> {
        let timeout = timeout.map(|duration| rustix::event::Timespec {
            tv_sec: duration.as_secs() as _,
            tv_nsec: duration.subsec_nanos() as _,
        });
        let mut fds = [PollFd::new(&fd, flags)];
        rustix::event::poll(&mut fds, timeout.as_ref())?;
        Ok(fds[0].revents())
    }
}

/// 今の待ち方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waiting {
    /// 送り残しがあるときの待ち方。
    pub mode: SendWait,
    /// 起動の引数で明示したか。明示していなければ、POLLOUT の EINVAL で 1 度だけ retry へ切り替える。
    pub explicit: bool,
}

/// 待った結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waited {
    /// 起きた(期限が来たときは空の印)。
    Ready(PollFlags),
    /// 終わるように頼むシグナルが届いた。
    Stop(StopSignal),
    /// poll が、続けられない誤りを返した。
    Failed(Errno),
}

/// 締切までの残りの時間(過ぎていれば 0)。
fn remaining(deadline: Option<Instant>, now: Instant) -> Option<Duration> {
    deadline.map(|deadline| deadline.saturating_duration_since(now))
}

/// 1 回待つ。`sent` は、送り残しが無いか。`deadline` は、ほかに待つ締切(キーの繰り返しの次の締切の時刻)。
/// `stop` は、終わるように頼むシグナルが届いたかを返す。
///
/// - EINTR:シグナルが届いていれば [`Waited::Stop`]。届いていなければ、poll をやり直す。
/// - POLLOUT を付けた poll の EINVAL:待ち方を明示していなければ、行を 1 回出して retry へ切り替え、やり直す
///   (切り替えた後は POLLOUT を使わないので、戻らない)。明示していれば [`Waited::Failed`]。
pub fn wait(
    poller: &mut impl Poller,
    fd: BorrowedFd<'_>,
    sent: bool,
    waiting: &mut Waiting,
    deadline: Option<Instant>,
    stop: impl Fn() -> Option<StopSignal>,
) -> Waited {
    // retry の期限も、待ち始めた時刻から決めた締切にする(EINTR でやり直しても延びない)。
    let started = poller.now();
    loop {
        if let Some(signal) = stop() {
            return Waited::Stop(signal);
        }
        let (flags, retry) = match (sent, waiting.mode) {
            (true, _) => (PollFlags::IN, None),
            (false, SendWait::PollOut) => (PollFlags::IN | PollFlags::OUT, None),
            (false, SendWait::Retry(interval)) => (PollFlags::IN, Some(started + interval)),
        };
        let until = match (retry, deadline) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let timeout = remaining(until, poller.now());
        match poller.poll(fd, flags, timeout) {
            Ok(ready) => return Waited::Ready(ready),
            Err(Errno::INTR) => continue,
            Err(Errno::INVAL) if flags.contains(PollFlags::OUT) && !waiting.explicit => {
                log(Message::PollOutUnsupported);
                waiting.mode = SendWait::Retry(DEFAULT_RETRY_INTERVAL);
            }
            Err(error) => return Waited::Failed(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::fs::File;
    use std::os::fd::AsFd;

    /// 決めた順に結果を返す、偽の poll。呼ばれたときの印と期限を覚える。
    /// 時計は差し替えたもので、poll を 1 回呼ぶたびに `step` だけ進む(poll の中で時間が経った形)。
    struct FakePoller {
        results: Vec<Result<PollFlags, Errno>>,
        calls: Vec<(PollFlags, Option<Duration>)>,
        clock: Instant,
        step: Duration,
    }

    impl FakePoller {
        fn new(mut results: Vec<Result<PollFlags, Errno>>) -> Self {
            results.reverse();
            Self {
                results,
                calls: Vec::new(),
                clock: Instant::now(),
                step: Duration::ZERO,
            }
        }
    }

    impl Poller for FakePoller {
        fn poll(
            &mut self,
            _: BorrowedFd<'_>,
            flags: PollFlags,
            timeout: Option<Duration>,
        ) -> Result<PollFlags, Errno> {
            self.calls.push((flags, timeout));
            self.clock += self.step;
            self.results.pop().expect("決めたより多く呼ばれた")
        }

        fn now(&self) -> Instant {
            self.clock
        }
    }

    fn fd() -> File {
        File::open("/dev/null").unwrap()
    }

    fn implicit() -> Waiting {
        Waiting {
            mode: SendWait::PollOut,
            explicit: false,
        }
    }

    #[test]
    fn eintr_without_a_signal_polls_again() {
        let file = fd();
        let mut poller =
            FakePoller::new(vec![Err(Errno::INTR), Err(Errno::INTR), Ok(PollFlags::IN)]);
        let mut waiting = implicit();
        let waited = wait(&mut poller, file.as_fd(), true, &mut waiting, None, || None);
        assert_eq!(waited, Waited::Ready(PollFlags::IN));
        assert_eq!(poller.calls.len(), 3);
    }

    #[test]
    fn eintr_with_a_signal_stops() {
        let file = fd();
        let mut poller = FakePoller::new(vec![Err(Errno::INTR)]);
        let mut waiting = implicit();
        let received = Cell::new(None);
        let waited = wait(&mut poller, file.as_fd(), true, &mut waiting, None, || {
            // poll の途中でシグナルが届いた形:1 回目の poll の後から、印が立っている。
            let now = received.get();
            received.set(Some(StopSignal::Term));
            now
        });
        assert_eq!(waited, Waited::Stop(StopSignal::Term));
        assert_eq!(poller.calls.len(), 1);
    }

    #[test]
    fn a_signal_before_the_poll_stops_without_polling() {
        let file = fd();
        let mut poller = FakePoller::new(vec![]);
        let mut waiting = implicit();
        let waited = wait(&mut poller, file.as_fd(), true, &mut waiting, None, || {
            Some(StopSignal::Int)
        });
        assert_eq!(waited, Waited::Stop(StopSignal::Int));
        assert!(poller.calls.is_empty());
    }

    #[test]
    fn einval_with_pollout_switches_to_retries_once_when_not_explicit() {
        let file = fd();
        let mut poller = FakePoller::new(vec![Err(Errno::INVAL), Ok(PollFlags::empty())]);
        let mut waiting = implicit();
        let waited = wait(&mut poller, file.as_fd(), false, &mut waiting, None, || {
            None
        });
        assert_eq!(waited, Waited::Ready(PollFlags::empty()));
        assert_eq!(waiting.mode, SendWait::Retry(DEFAULT_RETRY_INTERVAL));
        assert_eq!(
            poller.calls,
            [
                (PollFlags::IN | PollFlags::OUT, None),
                (PollFlags::IN, Some(DEFAULT_RETRY_INTERVAL)),
            ]
        );
        // 切り替えた後は、POLLOUT を使わない(戻らない)。
        let mut poller = FakePoller::new(vec![Ok(PollFlags::empty())]);
        wait(&mut poller, file.as_fd(), false, &mut waiting, None, || {
            None
        });
        assert_eq!(
            poller.calls,
            [(PollFlags::IN, Some(DEFAULT_RETRY_INTERVAL))]
        );
    }

    #[test]
    fn the_earlier_of_the_retry_and_the_repeat_deadline_is_used() {
        let file = fd();
        let mut waiting = Waiting {
            mode: SendWait::Retry(DEFAULT_RETRY_INTERVAL),
            explicit: true,
        };
        let short = Duration::from_millis(3);
        let mut poller = FakePoller::new(vec![Ok(PollFlags::empty()), Ok(PollFlags::empty())]);
        let deadline = Some(poller.clock + short);
        wait(
            &mut poller,
            file.as_fd(),
            false,
            &mut waiting,
            deadline,
            || None,
        );
        wait(
            &mut poller,
            file.as_fd(),
            true,
            &mut waiting,
            deadline,
            || None,
        );
        assert_eq!(
            poller.calls,
            [(PollFlags::IN, Some(short)), (PollFlags::IN, Some(short))]
        );
    }

    #[test]
    fn eintr_counts_the_remaining_time_again_from_now() {
        // 締切は 10 ms 先。poll は、4 ms 経ったところで EINTR で戻る形を 2 回くり返す。
        let file = fd();
        let mut poller = FakePoller::new(vec![
            Err(Errno::INTR),
            Err(Errno::INTR),
            Err(Errno::INTR),
            Ok(PollFlags::empty()),
        ]);
        poller.step = Duration::from_millis(4);
        let deadline = Some(poller.clock + Duration::from_millis(10));
        let mut waiting = implicit();
        let waited = wait(
            &mut poller,
            file.as_fd(),
            true,
            &mut waiting,
            deadline,
            || None,
        );
        assert_eq!(waited, Waited::Ready(PollFlags::empty()));
        // 残りは 10・6・2 ms と減り、締切を過ぎた後は 0(すぐ戻る)。同じ 10 ms でやり直さない。
        let ms = Duration::from_millis;
        assert_eq!(
            poller.calls,
            [
                (PollFlags::IN, Some(ms(10))),
                (PollFlags::IN, Some(ms(6))),
                (PollFlags::IN, Some(ms(2))),
                (PollFlags::IN, Some(ms(0))),
            ]
        );
    }

    #[test]
    fn eintr_does_not_extend_the_retry_interval() {
        let file = fd();
        let mut poller = FakePoller::new(vec![
            Err(Errno::INTR),
            Err(Errno::INTR),
            Ok(PollFlags::empty()),
        ]);
        poller.step = Duration::from_millis(4);
        let mut waiting = Waiting {
            mode: SendWait::Retry(DEFAULT_RETRY_INTERVAL),
            explicit: true,
        };
        wait(&mut poller, file.as_fd(), false, &mut waiting, None, || {
            None
        });
        let ms = Duration::from_millis;
        assert_eq!(
            poller.calls,
            [
                (PollFlags::IN, Some(ms(10))),
                (PollFlags::IN, Some(ms(6))),
                (PollFlags::IN, Some(ms(2))),
            ]
        );
    }

    #[test]
    fn einval_with_explicit_pollout_fails() {
        let file = fd();
        let mut poller = FakePoller::new(vec![Err(Errno::INVAL)]);
        let mut waiting = Waiting {
            mode: SendWait::PollOut,
            explicit: true,
        };
        let waited = wait(&mut poller, file.as_fd(), false, &mut waiting, None, || {
            None
        });
        assert_eq!(waited, Waited::Failed(Errno::INVAL));
        assert_eq!(waiting.mode, SendWait::PollOut);
    }

    #[test]
    fn einval_without_pollout_fails() {
        // POLLOUT を付けていない poll の EINVAL は、切り替えの理由にならない。
        let file = fd();
        let mut poller = FakePoller::new(vec![Err(Errno::INVAL)]);
        let mut waiting = implicit();
        let waited = wait(&mut poller, file.as_fd(), true, &mut waiting, None, || None);
        assert_eq!(waited, Waited::Failed(Errno::INVAL));
        assert_eq!(waiting.mode, SendWait::PollOut);
    }
}
