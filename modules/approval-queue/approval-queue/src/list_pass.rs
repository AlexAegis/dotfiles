use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use command_center_api::Update;
use ratatui::{Terminal, backend::Backend};

use crate::{
    command_center_page::CommandCenterPage, command_center_view, list_clock::ListClock,
    list_state::ListState,
};

pub fn list_pass<B>(
    terminal: &mut Terminal<B>,
    page: CommandCenterPage,
    update: Option<Update>,
    state: &mut ListState,
    clock: &mut ListClock,
    mut now: impl FnMut() -> Instant,
    wall_clock: impl FnOnce() -> SystemTime,
) -> Result<Duration>
where
    B: Backend,
    B::Error: Send + Sync + 'static,
{
    let start = now();
    let wall_now = wall_clock();
    let effects_millis = clock.effects_millis(start);
    let mut have_entries = state.effects().has_baseline();
    if let Some(update) = update {
        if update.interrupted
            || state
                .selected()
                .is_some_and(|p| update.changed_prompts.contains(p.target.id()))
        {
            state.cancel_held_answer(start);
        }
        if let Some(snapshot) = update.snapshot {
            have_entries |= !snapshot.stale;
            state.apply_snapshot(snapshot, start);
        }
        state.note_approvals(update.notices, effects_millis);
        for (id, judgment) in update.departures {
            state.note_judgment_of_left_entry(&id, &judgment, effects_millis);
            if state.draft_entry_that_left() == Some(&id) {
                state.show_judgment_of_left_draft(Some(judgment));
            }
        }
    }
    if clock.is_read_due(start) {
        clock.note_read(now());
    }
    state.update_pressed_look(start);
    if have_entries {
        state.note_effects(effects_millis);
    }
    let mut drawn_pane = None;
    terminal.draw(|frame| {
        drawn_pane = command_center_view::draw(frame, page, state, wall_now, effects_millis);
    })?;
    if let Some(drawn_pane) = drawn_pane {
        state.show_drawn_pane(drawn_pane, start);
    }
    let end = now();
    let wait = clock.wait(end, state.frame_interval());
    Ok(state
        .until_due_answer(end)
        .map_or(wait, |until_due| wait.min(until_due)))
}
