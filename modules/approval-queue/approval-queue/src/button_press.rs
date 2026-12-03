use std::time::{Duration, Instant};

use crate::{
    button_effects::{BUTTON_FLASH_MILLIS, REFUSAL_SHAKE_MILLIS, shake_offset},
    buttons::{AnswerButton, PRESSED_LOOK},
    key::Key,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressEnd {
    AfterPressedLook,
    AtKeyRelease,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PressLook {
    pub sunk: Option<AnswerButton>,
    pub flash: Option<(AnswerButton, u64)>,
    pub shake: Option<(AnswerButton, i8)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ButtonPress {
    pub(crate) id: String,
    button: AnswerButton,
    key: Key,
    at: Instant,
    kind: PressKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PressKind {
    Taken { released_at: Option<Instant> },
    Refused,
}

impl ButtonPress {
    pub(crate) fn taken(
        id: &str,
        button: AnswerButton,
        key: Key,
        at: Instant,
        end: PressEnd,
    ) -> Self {
        let released_at = match end {
            PressEnd::AfterPressedLook => Some(at + PRESSED_LOOK),
            PressEnd::AtKeyRelease => None,
        };
        Self {
            id: id.to_owned(),
            button,
            key,
            at,
            kind: PressKind::Taken { released_at },
        }
    }

    pub(crate) fn refused(id: &str, button: AnswerButton, key: Key, at: Instant) -> Self {
        Self {
            id: id.to_owned(),
            button,
            key,
            at,
            kind: PressKind::Refused,
        }
    }

    pub(crate) fn release(&mut self, key: Option<&Key>, now: Instant) {
        if let PressKind::Taken { released_at } = &mut self.kind
            && released_at.is_none()
            && key.is_none_or(|key| is_same_key(&self.key, key))
        {
            *released_at = Some(now.max(self.at));
        }
    }

    pub(crate) fn is_over(&self, now: Instant) -> bool {
        let end = match self.kind {
            PressKind::Taken { released_at } => {
                released_at.map(|released| released + Duration::from_millis(BUTTON_FLASH_MILLIS))
            }
            PressKind::Refused => Some(self.at + Duration::from_millis(REFUSAL_SHAKE_MILLIS)),
        };
        end.is_some_and(|end| now >= end)
    }

    pub(crate) fn look_at(&self, now: Instant) -> PressLook {
        let button = self.button;
        match self.kind {
            PressKind::Refused => PressLook {
                shake: Some((button, shake_offset(millis_between(self.at, now)))),
                ..PressLook::default()
            },
            PressKind::Taken { released_at } => match released_at {
                Some(released) if now >= released => PressLook {
                    flash: Some((button, millis_between(released, now))),
                    ..PressLook::default()
                },
                _ => PressLook {
                    sunk: Some(button),
                    ..PressLook::default()
                },
            },
        }
    }
}

fn millis_between(earlier: Instant, later: Instant) -> u64 {
    u64::try_from(later.saturating_duration_since(earlier).as_millis()).unwrap_or(u64::MAX)
}

fn is_same_key(pressed: &Key, released: &Key) -> bool {
    match (pressed, released) {
        (Key::Character(pressed), Key::Character(released)) => {
            pressed.to_lowercase().eq(released.to_lowercase())
        }
        _ => pressed == released,
    }
}
