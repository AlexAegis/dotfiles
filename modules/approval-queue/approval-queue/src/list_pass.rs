use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use ratatui::{Terminal, backend::Backend};

use crate::{
    command_center_page::CommandCenterPage, command_center_view, list_clock::ListClock,
    list_state::ListState, queue_folder::QueueFolder, queue_units,
};

pub fn list_pass<B>(
    terminal: &mut Terminal<B>,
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
    let effects_millis = clock.effects_millis(start);
    if clock.is_read_due(start) {
        queue.remove_leftovers()?;
        state.refresh(queue.waiting()?, start);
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
    let wall_now = wall_clock();
    state.note_effects(effects_millis);
    let mut drawn_pane = None;
    terminal.draw(|frame| {
        let window = frame.area();
        drawn_pane = command_center_view::draw_page(
            frame,
            window,
            CommandCenterPage::Queue,
            state,
            wall_now,
            effects_millis,
        );
    })?;
    if let Some(drawn_pane) = drawn_pane {
        state.show_drawn_pane(drawn_pane, start);
    }
    Ok(clock.wait(now(), state.frame_interval()))
}
