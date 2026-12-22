use crate::{
    Board,
    buttons::Buttons,
    gestures::{AnswerKey, Effect, Input, KeyId, LONG_MUTE, SHORT_MUTE},
};
use command_center_api::{CommandHandle, SubmitError, question::MAX_MESSAGE_CHARS};
use rune::{Ime, Key, KeyEvent, TextEdit, Tx};

#[derive(Default)]
pub struct Client {
    pub board: Board,
    pub(crate) buttons: Buttons,
    pub(crate) editor: TextEdit,
    pub(crate) commands: Option<CommandHandle>,
    #[cfg(feature = "desktop")]
    pub(crate) connection: crate::app::Connection,
}

impl From<Board> for Client {
    fn from(board: Board) -> Self {
        Self {
            board,
            ..Self::default()
        }
    }
}

impl Client {
    pub(crate) fn apply(&mut self, effect: Effect, tx: &mut Tx) -> bool {
        match effect {
            Effect::None => {}
            Effect::Pass => return false,
            Effect::Edit(text) => {
                self.editor = TextEdit::new(text);
                self.editor.set_max_len(Some(MAX_MESSAGE_CHARS));
                if self.board.text_blocked() {
                    tx.blur();
                } else {
                    tx.focus("draft", false);
                }
            }
            Effect::Submit(submission) => {
                let result = self
                    .commands
                    .as_ref()
                    .ok_or(SubmitError::Unavailable)
                    .and_then(|commands| commands.submit(submission.command));
                self.board.gestures.submitted(submission.pending, result);
            }
            Effect::Quit => tx.quit(),
            Effect::Scroll(dy) => {
                if let Some(page) = self.board.newest()
                    && let Some(item) = page.selected()
                {
                    tx.scroll_by_f64(item.scroll_key(page), None, Some(dy));
                }
            }
        }
        true
    }

    pub fn key_down(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        let input = translate(event);
        let editing = self.board.draft.is_some();
        let effect = self.board.key_down(
            input,
            tx.physical_key().map(|code| code as u32),
            tx.key_repeat(),
            &self.editor.text,
            rune::commit_generation(),
        );
        if editing && self.board.draft.is_none() {
            self.editor = TextEdit::default();
            tx.blur();
        }
        self.apply(effect, tx)
    }

    pub fn key_up(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        let answer = match translate(event) {
            Input::Answer(key) => Some(key),
            _ => None,
        };
        let id = if let Some(code) = tx.physical_key() {
            KeyId::Physical(code as u32)
        } else {
            KeyId::Logical(match &event.key {
                Key::Text(s) if s.eq_ignore_ascii_case("a") => AnswerKey::Approve,
                Key::Text(s) if s.eq_ignore_ascii_case("d") => AnswerKey::Decline,
                Key::Command('a' | 'A') => AnswerKey::Approve,
                Key::Command('d' | 'D') => AnswerKey::Decline,
                Key::Enter => AnswerKey::Enter,
                _ => return false,
            })
        };
        let effect = self.board.key_up(id, answer, rune::commit_generation());
        self.apply(effect, tx)
    }

    pub fn ime(&mut self, event: &Ime, _: &mut Tx) -> bool {
        if matches!(event, Ime::Commit(_) | Ime::Preedit(..)) {
            return !self.board.text_input();
        }
        false
    }

    pub(crate) fn focus(&mut self, focused: bool, tx: &mut Tx) {
        self.board.gestures.focus(focused, self.board.clock);
        if self.board.draft.is_some() {
            tx.blur();
        }
    }
}

fn translate(event: &KeyEvent) -> Input {
    let m = event.mods;
    if m.ctrl && !m.shift && !m.alt && !m.logo && matches!(event.key, Key::Command('c')) {
        return Input::Interrupt;
    }
    if m.ctrl || m.alt || m.cmd || m.logo {
        return Input::Other;
    }
    match &event.key {
        Key::Text(s) => match s.as_str() {
            "a" => Input::Answer(AnswerKey::Approve),
            "d" => Input::Answer(AnswerKey::Decline),
            "j" => Input::Neighbor(true),
            "k" => Input::Neighbor(false),
            "m" => Input::Message,
            "t" => Input::Type,
            "s" => Input::Mute(SHORT_MUTE),
            "S" => Input::Mute(LONG_MUTE),
            "u" => Input::Unmute,
            "q" => Input::Quit,
            _ => match s.as_bytes() {
                [n @ b'1'..=b'9'] => Input::Option(usize::from(n - b'1')),
                _ => Input::Other,
            },
        },
        Key::Enter => Input::Answer(AnswerKey::Enter),
        Key::Escape => Input::Escape,
        Key::Tab => Input::Tab(m.shift),
        Key::Left => Input::Focus(false),
        Key::Right => Input::Focus(true),
        Key::Up => Input::Neighbor(false),
        Key::Down => Input::Neighbor(true),
        Key::PageUp => Input::Page(false),
        Key::PageDown => Input::Page(true),
        _ => Input::Other,
    }
}
