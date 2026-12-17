use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use ratatui::{Terminal, backend::Backend};

use crate::{
    command_center_page::CommandCenterPage, command_center_view, list_clock::ListClock,
    list_state::ListState, queue_folder::QueueFolder, queue_units,
};

pub fn list_pass<B>(
    terminal: &mut Terminal<B>,
    page: CommandCenterPage,
    queue: &QueueFolder,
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
    if clock.is_read_due(start) {
        let wall_epoch = wall_now
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let cleanup = queue.remove_leftovers();
        queue.prune_notifications(wall_epoch)?;
        state.refresh_queue(queue.waiting()?, queue.notifications(wall_epoch)?, start);
        let refresh_error = match queue.judge_approvals() {
            Ok(approvals) => {
                state.note_approvals(approvals, effects_millis);
                cleanup
                    .err()
                    .map(|error| format!("Queue cleanup failed: {error:#}"))
            }
            Err(error) => Some(format!("Cannot read judge approvals: {error:#}")),
        };
        state.show_refresh_error(refresh_error);
        for id in state.entries_that_left() {
            if let Some(judgment) = queue.judgment_of(&id) {
                state.note_judgment_of_left_entry(&id, &judgment, effects_millis);
            }
        }
        state.show_mute(queue.pings_muted_until());
        state.show_sessions(queue.sessions()?);
        state.show_queue_stopped(queue_units::is_stopped());
        if let Some(id) = state.draft_entry_that_left().map(str::to_owned) {
            state.show_judgment_of_left_draft(queue.judgment_of(&id));
        }
        clock.note_read(now());
    }
    state.update_pressed_look(start);
    state.note_effects(effects_millis);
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
