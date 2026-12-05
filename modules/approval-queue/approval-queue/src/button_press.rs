use std::time::{Duration, Instant};

use crate::{
    button_effects::{BUTTON_FLASH_MILLIS, REFUSAL_SHAKE_MILLIS, shake_offset},
    buttons::AnswerButton,
};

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
    at: Instant,
    kind: PressKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PressKind {
    Taken { fired_at: Option<Instant> },
    Refused,
}

impl ButtonPress {
    /// The press of a held answer: sunken until the answer fires.
    pub(crate) fn taken(id: &str, button: AnswerButton, at: Instant) -> Self {
        Self {
            id: id.to_owned(),
            button,
            at,
            kind: PressKind::Taken { fired_at: None },
        }
    }

    pub(crate) fn refused(id: &str, button: AnswerButton, at: Instant) -> Self {
        Self {
            id: id.to_owned(),
            button,
            at,
            kind: PressKind::Refused,
        }
    }

    /// Ends the sunken look with the flash.
    pub(crate) fn fire(&mut self, now: Instant) {
        if let PressKind::Taken { fired_at } = &mut self.kind
            && fired_at.is_none()
        {
            *fired_at = Some(now.max(self.at));
        }
    }

    pub(crate) fn is_held(&self) -> bool {
        self.kind == PressKind::Taken { fired_at: None }
    }

    pub(crate) fn is_over(&self, now: Instant) -> bool {
        let end = match self.kind {
            PressKind::Taken { fired_at } => {
                fired_at.map(|fired| fired + Duration::from_millis(BUTTON_FLASH_MILLIS))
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
            PressKind::Taken { fired_at } => match fired_at {
                Some(fired) if now >= fired => PressLook {
                    flash: Some((button, millis_between(fired, now))),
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
