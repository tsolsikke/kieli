//! input-method-v2 の入力文脈と kieli-core をつなぐ(`docs/stage2-design.md` の 3)。
//!
//! Wayland の型を持たず、届いたもの(activate・deactivate・content_type・done・キー)から、送る要求([`Request`])と、
//! 押したキーの配り先([`Route`])を決める。送るのは app の役目。
//!
//! - 入力モードは seat ごとに 1 つで、ここが持つ。入力文脈がアクティブになるたびに、新しい [`Session`] に渡す。
//! - activate・deactivate・content_type は、done で効かせる。deactivate の後の done では、セッションを取り消して
//!   捨て、何も送らない。
//! - 入力文脈がアクティブでないときは変換せず、切り替えのキーだけを消費して、入力モードを変える(決定 4)。

use kieli_core::{Config, Event, InputMode, Outcome, OutcomeKind, Session};

use crate::routes::Route;

/// text-input-v3 の content_hint の `hidden_text`。
const HINT_HIDDEN_TEXT: u32 = 0x40;
/// text-input-v3 の content_hint の `sensitive_data`。
const HINT_SENSITIVE_DATA: u32 = 0x80;
/// text-input-v3 の content_purpose の `password`。
const PURPOSE_PASSWORD: u32 = 8;
/// text-input-v3 の content_purpose の `pin`。
const PURPOSE_PIN: u32 = 9;

/// コンポジタへ送る要求。並んだ順に送る。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// input-method の `commit_string`。
    CommitString(String),
    /// input-method の `set_preedit_string`(カーソルは終わり)。
    SetPreedit(String),
    /// input-method の `commit`(serial は受けた done の数)。
    Commit(u32),
    /// 押したキーを、virtual-keyboard でアプリへ渡す。
    ForwardKey,
}

/// 入力文脈と、seat の入力モード。
#[derive(Debug)]
pub struct Ime {
    mode: InputMode,
    session: Option<Session>,
    /// done で効かせる activate(true)・deactivate(false)。
    pending_activation: Option<bool>,
    /// done で効かせる content_type(hint、purpose)。
    pending_content: Option<(u32, u32)>,
    /// 受けた done の数。
    done_count: u32,
    /// 最後の [`Ime::key_press`] で、kieli-core が返した結果の種類(入力欄の外なら `None`)。
    last_kind: Option<OutcomeKind>,
}

impl Default for Ime {
    fn default() -> Self {
        Self::new()
    }
}

impl Ime {
    /// 起動したとき(入力モードは直接入力。`docs/design.md` の 2.3)。
    pub fn new() -> Self {
        Self {
            mode: Config::default().mode,
            session: None,
            pending_activation: None,
            pending_content: None,
            done_count: 0,
            last_kind: None,
        }
    }

    /// seat の入力モード。
    pub fn mode(&self) -> InputMode {
        self.mode
    }

    /// 入力文脈がアクティブか。
    pub fn is_active(&self) -> bool {
        self.session.is_some()
    }

    /// 最後の [`Ime::key_press`] で、kieli-core が返した結果の種類(入力欄の外のキーなら `None`)。
    /// キーの繰り返しの「後の判定」に使う(`docs/stage2-design.md` の 3.7)。
    pub fn last_kind(&self) -> Option<OutcomeKind> {
        self.last_kind
    }

    /// 受けた done の数。
    pub fn done_count(&self) -> u32 {
        self.done_count
    }

    /// 今の未確定文字(アクティブでなければ空)。
    pub fn preedit(&self) -> &str {
        self.session
            .as_ref()
            .map(|session| session.preedit().text())
            .unwrap_or("")
    }

    /// activate が届いた(done で効く)。
    pub fn activate(&mut self) {
        self.pending_activation = Some(true);
        // activate は、それまでの content_type などをリセットする(input-method-unstable-v2.xml 81〜84 行)。
        self.pending_content = None;
    }

    /// deactivate が届いた(done で効く)。
    pub fn deactivate(&mut self) {
        self.pending_activation = Some(false);
    }

    /// content_type が届いた(done で効く)。
    pub fn content_type(&mut self, hint: u32, purpose: u32) {
        self.pending_content = Some((hint, purpose));
    }

