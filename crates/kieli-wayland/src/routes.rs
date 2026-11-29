//! 押したキーの配り先の記録(`docs/stage2-design.md` の 2.2、7 の 2-3b)。
//!
//! grab で届いた押下ごとに、配り先(Kieli が消費したか、virtual-keyboard でアプリへ渡したか)を、evdev のキーの番号で
//! 覚える。離したことは、押したときと同じ先へ配る。消費した押下の「離した」は、アプリへ渡さない。
//! 押したことを覚えていないキーの「離した」は、どこへも配らない。
//!
//! 片付け方(2-3b で決めた形。2026-11-30):
//! - keymap が替わっても、記録は消さない(キーの番号は keymap に依らないので、離したことを同じ先へ配れる)。
//! - deactivate でも、記録は消さない。アプリへ渡した押下の「離した」は、そのまま virtual-keyboard で渡す
//!   (Seinas は、押したことを渡した先が今もフォーカスを持つときだけ、離したことを渡す。ADR 0004 の 1.9)。
//!   消費した押下の「離した」は、どこへも渡さない。
//! - 接続が切れたら、プロセスごと終わる。virtual-keyboard で押したままのキーは、Seinas が離す(ADR 0004 の 1.9)。

use std::collections::HashMap;

/// 押したキーの配り先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Kieli が消費した(アプリへ渡していない)。
    Consumed,
    /// virtual-keyboard でアプリへ渡した。
    Application,
}

/// 押したままのキーの、配り先の記録。
#[derive(Debug, Default, Clone)]
pub struct KeyRoutes {
    pressed: HashMap<u32, Route>,
}

impl KeyRoutes {
    /// 押したキーの配り先を覚える。
    pub fn press(&mut self, key: u32, route: Route) {
        self.pressed.insert(key, route);
    }

    /// 離したキーの配り先。押したことを覚えていなければ `None`(どこへも配らない)。
    pub fn release(&mut self, key: u32) -> Option<Route> {
        self.pressed.remove(&key)
    }

    /// 押したままのキーの数。
    pub fn len(&self) -> usize {
        self.pressed.len()
    }

    /// 押したままのキーが無いか。
    pub fn is_empty(&self) -> bool {
        self.pressed.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_goes_to_the_route_of_its_press() {
        let mut routes = KeyRoutes::default();
        routes.press(30, Route::Application);
        routes.press(41, Route::Consumed);
        assert_eq!(routes.release(41), Some(Route::Consumed));
        assert_eq!(routes.release(30), Some(Route::Application));
        assert!(routes.is_empty());
    }

    #[test]
    fn a_release_without_a_press_goes_nowhere() {
        let mut routes = KeyRoutes::default();
        assert_eq!(routes.release(30), None);
        routes.press(30, Route::Consumed);
        assert_eq!(routes.release(30), Some(Route::Consumed));
        // 2 度目の「離した」は、どこへも配らない(消費した押下の「離した」が、後からアプリへ漏れない)。
        assert_eq!(routes.release(30), None);
    }
}
