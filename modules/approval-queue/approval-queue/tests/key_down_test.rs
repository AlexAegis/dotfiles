mod effects_screen;
mod key_events;
mod list_screen;

use std::time::Duration;

use approval_queue::{
    judge_state::JudgeState,
    key::Key,
    list_state::{KEY_RELEASE_GRACE, ListState, SAME_KEY_WINDOW},
    listed_entry::ListedEntry,
    terminal_event::take_event,
};
use effects_screen::prompt_with;
use key_events::{
    ENTRY_LEFT, SAME_KEY_AGAIN, SAME_KEY_DOWN, after, approved, enter, escape, press, release,
    second, third, two_prompts, with_flags, with_key_releases,
};
use list_screen::{listed, push, shown_state_with};
use ratatui::crossterm::event::{Event, KeyEventKind};
use serde_json::json;

fn three_questions() -> ListedEntry {
    let question = |text: &str| json!({ "question": text, "header": "Step", "options": [{ "label": "yes" }], "multiSelect": false });
    listed(
        "1-1",
        "agent",
        "AskUserQuestion",
        &json!({ "questions": [question("One?"), question("Two?"), question("Three?")] }),
        None,
    )
}

fn holds_nothing(state: &mut ListState, at: std::time::Instant) -> bool {
    state.update_pressed_look(at);
    state.pressed_button().is_none() && state.until_due_answer(at).is_none()
}

#[test]
fn should_answer_nothing_for_the_next_prompt_at_press_kind_repeats_of_a_held_enter() {
    let (mut state, later) = with_key_releases(two_prompts());
    for _ in 0..4 {
        assert_eq!(
            take_event(&mut state, enter(KeyEventKind::Press), later),
            None
        );
    }
    state.refresh(vec![second()], later);
    for _ in 0..2 {
        assert_eq!(
            take_event(&mut state, enter(KeyEventKind::Press), later),
            None
        );
        assert_eq!(state.take_fired_answer(), None);
    }
    take_event(&mut state, enter(KeyEventKind::Release), later);
    assert_eq!(state.due_answer(later + KEY_RELEASE_GRACE), None);
    assert_eq!(state.notice(), Some(ENTRY_LEFT));
    assert_eq!(state.answer_of("1-2"), None);
    assert!(holds_nothing(&mut state, after(later, 1_000)));
}

#[test]
fn should_keep_a_question_at_its_next_step_while_enter_repeats_as_presses() {
    let (mut state, later) = shown_state_with(vec![three_questions()]);
    state.expect_key_releases();
    take_event(&mut state, release('x'), later);
    for _ in 0..2 {
        take_event(&mut state, press('1'), later);
        take_event(&mut state, enter(KeyEventKind::Press), later);
        take_event(&mut state, enter(KeyEventKind::Release), later);
    }
    take_event(&mut state, escape(), later);
    take_event(&mut state, escape(), later);
    assert_eq!(state.question_draft().unwrap().position(), (1, 3));
    for _ in 0..4 {
        assert_eq!(
            take_event(&mut state, enter(KeyEventKind::Press), later),
            None
        );
    }
    take_event(&mut state, enter(KeyEventKind::Release), later);
    assert_eq!(state.question_draft().unwrap().position(), (2, 3));
    assert_eq!(state.due_answer(after(later, 5_000)), None);
    assert_eq!(state.answer_of("1-1"), None);
}

#[test]
fn should_answer_nothing_when_a_grey_button_turns_active_while_its_key_repeats() {
    let (mut state, later) = with_key_releases(vec![prompt_with("1-1", JudgeState::Waiting)]);
    assert_eq!(take_event(&mut state, press('a'), later), None);
    assert_eq!(state.notice(), Some("Approve is grey and takes no press"));
    state.refresh(vec![prompt_with("1-1", JudgeState::NoJudge)], later);
    for millis in [30, 60, 90] {
        assert_eq!(
            take_event(&mut state, press('a'), after(later, millis)),
            None
        );
        assert_eq!(state.notice(), Some("Approve is grey and takes no press"));
    }
    take_event(&mut state, release('a'), after(later, 100));
    assert_eq!(state.due_answer(after(later, 5_000)), None);
    assert_eq!(state.answer_of("1-1"), None);
    assert!(holds_nothing(&mut state, after(later, 5_000)));
}