    /// done が届いた。たまった状態を効かせ、送る要求を返す。
    pub fn done(&mut self) -> Vec<Request> {
        self.done_count = self.done_count.wrapping_add(1);
        let mut requests = Vec::new();
        match self.pending_activation.take() {
            Some(true) => {
                if let Some(old) = &mut self.session {
                    // deactivate を挟まない activate でも、前の入力文脈の未確定文字は持ち越さない。
                    old.cancel();
                }
                self.session = Some(Session::new(Config {
                    mode: self.mode,
                    ..Config::default()
                }));
                let (hint, purpose) = self.pending_content.take().unwrap_or((0, 0));
                self.apply_content(hint, purpose, &mut requests);
            }
            Some(false) => {
                // 入力先を失ったら取り消し、何も送らない(`docs/design.md` の 3。アプリは text-input の leave で消す)。
                if let Some(mut session) = self.session.take() {
                    session.cancel();
                }
                self.pending_content = None;
            }
            None => {
                if let Some((hint, purpose)) = self.pending_content.take() {
                    self.apply_content(hint, purpose, &mut requests);
                }
            }
        }
        requests
    }

    /// 欄の種類を効かせる(`docs/design.md` の 6)。直接入力の欄に移るときに未確定文字があれば、捨てたことを送る。
    fn apply_content(&mut self, hint: u32, purpose: u32, requests: &mut Vec<Request>) {
        let Some(session) = &mut self.session else {
            return;
        };
        let password = purpose == PURPOSE_PASSWORD || purpose == PURPOSE_PIN;
        let direct = password || hint & HINT_HIDDEN_TEXT != 0;
        let sensitive = password || hint & HINT_SENSITIVE_DATA != 0;
        let had_preedit = session.is_composing();
        session.set_direct_field(direct);
        session.set_sensitive(sensitive);
        if had_preedit && !session.is_composing() {
            requests.push(Request::SetPreedit(String::new()));
            requests.push(Request::Commit(self.done_count));
        }
    }

    /// 押したキーを扱い、配り先と送る要求を返す。`event` が `None` なのは、修飾キーだけのとき。
    pub fn key_press(&mut self, event: Option<Event>) -> (Route, Vec<Request>) {
        self.last_kind = None;
        let Some(event) = event else {
            return (Route::Application, vec![Request::ForwardKey]);
        };
        let Some(session) = &mut self.session else {
            // 入力欄の外:切り替えのキーだけを消費して、入力モードを変える(決定 4)。
            return match event {
                Event::ToggleMode => {
                    self.mode = self.mode.toggled();
                    (Route::Consumed, Vec::new())
                }
                Event::SetMode(mode) => {
                    self.mode = mode;
                    (Route::Consumed, Vec::new())
                }
                _ => (Route::Application, vec![Request::ForwardKey]),
            };
        };
        let outcome = session.handle(event);
        self.mode = session.mode();
        self.last_kind = Some(outcome.kind);
        let requests = requests_for(&outcome, self.done_count);
        let route = if outcome.consumed {
            Route::Consumed
        } else {
            Route::Application
        };
        (route, requests)
    }
}

/// 結果から、送る要求を決める(`docs/stage2-design.md` の 3.5 の表)。
fn requests_for(outcome: &Outcome, serial: u32) -> Vec<Request> {
    let mut requests = Vec::new();
    let text_changed = match outcome.kind {
        OutcomeKind::Updated | OutcomeKind::Canceled => true,
        OutcomeKind::Committed => true,
        OutcomeKind::ModeChanged => !outcome.commit.is_empty(),
        OutcomeKind::Passed
        | OutcomeKind::Ignored
        | OutcomeKind::Unsupported(_)
        | OutcomeKind::OverLimit => false,
    };
    if text_changed {
        if !outcome.commit.is_empty() {
            requests.push(Request::CommitString(outcome.commit.clone()));
        }
        requests.push(Request::SetPreedit(outcome.preedit.clone()));
        requests.push(Request::Commit(serial));
    }
    if !outcome.consumed {
        // 確定してから渡す形(決定 8):commit_string → commit → virtual-keyboard の key の順。
        requests.push(Request::ForwardKey);
    }
    requests
}

#[cfg(test)]
mod tests {
    use super::*;

    fn active() -> Ime {
        let mut ime = Ime::new();
        ime.activate();
        assert!(ime.done().is_empty());
        ime
    }

    fn hiragana() -> Ime {
        let mut ime = active();
        assert_eq!(
            ime.key_press(Some(Event::ToggleMode)),
            (Route::Consumed, vec![])
        );
        ime
    }

    fn preedit(text: &str, serial: u32) -> Vec<Request> {
        vec![
            Request::SetPreedit(String::from(text)),
            Request::Commit(serial),
        ]
    }

