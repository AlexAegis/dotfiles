mod key_events;
mod list_screen;

use approval_queue::{
    action::Action,
    action::Response as Answer,
    list_state::{KEY_RELEASE_GRACE, ListState},
    terminal_event::take_event,
};
use key_events::{
    ANSWER_CANCELLED, after, ctrl_c, enter, escape, press, release, repeat, two_prompts,
    with_key_releases,
};
use list_screen::{approved, push, question_prompt, shown_state_with};
use ratatui::crossterm::event::{Event, KeyEventKind};

fn answers_nothing_later(state: &mut ListState, at: std::time::Instant) -> bool {
    state.update_pressed_look(at);
    state.due_answer(after(at, 5_000)).is_none()
        && state.pressed_button().is_none()
        && state.answer_of("1-1").is_none()
        && state.answer_of("1-2").is_none()
}

#[test]
fn should_cancel_at_another_key_while_the_answer_key_is_down_and_let_that_key_act() {
    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, press('a'), later);
    assert_eq!(take_event(&mut state, press('j'), after(later, 100)), None);
    assert_eq!(state.notice(), Some(ANSWER_CANCELLED));
    assert_eq!(state.take_fired_answer(), None);
    assert_eq!(
        state.selected().map(|listed| listed.target.id()),
        Some("1-2")
    );
    take_event(&mut state, release('a'), after(later, 200));
    assert!(answers_nothing_later(&mut state, after(later, 200)));

    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, press('a'), later);
    assert_eq!(take_event(&mut state, press('x'), after(later, 100)), None);
    assert_eq!(state.notice(), Some(ANSWER_CANCELLED));
    assert_eq!(take_event(&mut state, press('x'), after(later, 200)), None);
    assert_eq!(state.notice(), Some("Key x has no function"));
}

#[test]
fn should_answer_nothing_at_d_while_a_is_down() {
    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, press('a'), later);
    assert_eq!(take_event(&mut state, press('d'), after(later, 100)), None);
    assert_eq!(state.notice(), Some(ANSWER_CANCELLED));
    assert_eq!(take_event(&mut state, press('d'), after(later, 130)), None);
    assert_eq!(state.notice(), Some(ANSWER_CANCELLED));
    assert_eq!(take_event(&mut state, repeat('d'), after(later, 160)), None);
    assert_eq!(state.notice(), Some(ANSWER_CANCELLED));
    take_event(&mut state, release('d'), after(later, 200));
    take_event(&mut state, release('a'), after(later, 300));
    assert!(answers_nothing_later(&mut state, after(later, 300)));
}

#[test]
fn should_only_cancel_at_escape_while_the_answer_key_is_down_also_in_a_question() {
    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, enter(KeyEventKind::Press), later);
    assert_eq!(take_event(&mut state, escape(), after(later, 100)), None);
    assert_eq!(state.notice(), Some(ANSWER_CANCELLED));
    take_event(&mut state, enter(KeyEventKind::Release), after(later, 200));
    assert!(answers_nothing_later(&mut state, after(later, 200)));

    let (mut state, later) = shown_state_with(vec![question_prompt()]);
    state.expect_key_releases();
    take_event(&mut state, release('x'), later);
    for event in [
        press('1'),
        enter(KeyEventKind::Press),
        enter(KeyEventKind::Release),
    ] {
        take_event(&mut state, event, later);
    }
    assert_eq!(state.question_draft().unwrap().position(), (2, 2));
    take_event(&mut state, press('d'), after(later, 100));
    assert_eq!(take_event(&mut state, escape(), after(later, 200)), None);
    assert_eq!(state.notice(), Some(ANSWER_CANCELLED));
    assert_eq!(state.question_draft().unwrap().position(), (2, 2));
    take_event(&mut state, release('d'), after(later, 300));
    assert!(answers_nothing_later(&mut state, after(later, 300)));
}

#[test]
fn should_cancel_at_a_focus_loss_while_the_answer_key_is_down() {
    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, press('a'), later);
    take_event(&mut state, Event::FocusLost, after(later, 100));
    assert_eq!(state.notice(), Some(ANSWER_CANCELLED));
    take_event(&mut state, release('a'), after(later, 200));
    assert!(answers_nothing_later(&mut state, after(later, 200)));
}

#[test]
fn should_quit_without_the_answer_at_ctrl_c_while_the_answer_key_is_down() {
    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, press('a'), later);
    assert_eq!(
        take_event(&mut state, ctrl_c(), after(later, 100)),
        Some(Action::Quit)
    );
    assert_eq!(state.take_fired_answer(), None);
    assert!(answers_nothing_later(&mut state, after(later, 100)));
}

#[test]
fn should_fire_the_answer_first_at_ctrl_c_after_the_release_and_while_no_release_is_proven() {
    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, press('a'), later);
    take_event(&mut state, release('a'), after(later, 100));
    let quit_at = after(later, 100) + KEY_RELEASE_GRACE / 2;
    assert_eq!(
        take_event(&mut state, ctrl_c(), quit_at),
        Some(Action::Quit)
    );
    assert_eq!(state.take_fired_answer(), Some(approved("1-1")));

    let (mut state, later) = shown_state_with(vec![push()]);
    take_event(&mut state, press('d'), later);
    assert_eq!(
        take_event(&mut state, ctrl_c(), after(later, 300)),
        Some(Action::Quit)
    );
    assert_eq!(
        state.take_fired_answer(),
        Some(Action::Answer {
            target: list_screen::push()
                .prompt(command_center_api::ReadStatus::Initial)
                .unwrap()
                .target,
            answer: Answer::Deny { message: None },
        })
    );
}
