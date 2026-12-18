use std::time::Instant;

use super::{ListState, contains};
use crate::{
    button_looks::ButtonLooks,
    buttons::AnswerButton,
    judge_state::{JudgeState, Judgment},
    listed_entry::ListedEntry,
};

impl ListState {
    #[must_use]
    pub fn animates(&self) -> bool {
        self.pressed_pane_button().is_some()
            || self.held_answer.is_some()
            || self.effects_animate()
            || (self.buttons_drawn
                && self
                    .selected()
                    .is_some_and(|listed| self.button_looks(listed, self.drawn_at_millis).fills()))
    }

    #[must_use]
    pub fn draft_entry_that_left(&self) -> Option<&str> {
        self.draft
            .as_ref()
            .filter(|draft| !contains(&self.entries, &draft.id))
            .map(|draft| draft.id.as_str())
    }

    pub fn show_judgment_of_left_draft(&mut self, judgment: Option<Judgment>) {
        if let (Some(draft), Some(judgment)) = (&self.draft, judgment)
            && !contains(&self.entries, &draft.id)
        {
            self.draft_judgment = Some((draft.id.clone(), judgment.state));
        }
    }

    pub(super) fn selected_judge_state(&self) -> Option<JudgeState> {
        self.selected().map(|listed| judge_state_of(listed).clone())
    }

    pub(super) fn start_quiet_time_at_judge_change(
        &mut self,
        before: Option<JudgeState>,
        now: Instant,
    ) {
        if before
            .zip(self.selected().map(judge_state_of))
            .is_some_and(|(before, after)| changes_buttons(&before, after))
        {
            self.start_quiet_time(now);
        }
    }

    pub(super) fn start_quiet_time_at_new_active_button(&mut self, now: Instant) {
        let drawn = self.selected().map(|listed| {
            (
                listed.id.clone(),
                self.button_looks(listed, self.drawn_at_millis),
            )
        });
        if let (Some((id_before, before)), Some((id, after))) = (&self.drawn_looks, &drawn)
            && id_before == id
            && turns_active(*before, *after)
        {
            self.start_quiet_time(now);
        }
        self.drawn_looks = drawn;
    }

    pub(super) fn note_draft_judgment(&mut self) {
        if let Some(draft) = &self.draft
            && let Some(listed) = self.entries.iter().find(|listed| listed.id == draft.id)
        {
            self.draft_judgment = Some((draft.id.clone(), judge_state_of(listed).clone()));
        }
    }

    pub(super) fn draft_was_declined_by_judge(&self) -> bool {
        self.draft
            .as_ref()
            .zip(self.draft_judgment.as_ref())
            .is_some_and(|(draft, (id, state))| {
                draft.id == *id && matches!(state, JudgeState::DeclinedByJudge(_))
            })
    }

    pub(crate) fn button_looks(&self, listed: &ListedEntry, at: u64) -> ButtonLooks {
        if listed.entry.review_is_advisory() && self.answered.contains_key(&listed.id) {
            ButtonLooks::GREY
        } else {
            ButtonLooks::of(&listed.entry, at)
        }
    }

    pub(super) fn looks_of(&self, id: &str) -> ButtonLooks {
        self.entries
            .iter()
            .find(|listed| listed.id == id)
            .map_or_else(ButtonLooks::default, |listed| {
                self.button_looks(listed, self.drawn_at_millis)
            })
    }
}

fn judge_state_of(listed: &ListedEntry) -> &JudgeState {
    Judgment::state_of(listed.entry.judge.as_ref())
}

fn turns_active(before: ButtonLooks, after: ButtonLooks) -> bool {
    [AnswerButton::Approve, AnswerButton::Decline]
        .into_iter()
        .any(|button| {
            !before.of_button(button).takes_press() && after.of_button(button).takes_press()
        })
}

fn changes_buttons(before: &JudgeState, after: &JudgeState) -> bool {
    match (before, after) {
        (JudgeState::InReview { .. }, JudgeState::InReview { .. }) => false,
        _ => before != after,
    }
}
