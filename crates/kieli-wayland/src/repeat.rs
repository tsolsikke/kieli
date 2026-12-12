//! IME が消費したキーの繰り返し(`docs/stage2-design.md` の 3.7、9 の決定 3・決定 9)。
//!
//! - 繰り返すのは、未確定文字が変わる操作(文字の入力と Backspace)だけ([`repeatable`]。前の判定)。
//! - 繰り返すたびに、物理のキーの番号から、今の XKB の状態で Event を作り直す(Shift を離せば、以後は小文字)。
//! - 締切は単調時計で決め、処理が遅れても、遅れた分をまとめて打たない(次の締切は、起きた時刻から決め直す)。
//! - 間隔には下限([`MIN_INTERVAL`])を付ける。rate がとても大きくても、期限 0 の poll を続けない。
//! - rate か delay が負の `repeat_info` は、壊れた値として扱い、繰り返さない。
//!
//! Wayland の型も時計の源も持たず、時刻は呼ぶ側が渡す(テストで差し替えるため)。

use std::time::{Duration, Instant};

use kieli_core::Event;

/// 前の判定:作り直した Event が、繰り返してよい操作か。第 2 段階では、文字の入力と Backspace だけ。
/// 切り替えのキー・Enter・Esc・未対応のキー(左右・Space・F7 など)・Kieli が使わないキーは偽。
pub fn repeatable(event: &Event) -> bool {
    match event {
        Event::Char(c) => !c.is_control(),
        Event::Backspace => true,
        _ => false,
    }
}

/// 繰り返しの間隔の下限。rate が 1,000 を越えても、これより短くしない。
pub const MIN_INTERVAL: Duration = Duration::from_millis(1);

/// grab の `repeat_info`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepeatInfo {
    /// 1 秒あたりの回数。0 なら繰り返さない。
    pub rate: i32,
    /// 押してから、繰り返しを始めるまで(ミリ秒)。
    pub delay: i32,
}

impl RepeatInfo {
    /// rate も delay も負でないか。負の値は、プロトコルの決まりに合わない、壊れた値。
    pub fn is_valid(&self) -> bool {
        self.rate >= 0 && self.delay >= 0
    }

    /// 繰り返しの間隔(rate が 0 より大きいときだけ使う)。下限は [`MIN_INTERVAL`]。
    fn interval(&self) -> Duration {
        Duration::from_micros(1_000_000 / self.rate.max(1) as u64).max(MIN_INTERVAL)
    }
}

/// 繰り返しているキーと、次の締切。
#[derive(Debug, Default)]
pub struct Repeater {
    info: Option<RepeatInfo>,
    /// 繰り返しているキー(evdev の番号)と、押したときの Event。
    key: Option<(u32, Event)>,
    next: Option<Instant>,
}

impl Repeater {
    /// `repeat_info` が届いた。rate が 0 なら、今の繰り返しを止める。変わったら、次の締切から従う。
    ///
    /// 壊れた値(rate か delay が負)なら、今の繰り返しを止め、以後も繰り返さず、偽を返す(ログは呼ぶ側が出す)。
    pub fn set_info(&mut self, info: RepeatInfo) -> bool {
        if !info.is_valid() {
            self.info = None;
            self.stop();
            return false;
        }
        self.info = Some(info);
        if info.rate == 0 {
            self.stop();
        }
        true
    }

    /// `key` の繰り返しを始める(`event` は押したときの Event)。`repeat_info` が無いか、rate が 0 なら始めない。
    /// 壊れた `repeat_info` を受けた後は、`repeat_info` が無いのと同じ。
    pub fn start(&mut self, key: u32, event: Event, now: Instant) {
        self.stop();
        let Some(info) = self.info.filter(|info| info.rate > 0) else {
            return;
        };
        self.key = Some((key, event));
        self.next = Some(now + Duration::from_millis(info.delay as u64));
    }

