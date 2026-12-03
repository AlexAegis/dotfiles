mod list_screen;

use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

use approval_queue::{
    input_wait::InputWait, list_state::ListState, listed_entry::ListedEntry,
    terminal_event::take_event,
};
use list_screen::{listed, push, shown_state_with};
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde_json::json;

const LOOP_WAIT: Duration = Duration::from_millis(250);
const STALL: Duration = Duration::from_secs(2);
const BATCH: u64 = 5;
const SAME_KEY_AGAIN: &str = "No answer: the same key came again within 0.7 seconds";

struct WaitRun {
    keys_queued_since: Option<Instant>,
    poll_timeouts: Vec<Duration>,
}

fn press_a() -> Event {
    Event::Key(KeyEvent::new_with_kind(
        KeyCode::Char('a'),
        KeyModifiers::NONE,
        KeyEventKind::Press,
    ))
}

fn second() -> ListedEntry {
    listed("1-2", "agent", "Bash", &json!({ "command": "ls" }), None)
}

fn after(start: Instant, millis: u64) -> Instant {
    start + Duration::from_millis(millis)
}

fn answered_first_prompt() -> (ListState, Instant) {
    let (mut state, answered_at) = shown_state_with(vec![push(), second()]);
    state.note_keys_queued_since(answered_at);
    assert!(take_event(&mut state, press_a(), answered_at).is_some());
    state.refresh(vec![second()], after(answered_at, 10));
    (state, answered_at)
}

fn run_wait(
    input_wait: &mut InputWait,
    poll_results: &[bool],
    clock_readings: &[Instant],
) -> WaitRun {
    let mut results = poll_results.iter().copied();
    let mut poll_timeouts = Vec::new();
    let clock = RefCell::new(clock_readings.iter().copied());
    let keys_queued_since = input_wait
        .wait_for_input(
            LOOP_WAIT,
            |timeout| {
                poll_timeouts.push(timeout);
                Ok(results.next().expect("a result for each poll"))
            },
            || {
                clock
                    .borrow_mut()
                    .next()
                    .expect("a reading for each look at the clock")
            },
        )
        .expect("the polls return no error");
    assert_eq!(results.next(), None, "a poll result stayed unused");
    assert_eq!(
        clock.borrow_mut().next(),
        None,
        "a clock reading stayed unused"
    );
    WaitRun {
        keys_queued_since,
        poll_timeouts,
    }
}

fn answer_after_wait(state: &mut ListState, run: &WaitRun, read_at: Instant) -> bool {
    let keys_queued_since = run.keys_queued_since.expect("input after the wait");
    state.note_keys_queued_since(keys_queued_since);
    take_event(state, press_a(), read_at).is_some()
}

#[test]
fn should_count_a_press_that_wakes_the_wait_from_its_arrival() {
    let (mut state, answered_at) = answered_first_prompt();
    let mut input_wait = InputWait::starting_at(answered_at);
    let arrived = after(answered_at, 900);
    let run = run_wait(
        &mut input_wait,
        &[false, true],
        &[after(answered_at, 650), arrived],
    );
    assert_eq!(run.poll_timeouts, vec![Duration::ZERO, LOOP_WAIT]);
    assert_eq!(run.keys_queued_since, Some(arrived));
    assert!(answer_after_wait(&mut state, &run, arrived));
    assert_ne!(state.notice(), Some(SAME_KEY_AGAIN));
}

#[test]
fn should_refuse_a_press_that_wakes_the_wait_within_the_window_with_the_notice() {
    let (mut state, answered_at) = answered_first_prompt();
    let mut input_wait = InputWait::starting_at(answered_at);
    let arrived = after(answered_at, 600);
    let run = run_wait(
        &mut input_wait,
        &[false, true],
        &[after(answered_at, 400), arrived],
    );
    assert!(!answer_after_wait(&mut state, &run, arrived));
    assert_eq!(state.notice(), Some(SAME_KEY_AGAIN));
}

#[test]
fn should_count_presses_found_waiting_from_the_last_empty_poll() {
    let (mut state, answered_at) = answered_first_prompt();
    let mut input_wait = InputWait::starting_at(answered_at);
    let empty_at = after(answered_at, 20);
    let idle = run_wait(&mut input_wait, &[false, false], &[answered_at, empty_at]);
    assert_eq!(idle.keys_queued_since, None);
    let read_at = answered_at + STALL;
    for index in 0..BATCH {
        let run = run_wait(&mut input_wait, &[true], &[]);
        assert_eq!(run.poll_timeouts, vec![Duration::ZERO]);
        assert_eq!(run.keys_queued_since, Some(empty_at));
        assert!(!answer_after_wait(&mut state, &run, after(read_at, index)));
    }
    let next = after(read_at, BATCH + 30);
    let woken = run_wait(
        &mut input_wait,
        &[false, true],
        &[after(read_at, BATCH), next],
    );
    assert!(!answer_after_wait(&mut state, &woken, next));
    assert_eq!(state.notice(), Some(SAME_KEY_AGAIN));
}

#[test]
fn should_count_a_press_found_after_a_wait_without_input_from_the_end_of_that_wait() {
    let (mut state, answered_at) = answered_first_prompt();
    let mut input_wait = InputWait::starting_at(answered_at);
    let wait_end = after(answered_at, 800);
    let idle = run_wait(
        &mut input_wait,
        &[false, false],
        &[after(answered_at, 550), wait_end],
    );
    assert_eq!(idle.keys_queued_since, None);
    let found = run_wait(&mut input_wait, &[true], &[]);
    assert_eq!(found.keys_queued_since, Some(wait_end));
    assert!(answer_after_wait(
        &mut state,
        &found,
        after(answered_at, 820)
    ));
}

#[test]
fn should_keep_the_last_empty_poll_for_input_found_after_a_wake() {
    let (_, answered_at) = answered_first_prompt();
    let mut input_wait = InputWait::starting_at(answered_at);
    let wait_start = after(answered_at, 650);
    let woken = run_wait(
        &mut input_wait,
        &[false, true],
        &[wait_start, after(answered_at, 900)],
    );
    assert_eq!(woken.keys_queued_since, Some(after(answered_at, 900)));
    let found = run_wait(&mut input_wait, &[true], &[]);
    assert_eq!(found.keys_queued_since, Some(wait_start));
}
