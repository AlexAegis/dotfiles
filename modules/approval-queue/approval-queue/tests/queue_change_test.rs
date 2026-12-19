mod key_events;
mod list_screen;

use std::time::Instant;

use approval_queue::{
    list_state::{KEY_RELEASE_GRACE, ListState, SAME_KEY_WINDOW},
    listed_entry::ListedEntry,
    terminal_event::take_event,
};
use key_events::{
    SAME_KEY_DOWN, after, enter, press, release, second, third, two_prompts, with_flags,
    with_key_releases,
};
use list_screen::{approved, push, question_prompt, shown_state_with};
use ratatui::crossterm::event::{Event, KeyEventKind};

const QUEUE_CHANGED: &str = "Queue changed: press again";
const NOTHING_MARKED: &str = "Mark an option with its number first, or give an own answer with t";

type Setup = fn(Vec<ListedEntry>) -> (ListState, Instant);

const EACH_RELEASE_STATE: [Setup; 3] = [shown_state_with, with_flags, with_key_releases];

fn answer_keys() -> [Event; 3] {
    [enter(KeyEventKind::Press), press('a'), press('d')]
}

fn queue_changes() -> [Vec<ListedEntry>; 3] {
    [
        vec![second()],
        vec![push(), second(), third()],
        vec![second(), push()],
    ]
}

fn changed_after_the_keys_came(setup: Setup, entries: Vec<ListedEntry>) -> (ListState, Instant) {
    let (mut state, later) = setup(two_prompts());
    state.note_keys_queued_since(later);
    state.refresh(list_screen::prompts(entries), after(later, 10));
    (state, after(later, 20))
}

fn second_question() -> ListedEntry {
    let mut question = question_prompt();
    question.id = "1-2".to_owned();
    question
}

fn changed_to_a_question(setup: Setup) -> (ListState, Instant) {
    let (mut state, later) = setup(vec![push(), second_question()]);
    state.note_keys_queued_since(later);
    state.refresh(
        list_screen::prompts(vec![second_question()]),
        after(later, 10),
    );
    (state, after(later, 20))
}

fn marks_of_question(state: &ListState) -> Option<((usize, usize), bool)> {
    state
        .question_draft()
        .map(|draft| (draft.position(), draft.is_picked(0)))
}

fn holds_nothing(state: &mut ListState, at: Instant) -> bool {
    state.update_pressed_look(at);
    state.take_fired_answer().is_none()
        && state.pressed_button().is_none()
        && state.until_due_answer(at).is_none()
        && state.due_answer(at + SAME_KEY_WINDOW).is_none()
}

fn selected_id(state: &ListState) -> Option<&str> {
    state.selected().map(|listed| listed.target.id())
}

#[test]
fn should_refuse_an_answer_key_that_waited_while_a_refresh_changed_the_queue() {
    for setup in EACH_RELEASE_STATE {
        for entries in queue_changes() {
            for key in answer_keys() {
                let (mut state, at) = changed_after_the_keys_came(setup, entries.clone());
                assert_eq!(take_event(&mut state, key, at), None);
                assert_eq!(state.notice(), Some(QUEUE_CHANGED));
                assert!(holds_nothing(&mut state, at));
                assert_eq!(state.answer_of("1-1"), None);
                assert_eq!(state.answer_of("1-2"), None);
            }
        }
    }
}

#[test]
fn should_refuse_the_enter_of_a_question_that_waited_while_the_queue_changed() {
    let (mut state, later) = with_key_releases(vec![push()]);
    state.note_keys_queued_since(later);
    state.refresh(
        list_screen::prompts(vec![second_question()]),
        after(later, 10),
    );
    take_event(&mut state, press('1'), after(later, 20));
    assert_eq!(
        take_event(&mut state, enter(KeyEventKind::Press), after(later, 30)),
        None
    );
    assert_eq!(state.notice(), Some(QUEUE_CHANGED));
    assert_eq!(
        state.question_draft().map(|draft| draft.position()),
        Some((1, 2))
    );
}