    /// 繰り返しを止める。
    pub fn stop(&mut self) {
        self.key = None;
        self.next = None;
    }

    /// 繰り返しているキー(evdev の番号)。
    pub fn key(&self) -> Option<u32> {
        self.key.map(|(key, _)| key)
    }

    /// 押したときの Event(繰り返すたびに作り直すので、繰り返しには使わない)。
    pub fn pressed_event(&self) -> Option<Event> {
        self.key.map(|(_, event)| event)
    }

    /// 次の締切。
    pub fn deadline(&self) -> Option<Instant> {
        self.next
    }

    /// `now` が締切を過ぎていれば、繰り返すキーを返し、次の締切を `now` から決め直す(遅れた分をまとめない)。
    pub fn due(&mut self, now: Instant) -> Option<u32> {
        let next = self.next?;
        if now < next {
            return None;
        }
        let info = self.info?;
        self.next = Some(now + info.interval());
        self.key()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kieli_core::InputMode;

    fn info(rate: i32, delay: i32) -> RepeatInfo {
        RepeatInfo { rate, delay }
    }

    #[test]
    fn only_text_changing_operations_repeat() {
        assert!(repeatable(&Event::Char('a')));
        assert!(repeatable(&Event::Char('A')));
        assert!(repeatable(&Event::Backspace));
        for event in [
            Event::Char('\t'),
            Event::Commit,
            Event::Cancel,
            Event::Space,
            Event::Left,
            Event::Right,
            Event::Delete,
            Event::Up,
            Event::Tab,
            Event::Function(7),
            Event::ToggleMode,
            Event::SetMode(InputMode::Hiragana),
            Event::Other,
        ] {
            assert!(!repeatable(&event), "{event:?}");
        }
    }

    #[test]
    fn the_first_repeat_comes_after_the_delay_then_at_the_rate() {
        let t0 = Instant::now();
        let mut repeater = Repeater::default();
        repeater.set_info(info(25, 600));
        repeater.start(30, Event::Char('a'), t0);
        assert_eq!(repeater.due(t0 + Duration::from_millis(599)), None);
        assert_eq!(repeater.due(t0 + Duration::from_millis(600)), Some(30));
        assert_eq!(repeater.deadline(), Some(t0 + Duration::from_millis(640)));
        assert_eq!(repeater.due(t0 + Duration::from_millis(639)), None);
        assert_eq!(repeater.due(t0 + Duration::from_millis(640)), Some(30));
    }

    #[test]
    fn a_late_wakeup_does_not_catch_up() {
        let t0 = Instant::now();
        let mut repeater = Repeater::default();
        repeater.set_info(info(25, 100));
        repeater.start(30, Event::Char('a'), t0);
        // 締切から 1 秒遅れて起きても、1 回だけ打ち、次の締切は起きた時刻から決める。
        let late = t0 + Duration::from_millis(1100);
        assert_eq!(repeater.due(late), Some(30));
        assert_eq!(repeater.due(late), None);
        assert_eq!(repeater.deadline(), Some(late + Duration::from_millis(40)));
    }

    #[test]
    fn rate_zero_does_not_repeat_and_stops_a_running_repeat() {
        let t0 = Instant::now();
        let mut repeater = Repeater::default();
        repeater.set_info(info(0, 100));
        repeater.start(30, Event::Char('a'), t0);
        assert_eq!(repeater.key(), None);
        repeater.set_info(info(25, 100));
        repeater.start(30, Event::Char('a'), t0);
        assert_eq!(repeater.key(), Some(30));
        repeater.set_info(info(0, 100));
        assert_eq!(repeater.key(), None);
        assert_eq!(repeater.due(t0 + Duration::from_secs(1)), None);
    }

    #[test]
    fn a_negative_repeat_info_is_broken_and_nothing_repeats() {
        let t0 = Instant::now();
        for broken in [
            info(-1, 100),
            info(25, -1),
            info(-25, -600),
            info(i32::MIN, 0),
        ] {
            let mut repeater = Repeater::default();
            repeater.set_info(info(25, 100));
            repeater.start(30, Event::Char('a'), t0);
            // 繰り返しの途中で壊れた値が届いたら止め、以後も始めない。
            assert!(!repeater.set_info(broken), "{broken:?}");
            assert_eq!(repeater.key(), None, "{broken:?}");
            assert_eq!(
                repeater.due(t0 + Duration::from_secs(1)),
                None,
                "{broken:?}"
            );
            repeater.start(30, Event::Char('a'), t0);
            assert_eq!(repeater.key(), None, "{broken:?}");
            assert_eq!(repeater.deadline(), None, "{broken:?}");
            // 正しい値が届けば、また繰り返す。
            assert!(repeater.set_info(info(25, 100)));
            repeater.start(30, Event::Char('a'), t0);
            assert_eq!(repeater.key(), Some(30), "{broken:?}");
        }
        // rate 0 は壊れた値ではない(繰り返さないという決まりの値)。
        assert!(Repeater::default().set_info(info(0, 0)));
    }

    #[test]
    fn a_huge_rate_is_limited_to_the_minimum_interval() {
        // 1,000,000 を越えると、割った間隔は 0 になる。1,000 を越えると、1 ms より短くなる。
        for rate in [i32::MAX, 2_000_000, 1_000_001, 5_000, 1_001] {
            let t0 = Instant::now();
            let mut repeater = Repeater::default();
            repeater.set_info(info(rate, 0));
            repeater.start(30, Event::Char('a'), t0);
            assert_eq!(repeater.due(t0), Some(30), "{rate}");
            // 同じ時刻で起き直しても打たず、締切は 1 ms 先(期限 0 の poll を続けない)。
            assert_eq!(repeater.due(t0), None, "{rate}");
            assert_eq!(repeater.deadline(), Some(t0 + MIN_INTERVAL), "{rate}");
            assert_eq!(
                repeater.due(t0 + Duration::from_micros(999)),
                None,
                "{rate}"
            );
            let t1 = t0 + MIN_INTERVAL;
            assert_eq!(repeater.due(t1), Some(30), "{rate}");
            // 1 秒遅れて起きても、1 回だけ打つ(遅れた分をまとめない)。
            let late = t1 + Duration::from_secs(1);
            assert_eq!(repeater.due(late), Some(30), "{rate}");
            assert_eq!(repeater.due(late), None, "{rate}");
            assert_eq!(repeater.deadline(), Some(late + MIN_INTERVAL), "{rate}");
        }
        // 1,000 までは、rate のとおりの間隔。
        let t0 = Instant::now();
        let mut repeater = Repeater::default();
        repeater.set_info(info(1_000, 0));
        repeater.start(30, Event::Char('a'), t0);
        assert_eq!(repeater.due(t0), Some(30));
        assert_eq!(repeater.deadline(), Some(t0 + Duration::from_millis(1)));
        repeater.set_info(info(500, 0));
        assert_eq!(repeater.due(t0 + Duration::from_millis(1)), Some(30));
        assert_eq!(repeater.deadline(), Some(t0 + Duration::from_millis(3)));
    }

    #[test]
    fn without_repeat_info_nothing_repeats() {
        let mut repeater = Repeater::default();
        repeater.start(30, Event::Char('a'), Instant::now());
        assert_eq!(repeater.key(), None);
    }

    #[test]
    fn a_new_repeat_info_applies_from_the_next_deadline() {
        let t0 = Instant::now();
        let mut repeater = Repeater::default();
        repeater.set_info(info(25, 100));
        repeater.start(30, Event::Char('a'), t0);
        repeater.set_info(info(10, 100));
        let t1 = t0 + Duration::from_millis(100);
        assert_eq!(repeater.due(t1), Some(30));
        assert_eq!(repeater.deadline(), Some(t1 + Duration::from_millis(100)));
    }
}