    #[test]
    fn typing_updates_the_preedit_and_enter_commits() {
        let mut ime = hiragana();
        assert_eq!(
            ime.key_press(Some(Event::Char('k'))),
            (Route::Consumed, preedit("ｋ", 1))
        );
        assert_eq!(
            ime.key_press(Some(Event::Char('a'))),
            (Route::Consumed, preedit("か", 1))
        );
        assert_eq!(
            ime.key_press(Some(Event::Commit)),
            (
                Route::Consumed,
                vec![
                    Request::CommitString(String::from("か")),
                    Request::SetPreedit(String::new()),
                    Request::Commit(1),
                ]
            )
        );
    }

    #[test]
    fn keys_without_text_changes_send_nothing() {
        let mut ime = hiragana();
        ime.key_press(Some(Event::Char('a')));
        for event in [
            Event::Space,
            Event::Function(7),
            Event::Left,
            Event::SetMode(InputMode::Hiragana),
        ] {
            let (route, requests) = ime.key_press(Some(event));
            assert_eq!(route, Route::Consumed, "{event:?}");
            assert!(requests.is_empty(), "{event:?}");
        }
        assert_eq!(ime.preedit(), "あ");
    }

    #[test]
    fn an_unused_key_commits_first_then_goes_to_the_application() {
        let mut ime = hiragana();
        ime.key_press(Some(Event::Char('a')));
        assert_eq!(
            ime.key_press(Some(Event::Other)),
            (
                Route::Application,
                vec![
                    Request::CommitString(String::from("あ")),
                    Request::SetPreedit(String::new()),
                    Request::Commit(1),
                    Request::ForwardKey,
                ]
            )
        );
    }

    #[test]
    fn deactivate_cancels_and_sends_nothing_and_the_mode_is_kept() {
        let mut ime = hiragana();
        ime.key_press(Some(Event::Char('a')));
        ime.deactivate();
        assert!(ime.done().is_empty());
        assert!(!ime.is_active());
        ime.activate();
        assert!(ime.done().is_empty());
        assert_eq!(ime.preedit(), "");
        assert_eq!(ime.mode(), InputMode::Hiragana);
        // serial は、受けた done の数。
        assert_eq!(
            ime.key_press(Some(Event::Char('i'))),
            (Route::Consumed, preedit("い", 3))
        );
    }

    #[test]
    fn outside_a_field_only_the_switch_keys_are_consumed() {
        let mut ime = Ime::new();
        assert_eq!(
            ime.key_press(Some(Event::Char('a'))),
            (Route::Application, vec![Request::ForwardKey])
        );
        assert_eq!(
            ime.key_press(Some(Event::ToggleMode)),
            (Route::Consumed, vec![])
        );
        assert_eq!(ime.mode(), InputMode::Hiragana);
        assert_eq!(
            ime.key_press(Some(Event::Char('a'))),
            (Route::Application, vec![Request::ForwardKey])
        );
        assert_eq!(
            ime.key_press(Some(Event::SetMode(InputMode::Direct))),
            (Route::Consumed, vec![])
        );
        assert_eq!(ime.mode(), InputMode::Direct);
        assert_eq!(
            ime.key_press(None),
            (Route::Application, vec![Request::ForwardKey])
        );
    }

    #[test]
    fn a_password_field_is_direct_and_the_mode_comes_back() {
        let mut ime = hiragana();
        ime.deactivate();
        ime.done();
        ime.activate();
        ime.content_type(0, PURPOSE_PASSWORD);
        assert!(ime.done().is_empty());
        assert_eq!(
            ime.key_press(Some(Event::Char('a'))),
            (Route::Application, vec![Request::ForwardKey])
        );
        ime.content_type(0, 0);
        assert!(ime.done().is_empty());
        assert_eq!(
            ime.key_press(Some(Event::Char('a'))),
            (Route::Consumed, preedit("あ", 4))
        );
    }

    #[test]
    fn moving_to_a_hidden_field_drops_the_preedit() {
        let mut ime = hiragana();
        ime.key_press(Some(Event::Char('a')));
        ime.content_type(HINT_HIDDEN_TEXT, 0);
        assert_eq!(ime.done(), preedit("", 2));
        assert_eq!(ime.preedit(), "");
    }

    #[test]
    fn activate_resets_an_earlier_content_type() {
        let mut ime = Ime::new();
        ime.content_type(0, PURPOSE_PASSWORD);
        ime.activate();
        ime.done();
        ime.key_press(Some(Event::ToggleMode));
        assert_eq!(
            ime.key_press(Some(Event::Char('a'))),
            (Route::Consumed, preedit("あ", 1))
        );
    }
}
