//! 受け取った keymap の解釈と、キーから kieli-core の [`Event`] への対応(`docs/stage2-design.md` の 2.3)。
//!
//! keymap は自分で作らず、grab で届いたものを xkbcommon で解釈する。virtual-keyboard へは、届いたバイト列を
//! そのまま渡す(大きさと終わりの NUL も届いたものに合わせる)。

use kieli_core::Event;
use xkbcommon::xkb::{self, Keycode, Keysym, keysyms};

use crate::switch::SwitchKeys;

/// grab の `key` のキーの番号(evdev の番号)と、XKB のキーコードの差。
const EVDEV_OFFSET: u32 = 8;

/// keymap を扱えない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeymapError {
    /// UTF-8 でない。
    NotUtf8,
    /// xkbcommon が解釈できない。
    Rejected,
}

/// 受け取った keymap と、その XKB の状態。
pub struct Keyboard {
    bytes: Vec<u8>,
    keymap: xkb::Keymap,
    state: xkb::State,
}

impl Keyboard {
    /// grab で届いた keymap のバイト列(届いた大きさのまま)から作る。
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, KeymapError> {
        let text_len = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        let text = std::str::from_utf8(&bytes[..text_len]).map_err(|_| KeymapError::NotUtf8)?;
        let mut context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        // libxkbcommon のログ(標準エラー)は出さない。解釈できなければ、呼ぶ側が決まった文をログに出す。
        context.set_log_level(xkb::LogLevel::Critical);
        let keymap = xkb::Keymap::new_from_string(
            &context,
            String::from(text),
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .ok_or(KeymapError::Rejected)?;
        let state = xkb::State::new(&keymap);
        Ok(Self {
            bytes,
            keymap,
            state,
        })
    }

    /// 最初の layout の名前(jp なら `Japanese`、us なら `English (US)`)。
    pub fn layout_name(&self) -> &str {
        self.keymap.layout_get_name(0)
    }

    /// 届いたままのバイト列(virtual-keyboard へ渡すもの)。
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// grab の `modifiers` を XKB の状態に入れる。
    pub fn update_modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        self.state
            .update_mask(depressed, latched, locked, 0, 0, group);
    }

    /// evdev の番号のキーの、今の状態での keysym。
    pub fn keysym(&self, evdev: u32) -> Keysym {
        self.state.key_get_one_sym(keycode(evdev))
    }

    /// evdev の番号のキーが、XKB で繰り返せるキーか。
    pub fn repeats(&self, evdev: u32) -> bool {
        self.keymap.key_repeats(keycode(evdev))
    }

    /// 押したキーを、kieli-core の [`Event`] にする。修飾キーだけのときは `None`(kieli-core へ渡さない)。
    ///
    /// 切り替えのキーの判定は、keysym で行う(`docs/stage2-design.md` の 9 の決定 7)。
    pub fn translate(&self, evdev: u32, switch_keys: &SwitchKeys) -> Option<Event> {
        let sym = self.keysym(evdev);
        if let Some(event) = switch_keys.event_for(sym) {
            return Some(event);
        }
        if sym.is_modifier_key() || sym.raw() == keysyms::KEY_NoSymbol {
            return None;
        }
        if self.has_command_modifier() {
            return Some(Event::Other);
        }
        if let Some(event) = special_key(sym) {
            return Some(event);
        }
        let text = self.state.key_get_utf8(keycode(evdev));
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if !c.is_control() => Some(Event::Char(c)),
            _ => Some(Event::Other),
        }
    }

    /// keymap の中に、`sym` を出すキー(どの layout・level でも)があるか。
    pub fn contains_keysym(&self, sym: Keysym) -> bool {
        let min = self.keymap.min_keycode().raw();
        let max = self.keymap.max_keycode().raw();
        (min..=max).any(|raw| {
            let key = Keycode::new(raw);
            (0..self.keymap.num_layouts_for_key(key)).any(|layout| {
                (0..self.keymap.num_levels_for_key(key, layout)).any(|level| {
                    self.keymap
                        .key_get_syms_by_level(key, layout, level)
                        .contains(&sym)
                })
            })
        })
    }

    /// Ctrl・Alt・Super のどれかが効いているか。
    fn has_command_modifier(&self) -> bool {
        [xkb::MOD_NAME_CTRL, xkb::MOD_NAME_ALT, xkb::MOD_NAME_LOGO]
            .iter()
            .any(|name| {
                self.state
                    .mod_name_is_active(name, xkb::STATE_MODS_EFFECTIVE)
            })
    }
}

fn keycode(evdev: u32) -> Keycode {
    Keycode::new(evdev + EVDEV_OFFSET)
}

