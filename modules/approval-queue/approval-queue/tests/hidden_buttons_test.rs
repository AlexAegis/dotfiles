mod key_taps;
mod list_screen;

use std::time::{Duration, UNIX_EPOCH};

use approval_queue::{
    action::Response as Answer,
    buttons::AnswerButton,
    judge_state::{JudgeState, Judgment},
    key::Key,
    list_state::SAME_KEY_WINDOW,
};
use list_screen::{buffer_of, push, shown_at_size, shown_state_with, state_with};
use ratatui::{
    buffer::Buffer,
    style::{Color, Modifier},
};

#[test]
fn should_answer_nothing_with_enter_after_the_buttons_left_the_pane() {
    let (mut state, later) = shown_state_with(vec![push()]);
    state.press(Key::Right, later);
    assert_eq!(state.focused_button(), Some(AnswerButton::Decline));
    shown_at_size(&mut state, 80, 16);
    assert_eq!(state.focused_button(), None);
    assert_eq!(
        state.press(Key::Enter, later + Duration::from_secs(1)),
        None
    );
    assert_eq!(state.notice(), Some("Key Enter has no function"));
    assert_eq!(state.answer_of("1-1"), None);
    assert_eq!(state.focused_button(), None);
}

#[test]
fn should_name_the_focus_keys_while_the_pane_shows_no_buttons() {
    let (mut state, later) = shown_state_with(vec![push()]);
    state.press(Key::Right, later);
    shown_at_size(&mut state, 80, 16);
    for (key, name) in [
        (Key::Tab, "Tab"),
        (Key::BackTab, "BackTab"),
        (Key::Left, "Left"),
        (Key::Right, "Right"),
    ] {
        assert_eq!(state.press(key, later), None);
        assert_eq!(
            state.notice(),
            Some(format!("Key {name} has no function").as_str())
        );
        assert_eq!(state.focused_button(), None);
    }
}

#[test]
fn should_keep_the_focus_on_the_list_when_the_buttons_come_back() {
    let (mut state, later) = shown_state_with(vec![push()]);
    state.press(Key::Right, later);
    shown_at_size(&mut state, 80, 16);
    shown_at_size(&mut state, 80, 24);
    assert_eq!(state.focused_button(), None);
    state.press(Key::Tab, later);
    assert_eq!(state.focused_button(), Some(AnswerButton::Decline));
}

#[test]
fn should_take_no_focus_key_and_no_enter_before_the_first_draw() {
    let (mut state, later) = state_with(vec![push()]);
    assert_eq!(state.press(Key::Right, later), None);
    assert_eq!(state.notice(), Some("Key Right has no function"));
    assert_eq!(state.focused_button(), Some(AnswerButton::Approve));
    assert_eq!(
        state.press(Key::Enter, later + Duration::from_secs(1)),
        None
    );
    assert_eq!(state.notice(), Some("Key Enter has no function"));
    assert_eq!(state.answer_of("1-1"), None);
}

#[test]
fn should_answer_with_a_before_the_first_draw_without_a_pressed_look() {
    let (mut state, later) = state_with(vec![push()]);
    assert_eq!(state.press(Key::Character('a'), later), None);
    assert_eq!(state.pressed_button(), None);
    assert!(state.due_answer(later + SAME_KEY_WINDOW).is_some());
    assert_eq!(state.answer_of("1-1"), Some(&Answer::ALLOW));
    assert_eq!(state.pressed_button(), None);
}

#[test]
fn should_move_the_focus_back_to_the_list_when_a_kept_message_takes_the_room_of_the_buttons() {
    let (mut state, later) = state_with(vec![push()]);
    shown_at_size(&mut state, 80, 17);
    state.press(Key::Right, later);
    assert_eq!(state.focused_button(), Some(AnswerButton::Decline));
    state.press(Key::Character('m'), later);
    state.press(Key::Character('x'), later);
    state.press(Key::Enter, later);
    shown_at_size(&mut state, 80, 17);
    assert_eq!(state.focused_button(), None);
    assert_eq!(
        state.press(Key::Enter, later + Duration::from_secs(1)),
        None
    );
    assert_eq!(state.answer_of("1-1"), None);
}

fn cell_of_legend_key(buffer: &Buffer, legend: &str, key: &str) -> (Color, Color, Modifier) {
    for y in 0..buffer.area.height {
        let line: String = (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect();
        if let Some(start) = line.find(legend) {
            let byte = start + legend.find(&format!(" {key} ")).unwrap() + 1;
            let x = u16::try_from(line[..byte].chars().count()).unwrap();
            let cell = &buffer[(x, y)];
            return (cell.fg, cell.bg, cell.modifier);
        }
    }
    panic!("{legend:?} is not on the screen");
}

#[test]
fn should_show_the_keys_of_grey_buttons_grey_in_the_line_of_keys_and_name_them_at_a_press() {
    let mut listed = push();
    listed.entry.judge = Some(Judgment {
        state: JudgeState::InReview {
            judging: true,
            messages: 0,
        },
        at: 0,
    });
    let (mut state, later) = state_with(vec![listed]);
    shown_at_size(&mut state, 80, 16);
    let (buffer, drawn) = buffer_of(&state, 80, 16, UNIX_EPOCH);
    assert!(!drawn.shows_buttons);
    let legend = " a  Approve    d  Decline    m  Message";
    for key in ["a", "d"] {
        let (foreground, background, modifier) = cell_of_legend_key(&buffer, legend, key);
        assert_eq!(
            (foreground, background),
            (Color::DarkGray, Color::Gray),
            "{key}"
        );
        assert!(!modifier.contains(Modifier::REVERSED), "{key}");
    }
    let (_, _, modifier) = cell_of_legend_key(&buffer, legend, "m");
    assert!(modifier.contains(Modifier::REVERSED));
    assert_eq!(state.press(Key::Character('a'), later), None);
    assert_eq!(state.notice(), Some("Approve is grey and takes no press"));
    assert_eq!(
        state.press(Key::Character('d'), later + Duration::from_secs(2)),
        None
    );
    assert_eq!(state.notice(), Some("Decline is grey and takes no press"));
    assert_eq!(state.answer_of("1-1"), None);
}

#[test]
fn should_grey_both_key_hints_after_the_owner_answers_without_a_judgment() {
    for host in ["opencode", "claude-code"] {
        let mut listed = push();
        listed.entry.host = host.into();
        let (mut state, later) = state_with(vec![listed]);
        shown_at_size(&mut state, 80, 16);
        assert!(key_taps::answer_without_release(&mut state, Key::Character('d'), later).is_some());
        let (buffer, drawn) = buffer_of(&state, 80, 16, UNIX_EPOCH);
        assert!(!drawn.shows_buttons);
        for key in ["a", "d"] {
            let (_, background, modifier) =
                cell_of_legend_key(&buffer, " a  Approve    d  Decline    m  Message", key);
            assert_eq!(background, Color::Gray, "{host} {key}");
            assert!(!modifier.contains(Modifier::REVERSED), "{host} {key}");
        }
    }
}

#[test]
fn should_show_the_keys_of_active_buttons_reversed_in_the_line_of_keys() {
    let (state, _) = state_with(vec![push()]);
    let (buffer, _) = buffer_of(&state, 80, 16, UNIX_EPOCH);
    for key in ["a", "d", "m"] {
        let (_, _, modifier) =
            cell_of_legend_key(&buffer, " a  Approve    d  Decline    m  Message", key);
        assert!(modifier.contains(Modifier::REVERSED), "{key}");
    }
}
