#![allow(
    dead_code,
    reason = "each test file of the effects uses a part of the helpers"
)]

use std::time::{Duration, Instant, UNIX_EPOCH};

use approval_queue::{
    judge_lines::{GivenVerdict, Verdict},
    judge_state::{JudgeState, Judgment},
    list_state::ListState,
    listed_entry::ListedEntry,
};
use ratatui::{buffer::Buffer, layout::Rect, style::Color};

use crate::list_screen::{RECEIVED, buffer_of, lines_of, push};

pub const NOW: u64 = RECEIVED * 1000 + 3_000;

pub fn given(verdict: Verdict) -> GivenVerdict {
    GivenVerdict {
        verdict,
        reason: "Not its folder".to_owned(),
        summary: "Removes the worktree".to_owned(),
    }
}

pub fn judged(verdict: Verdict) -> JudgeState {
    JudgeState::Judged(given(verdict))
}

pub fn in_review(messages: u32) -> JudgeState {
    JudgeState::InReview {
        judging: true,
        messages,
    }
}

pub fn prompt_with(id: &str, state: JudgeState) -> ListedEntry {
    let mut listed = push();
    listed.id = id.to_owned();
    listed.entry.judge = Some(Judgment { state, at: NOW });
    listed
}

pub fn noted_state(entries: Vec<ListedEntry>) -> ListState {
    let mut state = ListState::default();
    state.refresh(crate::list_screen::prompts(entries), Instant::now());
    state.note_effects(NOW);
    state
}

pub fn renote(state: &mut ListState, entries: Vec<ListedEntry>, at: u64) {
    state.refresh(crate::list_screen::prompts(entries), Instant::now());
    state.note_effects(NOW + at);
}

pub fn buffer_at(state: &ListState, after: u64) -> Buffer {
    buffer_of(
        state,
        110,
        24,
        UNIX_EPOCH + Duration::from_millis(NOW + after),
    )
    .0
}

pub fn lines_at(state: &ListState, after: u64) -> Vec<String> {
    lines_of(&buffer_at(state, after))
}

pub fn rows(buffer: &Buffer, area: Rect) -> Vec<String> {
    (area.y..area.bottom())
        .map(|y| {
            (area.x..area.right())
                .map(|x| buffer[(x, y)].symbol())
                .collect()
        })
        .collect()
}

pub fn backgrounds(buffer: &Buffer, area: Rect) -> Vec<Vec<Color>> {
    (area.y..area.bottom())
        .map(|y| (area.x..area.right()).map(|x| buffer[(x, y)].bg).collect())
        .collect()
}

pub fn foregrounds(buffer: &Buffer, area: Rect) -> Vec<Vec<Color>> {
    (area.y..area.bottom())
        .map(|y| (area.x..area.right()).map(|x| buffer[(x, y)].fg).collect())
        .collect()
}
