mod key_events;
mod list_screen;

use std::{
    cell::Cell,
    io,
    time::{Duration, Instant},
};

use approval_queue::{
    action::Action,
    input_wait::InputWait,
    list_input::take_input,
    list_state::{ListState, SAME_KEY_WINDOW},
    terminal_event::take_event,
};
use key_events::{after, ctrl_c, press, release, two_prompts, with_key_releases};
use list_screen::{approved, shown_state_with};
use ratatui::crossterm::event::Event;

const LOOP_WAIT: Duration = Duration::from_millis(30);

struct ListSteps {
    state: ListState,
    input_wait: InputWait,
    clock: Cell<Instant>,
    carried_out: Vec<Action>,
}

impl ListSteps {
    fn new(state: ListState, start: Instant) -> Self {
        Self {
            state,
            input_wait: InputWait::starting_at(start),
            clock: Cell::new(start),
            carried_out: Vec::new(),
        }
    }

    fn step(&mut self, at: Instant, waiting: Option<Event>) -> bool {
        self.clock.set(at);
        let has_input = waiting.is_some();
        let mut waiting = waiting;
        let carried_out = &mut self.carried_out;
        let clock = &self.clock;
        take_input(
            &mut self.state,
            &mut self.input_wait,
            LOOP_WAIT,
            |_| Ok(has_input),
            || {
                waiting
                    .take()
                    .ok_or_else(|| io::Error::other("no input waits"))
            },
            || clock.get(),
            |action, _| {
                let quits = action == Action::Quit;
                carried_out.push(action);
                quits
            },
        )
        .unwrap()
    }
}

#[test]
fn should_take_the_input_that_waits_before_it_fires_the_due_answer() {
    let (mut state, later) = shown_state_with(two_prompts());
    take_event(&mut state, press('a'), later);
    let mut list = ListSteps::new(state, later);
    let overdue = later + SAME_KEY_WINDOW + Duration::from_millis(100);
    assert!(!list.step(overdue, Some(press('a'))));
    assert_eq!(list.carried_out, []);
    assert!(!list.step(overdue + Duration::from_millis(30), None));
    assert_eq!(list.carried_out, []);
    assert!(!list.step(overdue + SAME_KEY_WINDOW, None));
    assert_eq!(list.carried_out, vec![approved("1-1")]);
}

#[test]
fn should_fire_the_due_answer_after_a_wait_without_input() {
    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, press('a'), later);
    take_event(&mut state, release('a'), later);
    let mut list = ListSteps::new(state, later);
    assert!(!list.step(after(later, 49), None));
    assert_eq!(list.carried_out, []);
    assert!(!list.step(after(later, 50), None));
    assert_eq!(list.carried_out, vec![approved("1-1")]);
}

#[test]
fn should_carry_out_the_fired_answer_before_the_quit_of_the_same_key() {
    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, press('a'), later);
    take_event(&mut state, release('a'), later);
    let mut list = ListSteps::new(state, later);
    assert!(list.step(after(later, 20), Some(ctrl_c())));
    assert_eq!(list.carried_out, vec![approved("1-1"), Action::Quit]);
}
