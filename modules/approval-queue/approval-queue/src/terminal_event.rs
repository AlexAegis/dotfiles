use std::time::Instant;

use ratatui::crossterm::event::{Event, KeyEventKind};

use crate::{
    action::Action,
    list_state::ListState,
    terminal_key::{key_of, released_key_of},
};

pub fn take_event(state: &mut ListState, event: Event, now: Instant) -> Option<Action> {
    match event {
        Event::Key(event) => match event.kind {
            KeyEventKind::Press => state.press(key_of(event)?, now),
            KeyEventKind::Repeat => state.repeat(key_of(event)?, now),
            KeyEventKind::Release => {
                state.release(&released_key_of(event)?, now);
                None
            }
        },
        Event::Paste(text) => {
            state.paste(&text, now);
            None
        }
        Event::FocusGained => {
            state.gain_focus(now);
            None
        }
        Event::FocusLost => {
            state.lose_focus(now);
            None
        }
        _ => None,
    }
}