#[test]
fn should_answer_an_answer_key_that_can_have_arrived_only_after_the_change() {
    for setup in EACH_RELEASE_STATE {
        for queued_since_millis in [10, 15] {
            let (mut state, later) = setup(two_prompts());
            state.refresh(list_screen::prompts(vec![second()]), after(later, 10));
            state.note_keys_queued_since(after(later, queued_since_millis));
            take_event(&mut state, press('a'), after(later, 20));
            take_event(&mut state, release('a'), after(later, 30));
            assert_ne!(state.notice(), Some(QUEUE_CHANGED));
            assert_eq!(
                state.due_answer(after(later, 20) + SAME_KEY_WINDOW),
                Some(approved("1-2"))
            );
        }
    }
}

#[test]
fn should_mark_nothing_for_a_number_that_waited_while_the_selected_prompt_left() {
    for setup in EACH_RELEASE_STATE {
        let (mut state, at) = changed_to_a_question(setup);
        assert_eq!(take_event(&mut state, press('1'), at), None);
        assert_eq!(state.notice(), Some(QUEUE_CHANGED));
        assert_eq!(marks_of_question(&state), Some(((1, 2), false)));
        let again = after(at, 1_500);
        state.note_keys_queued_since(again);
        take_event(&mut state, enter(KeyEventKind::Press), again);
        assert_eq!(state.notice(), Some(NOTHING_MARKED));
        assert_eq!(marks_of_question(&state), Some(((1, 2), false)));
    }
}

#[test]
fn should_open_no_text_for_a_t_that_waited_while_the_selected_prompt_left() {
    for setup in EACH_RELEASE_STATE {
        let (mut state, at) = changed_to_a_question(setup);
        assert_eq!(take_event(&mut state, press('t'), at), None);
        assert_eq!(state.notice(), Some(QUEUE_CHANGED));
        assert_eq!(state.question_text(), None);
        assert_eq!(marks_of_question(&state), Some(((1, 2), false)));
    }
}

#[test]
fn should_show_that_a_number_or_t_that_waited_has_no_function_on_a_prompt_without_questions() {
    for setup in EACH_RELEASE_STATE {
        for key in ['1', 't'] {
            let (mut state, at) = changed_after_the_keys_came(setup, vec![second()]);
            take_event(&mut state, press(key), at);
            assert_eq!(
                state.notice(),
                Some(format!("Key {key} has no function").as_str())
            );
        }
    }
}

#[test]
fn should_show_that_the_question_has_its_answer_at_a_number_that_waited() {
    let (mut state, later) = with_key_releases(vec![second_question(), push()]);
    for (millis, event) in [
        (10, press('1')),
        (20, enter(KeyEventKind::Press)),
        (30, enter(KeyEventKind::Release)),
        (40, press('1')),
        (50, enter(KeyEventKind::Press)),
        (60, enter(KeyEventKind::Release)),
    ] {
        state.note_keys_queued_since(after(later, millis));
        take_event(&mut state, event, after(later, millis));
    }
    assert!(state.due_answer(after(later, 200)).is_some());
    assert!(state.answer_of("1-2").is_some());
    state.note_keys_queued_since(after(later, 300));
    state.refresh(
        list_screen::prompts(vec![second_question(), third()]),
        after(later, 310),
    );
    take_event(&mut state, press('1'), after(later, 320));
    assert_eq!(state.notice(), Some("The prompt has its answer"));
}

#[test]
fn should_mark_the_option_of_a_number_that_came_after_the_new_queue_was_drawn() {
    for setup in EACH_RELEASE_STATE {
        let (mut state, later) = setup(vec![push(), second_question()]);
        state.refresh(
            list_screen::prompts(vec![second_question()]),
            after(later, 10),
        );
        state.note_keys_queued_since(after(later, 15));
        take_event(&mut state, press('1'), after(later, 20));
        assert_ne!(state.notice(), Some(QUEUE_CHANGED));
        assert_eq!(marks_of_question(&state), Some(((1, 2), true)));
    }
}

