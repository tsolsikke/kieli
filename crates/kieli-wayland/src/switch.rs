//! 入力モードの切り替えのキーの割り当て(`docs/stage2-design.md` の 9 の決定 4・7)。
//!
//! 割り当ては keysym で決める。既定は、受け取った keymap の最初の layout が日本語のときだけ jp106 向けの割り当てで、
//! ほかの layout(us など)では割り当てが無い。us 配列向けには、設定の例(`examples/kieli-wayland/switch-keys-us.conf`)を
//! 同梱する。

use kieli_core::{Event, InputMode};
use xkbcommon::xkb::{self, Keysym, keysyms};

use crate::keymap::Keyboard;

/// 割り当ての読み違い。行の番号だけを持つ(読んだ文字は持たない)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseError {
    /// 1 から数えた行の番号。
    pub line: usize,
}

/// 切り替えのキーの割り当て。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchKeys {
    keys: Vec<(Keysym, Event)>,
}

impl SwitchKeys {
    /// 割り当てが無い。
    pub fn none() -> Self {
        Self { keys: Vec::new() }
    }

    /// 既定(jp106 向け):半角/全角で切り替え、カタカナ/ひらがなでひらがな、英数・無変換で直接入力。
    pub fn jp_default() -> Self {
        let hiragana = Event::SetMode(InputMode::Hiragana);
        let direct = Event::SetMode(InputMode::Direct);
        Self {
            keys: vec![
                (Keysym::new(keysyms::KEY_Zenkaku_Hankaku), Event::ToggleMode),
                (Keysym::new(keysyms::KEY_Hiragana_Katakana), hiragana),
                (Keysym::new(keysyms::KEY_Eisu_toggle), direct),
                (Keysym::new(keysyms::KEY_Muhenkan), direct),
            ],
        }
    }

    /// 受け取った keymap に合わせた既定:最初の layout が日本語(`Japanese`)なら [`SwitchKeys::jp_default`]、
    /// ほかは割り当てが無い。
    pub fn default_for(keyboard: &Keyboard) -> Self {
        if keyboard.layout_name() == "Japanese" {
            Self::jp_default()
        } else {
            Self::none()
        }
    }

    /// 設定の文字列から読む。
    ///
    /// 1 行に `toggle = KEYSYM`・`hiragana = KEYSYM`・`direct = KEYSYM` のどれか(KEYSYM は XKB の keysym の名前)。
    /// `#` で始まる行と空の行は読み飛ばす。どの行も無ければ、割り当てが無い。
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let mut keys = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let error = ParseError { line: index + 1 };
            let (action, name) = line.split_once('=').ok_or(error)?;
            let event = match action.trim() {
                "toggle" => Event::ToggleMode,
                "hiragana" => Event::SetMode(InputMode::Hiragana),
                "direct" => Event::SetMode(InputMode::Direct),
                _ => return Err(error),
            };
            let sym = xkb::keysym_from_name(name.trim(), xkb::KEYSYM_NO_FLAGS);
            if sym.raw() == keysyms::KEY_NoSymbol {
                return Err(error);
            }
            keys.push((sym, event));
        }
        Ok(Self { keys })
    }

    /// keysym に割り当てた Event。
    pub fn event_for(&self, sym: Keysym) -> Option<Event> {
        self.keys
            .iter()
            .find(|(key, _)| *key == sym)
            .map(|(_, event)| *event)
    }

    /// keymap の中に、割り当てたキーが 1 つでもあるか。
    pub fn any_in(&self, keyboard: &Keyboard) -> bool {
        self.keys
            .iter()
            .any(|(sym, _)| keyboard.contains_keysym(*sym))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_reads_the_three_actions() {
        let keys = SwitchKeys::parse(
            "# 注釈\n\ntoggle = Menu\nhiragana=Henkan_Mode\n direct = Muhenkan \n",
        )
        .unwrap();
        assert_eq!(
            keys.event_for(Keysym::new(keysyms::KEY_Menu)),
            Some(Event::ToggleMode)
        );
        assert_eq!(
            keys.event_for(Keysym::new(keysyms::KEY_Henkan_Mode)),
            Some(Event::SetMode(InputMode::Hiragana))
        );
        assert_eq!(
            keys.event_for(Keysym::new(keysyms::KEY_Muhenkan)),
            Some(Event::SetMode(InputMode::Direct))
        );
    }

    #[test]
    fn an_empty_file_has_no_switch_key() {
        assert_eq!(
            SwitchKeys::parse("# 割り当てない\n").unwrap(),
            SwitchKeys::none()
        );
    }

    #[test]
    fn errors_have_the_line_number() {
        assert_eq!(
            SwitchKeys::parse("toggle Menu"),
            Err(ParseError { line: 1 })
        );
        assert_eq!(
            SwitchKeys::parse("\nswap = Menu"),
            Err(ParseError { line: 2 })
        );
        assert_eq!(
            SwitchKeys::parse("toggle = NoSuchKey"),
            Err(ParseError { line: 1 })
        );
    }
}
