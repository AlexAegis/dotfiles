use std::time::Duration;

use super::ListState;
use crate::{
    float_in_sound::SoundRequest,
    list_clock::{ANIMATION_FRAME, MOVING_BORDER_FRAME},
    list_effects::ListEffects,
    review::Judgment,
};

impl ListState {
    pub(crate) fn note_approvals(&mut self, approvals: Vec<String>, now_millis: u64) {
        self.effects.note_approvals(approvals, now_millis);
    }

    pub fn note_effects(&mut self, now_millis: u64) {
        self.effects_at_millis = now_millis;
        self.effects.note(&self.entries, &self.recorded, now_millis);
        self.recorded.retain(|id, _| self.answered.contains_key(id));
    }

    pub fn note_judgment_of_left_entry(&mut self, id: &str, judgment: &Judgment, now_millis: u64) {
        self.effects
            .note_judgment_of_left_entry(id, judgment, now_millis);
    }

    #[must_use]
    pub fn effects(&self) -> &ListEffects {
        &self.effects
    }

    pub fn take_sounds(&mut self) -> Vec<SoundRequest> {
        self.effects.take_sounds()
    }

    #[must_use]
    pub fn frame_interval(&self) -> Option<Duration> {
        if self.animates() {
            Some(ANIMATION_FRAME)
        } else if self.buttons_drawn && self.buttons.has_focus() {
            Some(MOVING_BORDER_FRAME)
        } else {
            None
        }
    }

    #[must_use]
    pub fn animates(&self) -> bool {
        self.pressed_pane_button().is_some()
            || self.held_answer.is_some()
            || self.effects.animates(&self.entries, self.effects_at_millis)
            || (self.buttons_drawn && self.buttons.animates())
            || (self.buttons_drawn
                && self
                    .selected()
                    .is_some_and(|listed| self.button_looks(listed, self.drawn_at_millis).fills()))
    }
}
