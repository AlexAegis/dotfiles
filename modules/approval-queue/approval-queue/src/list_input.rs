use std::{
    io,
    time::{Duration, Instant},
};

use ratatui::crossterm::event::Event;

use crate::{
    action::Action, input_wait::InputWait, list_state::ListState, terminal_event::take_event,
};

/// One step of the list between two draws: waits up to `wait` for input,
/// then takes one terminal event. After a wait that ended without input, it
/// fires the held answer that is due, so that the keys that wait are taken
/// first. Returns true when `carry_out` reports that the list quits.
pub fn take_input(
    state: &mut ListState,
    input_wait: &mut InputWait,
    wait: Duration,
    poll: impl FnMut(Duration) -> io::Result<bool>,
    read: impl FnOnce() -> io::Result<Event>,
    now: impl Fn() -> Instant,
    mut carry_out: impl FnMut(Action, &mut ListState) -> bool,
) -> io::Result<bool> {
    let Some(keys_queued_since) = input_wait.wait_for_input(wait, poll, &now)? else {
        return Ok(state
            .due_answer(now())
            .is_some_and(|answer| carry_out(answer, state)));
    };
    state.note_keys_queued_since(keys_queued_since);
    let action = take_event(state, read()?, now());
    if let Some(fired) = state.take_fired_answer()
        && carry_out(fired, state)
    {
        return Ok(true);
    }
    Ok(action.is_some_and(|action| carry_out(action, state)))
}