#[test]
fn should_answer_the_prompt_that_j_selected_in_the_same_batch_of_keys() {
    for setup in EACH_RELEASE_STATE {
        let (mut state, later) = setup(vec![push(), second(), third()]);
        state.note_keys_queued_since(later);
        state.refresh(
            list_screen::prompts(vec![push(), second(), third()]),
            after(later, 5),
        );
        take_event(&mut state, press('j'), after(later, 10));
        assert_eq!(selected_id(&state), Some("1-2"));
        take_event(&mut state, enter(KeyEventKind::Press), after(later, 20));
        take_event(&mut state, enter(KeyEventKind::Release), after(later, 30));
        assert_ne!(state.notice(), Some(QUEUE_CHANGED));
        assert_eq!(
            state.due_answer(after(later, 20) + SAME_KEY_WINDOW),
            Some(approved("1-2"))
        );
    }
}

#[test]
fn should_refuse_the_enter_after_j_when_the_queue_changed_before_the_batch_was_read() {
    let (mut state, later) = with_key_releases(two_prompts());
    state.note_keys_queued_since(later);
    state.refresh(list_screen::prompts(vec![push(), third()]), after(later, 5));
    take_event(&mut state, press('j'), after(later, 10));
    assert_eq!(selected_id(&state), Some("1-3"));
    take_event(&mut state, enter(KeyEventKind::Press), after(later, 20));
    assert_eq!(state.notice(), Some(QUEUE_CHANGED));
    assert!(holds_nothing(&mut state, after(later, 20)));
    assert_eq!(state.answer_of("1-3"), None);
}

#[test]
fn should_answer_nothing_at_the_repeats_and_the_release_of_a_refused_enter() {
    let (mut state, at) = changed_after_the_keys_came(with_key_releases, vec![second()]);
    take_event(&mut state, enter(KeyEventKind::Press), at);
    for (millis, kind) in [(600, KeyEventKind::Press), (640, KeyEventKind::Repeat)] {
        state.note_keys_queued_since(after(at, millis));
        take_event(&mut state, enter(kind), after(at, millis));
    }
    assert_eq!(state.notice(), Some(QUEUE_CHANGED));
    assert!(holds_nothing(&mut state, after(at, 640)));
    state.note_keys_queued_since(after(at, 700));
    take_event(&mut state, enter(KeyEventKind::Release), after(at, 700));
    assert!(holds_nothing(
        &mut state,
        after(at, 700) + KEY_RELEASE_GRACE
    ));
    assert_eq!(state.answer_of("1-2"), None);
    let again = after(at, 1_000);
    state.note_keys_queued_since(again);
    take_event(&mut state, enter(KeyEventKind::Press), again);
    take_event(&mut state, enter(KeyEventKind::Release), again);
    assert_eq!(
        state.due_answer(again + KEY_RELEASE_GRACE),
        Some(approved("1-2"))
    );
}

#[test]
fn should_take_the_next_press_of_a_refused_key_as_down_while_no_release_is_proven() {
    let (mut state, at) = changed_after_the_keys_came(shown_state_with, vec![second()]);
    take_event(&mut state, press('a'), at);
    take_event(&mut state, press('a'), after(at, 600));
    assert_eq!(state.notice(), Some(SAME_KEY_DOWN));
    assert!(holds_nothing(&mut state, after(at, 600)));
    let again = after(at, 1_400);
    state.note_keys_queued_since(again);
    take_event(&mut state, press('a'), again);
    assert_eq!(
        state.due_answer(again + SAME_KEY_WINDOW),
        Some(approved("1-2"))
    );
}

#[test]
fn should_fire_a_released_answer_first_and_then_refuse_the_waiting_press() {
    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, press('a'), later);
    take_event(&mut state, release('a'), after(later, 100));
    state.note_keys_queued_since(after(later, 110));
    state.refresh(
        list_screen::prompts(vec![push(), second(), third()]),
        after(later, 120),
    );
    take_event(&mut state, press('d'), after(later, 130));
    assert_eq!(state.take_fired_answer(), Some(approved("1-1")));
    assert_eq!(state.notice(), Some(QUEUE_CHANGED));
    assert!(holds_nothing(&mut state, after(later, 130)));
}