#[test]
fn should_take_a_press_of_a_held_key_as_a_repeat_after_any_time_while_releases_are_proven() {
    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, enter(KeyEventKind::Press), later);
    let repeated = after(later, 1_000);
    assert_eq!(
        take_event(&mut state, enter(KeyEventKind::Press), repeated),
        None
    );
    assert_eq!(state.notice(), None);
    take_event(
        &mut state,
        enter(KeyEventKind::Release),
        after(later, 1_100),
    );
    assert_eq!(
        state.due_answer(after(later, 1_100) + KEY_RELEASE_GRACE),
        Some(approved("1-1"))
    );
}

#[test]
fn should_move_the_selection_at_each_press_kind_repeat_of_j() {
    let (mut state, later) = with_key_releases(vec![push(), second(), third()]);
    for selected in ["1-2", "1-3"] {
        take_event(&mut state, press('j'), later);
        assert_eq!(
            state.selected().map(|listed| listed.id.as_str()),
            Some(selected)
        );
    }
}

#[test]
fn should_end_the_key_down_record_at_a_focus_loss() {
    let (mut state, later) = with_key_releases(vec![prompt_with("1-1", JudgeState::Waiting)]);
    take_event(&mut state, press('a'), later);
    take_event(&mut state, Event::FocusLost, after(later, 10));
    state.refresh(
        vec![prompt_with("1-1", JudgeState::NoJudge)],
        after(later, 20),
    );
    assert_eq!(take_event(&mut state, press('a'), after(later, 30)), None);
    take_event(&mut state, release('a'), after(later, 40));
    assert_eq!(state.due_answer(after(later, 90)), Some(approved("1-1")));
}

#[test]
fn should_end_the_key_down_record_0_7_seconds_after_the_last_press_without_releases() {
    let (mut state, later) = shown_state_with(vec![prompt_with("1-1", JudgeState::Waiting)]);
    take_event(&mut state, press('a'), later);
    state.refresh(vec![prompt_with("1-1", JudgeState::NoJudge)], later);
    assert_eq!(take_event(&mut state, press('a'), after(later, 600)), None);
    assert_eq!(state.notice(), Some(SAME_KEY_DOWN));
    assert!(holds_nothing(&mut state, after(later, 600)));
    assert_eq!(
        take_event(&mut state, press('a'), after(later, 1_300)),
        None
    );
    assert_eq!(state.notice(), None);
    let due = after(later, 1_300) + SAME_KEY_WINDOW;
    assert_eq!(state.due_answer(due), Some(approved("1-1")));
}

#[test]
fn should_clear_the_key_down_record_when_a_text_opens() {
    let (mut state, later) = with_key_releases(vec![prompt_with("1-1", JudgeState::Waiting)]);
    take_event(&mut state, press('a'), later);
    take_event(&mut state, press('m'), after(later, 10));
    assert_eq!(state.message(), Some(""));
    take_event(&mut state, escape(), after(later, 20));
    state.refresh(
        vec![prompt_with("1-1", JudgeState::NoJudge)],
        after(later, 30),
    );
    assert_eq!(take_event(&mut state, press('a'), after(later, 40)), None);
    assert_eq!(state.notice(), None);
    take_event(&mut state, release('a'), after(later, 50));
    assert_eq!(state.due_answer(after(later, 100)), Some(approved("1-1")));
}

#[test]
fn should_refuse_the_same_key_within_0_7_seconds_after_a_closed_message_and_after_a_cancel() {
    let (mut state, later) = shown_state_with(two_prompts());
    take_event(&mut state, press('m'), later);
    take_event(&mut state, press('a'), later);
    take_event(&mut state, escape(), after(later, 100));
    assert_eq!(state.kept_message(), Some("a"));
    assert_eq!(take_event(&mut state, press('a'), after(later, 300)), None);
    assert_eq!(state.notice(), Some(SAME_KEY_AGAIN));
    assert!(holds_nothing(&mut state, after(later, 300)));

    let (mut state, later) = with_flags(two_prompts());
    take_event(&mut state, press('a'), later);
    take_event(&mut state, Event::FocusLost, after(later, 100));
    assert_eq!(take_event(&mut state, press('a'), after(later, 300)), None);
    assert_eq!(state.notice(), Some(SAME_KEY_AGAIN));
    assert!(holds_nothing(&mut state, after(later, 300)));
    assert_eq!(state.due_answer(after(later, 5_000)), None);
    let tapped = after(later, 1_100);
    assert_eq!(state.press(Key::Character('a'), tapped), None);
    state.release(&Key::Character('a'), tapped);
    assert_eq!(
        state.due_answer(tapped + KEY_RELEASE_GRACE),
        Some(approved("1-1"))
    );
    assert_eq!(state.due_answer(tapped + Duration::from_secs(5)), None);
}
