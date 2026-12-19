use crate::pane_button::AnswerButton;
use command_center_api::Actions;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ButtonLook {
    #[default]
    Active,
    Grey,
    Filling(u16),
}

impl ButtonLook {
    #[must_use]
    pub fn takes_press(self) -> bool {
        self != Self::Grey
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ButtonLooks {
    pub approve: ButtonLook,
    pub decline: ButtonLook,
}

impl ButtonLooks {
    pub(crate) const GREY: Self = Self {
        approve: ButtonLook::Grey,
        decline: ButtonLook::Grey,
    };

    #[must_use]
    pub fn of(actions: Actions, now: u64) -> Self {
        Self {
            approve: if actions.can_approve(now) {
                ButtonLook::Active
            } else {
                ButtonLook::Grey
            },
            decline: if actions.decline {
                actions
                    .deadline
                    .and_then(|deadline| deadline.filled_per_mille(now))
                    .map_or(ButtonLook::Active, ButtonLook::Filling)
            } else {
                ButtonLook::Grey
            },
        }
    }

    #[must_use]
    pub fn of_button(self, button: AnswerButton) -> ButtonLook {
        match button {
            AnswerButton::Approve => self.approve,
            AnswerButton::Decline => self.decline,
        }
    }

    #[must_use]
    pub fn fills(self) -> bool {
        matches!(self.decline, ButtonLook::Filling(_))
    }
}
