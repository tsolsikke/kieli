//! IME が消費したキーの繰り返し(`docs/stage2-design.md` の 3.7、9 の決定 3・決定 9)。
//!
//! - 繰り返すのは、未確定文字が変わる操作(文字の入力と Backspace)だけ([`repeatable`]。前の判定)。
//! - 繰り返すたびに、物理のキーの番号から、今の XKB の状態で Event を作り直す(Shift を離せば、以後は小文字)。
//! - 締切は単調時計で決め、処理が遅れても、遅れた分をまとめて打たない(次の締切は、起きた時刻から決め直す)。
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

/// grab の `repeat_info`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepeatInfo {
    /// 1 秒あたりの回数。0 なら繰り返さない。
    pub rate: i32,
    /// 押してから、繰り返しを始めるまで(ミリ秒)。
    pub delay: i32,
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
    pub fn set_info(&mut self, info: RepeatInfo) {
        self.info = Some(info);
        if info.rate <= 0 {
            self.stop();
        }
    }

    /// `key` の繰り返しを始める(`event` は押したときの Event)。`repeat_info` が無いか、rate が 0 なら始めない。
    pub fn start(&mut self, key: u32, event: Event, now: Instant) {
        self.stop();
        let Some(info) = self.info.filter(|info| info.rate > 0) else {
            return;
        };
        self.key = Some((key, event));
        self.next = Some(now + Duration::from_millis(info.delay.max(0) as u64));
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
        let interval = Duration::from_micros(1_000_000 / info.rate.max(1) as u64);
        self.next = Some(now + interval);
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