/// 文字でないキーの対応。
fn special_key(sym: Keysym) -> Option<Event> {
    let event = match sym.raw() {
        keysyms::KEY_BackSpace => Event::Backspace,
        keysyms::KEY_Return | keysyms::KEY_KP_Enter => Event::Commit,
        keysyms::KEY_Escape => Event::Cancel,
        keysyms::KEY_space | keysyms::KEY_KP_Space => Event::Space,
        keysyms::KEY_Left => Event::Left,
        keysyms::KEY_Right => Event::Right,
        keysyms::KEY_Home => Event::Home,
        keysyms::KEY_End => Event::End,
        keysyms::KEY_Delete => Event::Delete,
        keysyms::KEY_Up => Event::Up,
        keysyms::KEY_Down => Event::Down,
        keysyms::KEY_Tab | keysyms::KEY_ISO_Left_Tab => Event::Tab,
        keysyms::KEY_Prior => Event::PageUp,
        keysyms::KEY_Next => Event::PageDown,
        raw @ keysyms::KEY_F1..=keysyms::KEY_F24 => {
            Event::Function((raw - keysyms::KEY_F1 + 1) as u8)
        }
        _ => return None,
    };
    Some(event)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kieli_core::InputMode;

    // evdev のキーの番号(linux/input-event-codes.h)。
    const KEY_ESC: u32 = 1;
    const KEY_BACKSPACE: u32 = 14;
    const KEY_TAB: u32 = 15;
    const KEY_LEFTBRACE: u32 = 26;
    const KEY_ENTER: u32 = 28;
    const KEY_A: u32 = 30;
    const KEY_GRAVE: u32 = 41;
    const KEY_LEFTSHIFT: u32 = 42;
    const KEY_SPACE: u32 = 57;
    const KEY_F1: u32 = 59;
    const KEY_F7: u32 = 65;
    const KEY_KATAKANAHIRAGANA: u32 = 93;
    const KEY_MUHENKAN: u32 = 94;
    const KEY_LEFT: u32 = 105;
    const KEY_PAGEUP: u32 = 104;
    const KEY_DELETE: u32 = 111;

    // jp106 と us の modifiers の mask(xkbcommon の既定の並び:Shift が 1、Control が 4)。
    const SHIFT: u32 = 1;
    const CONTROL: u32 = 4;

    /// Seinas と同じように、xkb の名前から keymap を作り、文字列にしたもの(終わりの NUL を付ける)。
    fn keymap_bytes(model: &str, layout: &str) -> Vec<u8> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            "evdev",
            model,
            layout,
            "",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("xkb のファイル(/usr/share/X11/xkb)が要る");
        let mut bytes = keymap
            .get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
            .into_bytes();
        bytes.push(0);
        bytes
    }

    fn jp106() -> Keyboard {
        Keyboard::from_bytes(keymap_bytes("jp106", "jp")).unwrap()
    }

    fn us() -> Keyboard {
        Keyboard::from_bytes(keymap_bytes("pc105", "us")).unwrap()
    }

    #[test]
    fn the_bytes_are_kept_as_received() {
        let bytes = keymap_bytes("jp106", "jp");
        let keyboard = Keyboard::from_bytes(bytes.clone()).unwrap();
        assert_eq!(keyboard.bytes(), &bytes[..]);
        assert_eq!(keyboard.bytes().last(), Some(&0));
    }

    #[test]
    fn a_keymap_without_the_trailing_nul_is_accepted() {
        let mut bytes = keymap_bytes("pc105", "us");
        bytes.pop();
        assert!(Keyboard::from_bytes(bytes).is_ok());
    }

    #[test]
    fn a_broken_keymap_is_rejected() {
        assert_eq!(
            Keyboard::from_bytes(b"xkb_keymap {\0".to_vec()).err(),
            Some(KeymapError::Rejected)
        );
        assert_eq!(
            Keyboard::from_bytes(vec![0xff, 0xfe, 0]).err(),
            Some(KeymapError::NotUtf8)
        );
    }

    #[test]
    fn letters_follow_the_keymap_and_the_shift_state() {
        let none = SwitchKeys::none();
        let mut keyboard = jp106();
        assert_eq!(keyboard.translate(KEY_A, &none), Some(Event::Char('a')));
        keyboard.update_modifiers(SHIFT, 0, 0, 0);
        assert_eq!(keyboard.translate(KEY_A, &none), Some(Event::Char('A')));
        keyboard.update_modifiers(0, 0, 0, 0);
        assert_eq!(keyboard.translate(KEY_A, &none), Some(Event::Char('a')));
    }

    #[test]
    fn the_same_key_gives_the_letter_of_each_layout() {
        // evdev の 26 は、jp106 では「@」、us では「[」(物理のキーの位置でなく、keymap の文字で決める)。
        let none = SwitchKeys::none();
        assert_eq!(
            jp106().translate(KEY_LEFTBRACE, &none),
            Some(Event::Char('@'))
        );
        assert_eq!(us().translate(KEY_LEFTBRACE, &none), Some(Event::Char('[')));
    }

    #[test]
    fn special_keys_become_their_events() {
        let none = SwitchKeys::none();
        for keyboard in [jp106(), us()] {
            for (key, event) in [
                (KEY_BACKSPACE, Event::Backspace),
                (KEY_ENTER, Event::Commit),
                (KEY_ESC, Event::Cancel),
                (KEY_SPACE, Event::Space),
                (KEY_LEFT, Event::Left),
                (KEY_DELETE, Event::Delete),
                (KEY_TAB, Event::Tab),
                (KEY_PAGEUP, Event::PageUp),
                (KEY_F1, Event::Function(1)),
                (KEY_F7, Event::Function(7)),
            ] {
                assert_eq!(keyboard.translate(key, &none), Some(event), "{key}");
            }
        }
    }

    #[test]
    fn shift_tab_is_tab() {
        let mut keyboard = us();
        keyboard.update_modifiers(SHIFT, 0, 0, 0);
        assert_eq!(
            keyboard.translate(KEY_TAB, &SwitchKeys::none()),
            Some(Event::Tab)
        );
    }

    #[test]
    fn a_key_with_ctrl_is_an_unused_key() {
        let none = SwitchKeys::none();
        let mut keyboard = jp106();
        keyboard.update_modifiers(CONTROL, 0, 0, 0);
        assert_eq!(keyboard.translate(KEY_A, &none), Some(Event::Other));
        // Ctrl+Left も、Kieli が使わないキー(確定してから渡す。9 の決定 8 の確かめに使う)。
        assert_eq!(keyboard.translate(KEY_LEFT, &none), Some(Event::Other));
    }

    #[test]
    fn a_modifier_key_alone_is_not_given_to_the_core() {
        assert_eq!(jp106().translate(KEY_LEFTSHIFT, &SwitchKeys::none()), None);
    }

    #[test]
    fn the_default_switch_keys_on_jp106() {
        // 決定 7:jp106 では、半角/全角で切り替え、カタカナ/ひらがなでひらがな、無変換で直接入力。
        let keys = SwitchKeys::jp_default();
        let keyboard = jp106();
        assert_eq!(
            keyboard.translate(KEY_GRAVE, &keys),
            Some(Event::ToggleMode)
        );
        assert_eq!(
            keyboard.translate(KEY_KATAKANAHIRAGANA, &keys),
            Some(Event::SetMode(InputMode::Hiragana))
        );
        assert_eq!(
            keyboard.translate(KEY_MUHENKAN, &keys),
            Some(Event::SetMode(InputMode::Direct))
        );
        assert!(keys.any_in(&keyboard));
    }

    #[test]
    fn us_has_no_switch_key_by_default() {
        // 決定 7:us には既定の割り当てを置かない。
        // us(pc105)の keymap にも、evdev の 93・94 に Hiragana_Katakana・Muhenkan があるが、us の
        // キーボードには無いキーなので、keysym の有り無しではなく、layout で既定を決める。
        let keyboard = us();
        let keys = SwitchKeys::default_for(&keyboard);
        assert_eq!(keys, SwitchKeys::none());
        assert_eq!(keyboard.translate(KEY_GRAVE, &keys), Some(Event::Char('`')));
        assert_eq!(keyboard.translate(KEY_MUHENKAN, &keys), Some(Event::Other));
        assert!(!keys.any_in(&keyboard));
    }

    #[test]
    fn jp106_gets_the_default_switch_keys() {
        let keyboard = jp106();
        assert_eq!(keyboard.layout_name(), "Japanese");
        assert_eq!(SwitchKeys::default_for(&keyboard), SwitchKeys::jp_default());
    }

    #[test]
    fn the_us_example_assigns_a_switch_key() {
        let text = include_str!("../../../examples/kieli-wayland/switch-keys-us.conf");
        let keys = SwitchKeys::parse(text).unwrap();
        let keyboard = us();
        assert!(keys.any_in(&keyboard));
        // 例の割り当て(Menu キー。evdev の 127)で切り替わる。
        assert_eq!(keyboard.translate(127, &keys), Some(Event::ToggleMode));
    }

    #[test]
    fn a_new_keymap_replaces_the_old_one() {
        // 実行中に keymap が替わったら、新しい keymap で読む(C11 の XKB の部分)。
        let none = SwitchKeys::none();
        let mut keyboard = jp106();
        assert_eq!(
            keyboard.translate(KEY_LEFTBRACE, &none),
            Some(Event::Char('@'))
        );
        keyboard = Keyboard::from_bytes(keymap_bytes("pc105", "us")).unwrap();
        assert_eq!(
            keyboard.translate(KEY_LEFTBRACE, &none),
            Some(Event::Char('['))
        );
    }

    #[test]
    fn letter_keys_repeat_and_modifiers_do_not() {
        let keyboard = jp106();
        assert!(keyboard.repeats(KEY_A));
        assert!(!keyboard.repeats(KEY_LEFTSHIFT));
    }
}
