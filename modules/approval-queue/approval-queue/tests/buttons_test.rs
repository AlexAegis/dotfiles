mod list_screen;

use std::time::{Duration, Instant, UNIX_EPOCH};

use approval_queue::{
    button_effects::BUTTON_FLASH_MILLIS,
    buttons::AnswerButton,
    key::Key,
    list_state::{ListState, SAME_KEY_WINDOW},
};
use list_screen::{
    assert_shows, buffer_of, colors_of, drawn_at_size, drawn_at_width, push, shown_state_with,
};
use ratatui::{
    buffer::Buffer,
    style::{Color, Modifier},
};

const LEGEND: &str = " a  Approve    d  Decline    m  Message";
const BUTTON_TOP: u16 = 18;
const BUTTON_BOTTOM: u16 = 20;
const APPROVE_LEFT: u16 = 56;
const DECLINE_LEFT: u16 = 68;
const BUTTON_WIDTH: u16 = 11;

fn bottom_of_the_pane(state: &ListState) -> Vec<String> {
    let lines = drawn_at_width(state, 5, 80).0;
    lines[18..=21].to_vec()
}

fn with_focus_on_decline() -> (ListState, Instant) {
    let (mut state, later) = shown_state_with(vec![push()]);
    state.press(Key::Tab, later);
    state.press(Key::Right, later);
    (state, later + Duration::from_secs(1))
}

fn buffer_at_80_columns(state: &ListState) -> Buffer {
    buffer_of(state, 80, 24, UNIX_EPOCH).0
}

fn looks_of(buffer: &Buffer, cells: impl Iterator<Item = (u16, u16)>) -> Vec<(Color, Color)> {
    let mut looks: Vec<(Color, Color)> = cells
        .map(|cell| (buffer[cell].fg, buffer[cell].bg))
        .collect();
    looks.dedup();
    looks
}

fn edges_of(buffer: &Buffer, left: u16) -> [Vec<(Color, Color)>; 4] {
    let right = left + BUTTON_WIDTH - 1;
    [
        looks_of(buffer, (left..right).map(|x| (x, BUTTON_TOP))),
        looks_of(buffer, (BUTTON_TOP..BUTTON_BOTTOM).map(|y| (left, y))),
        looks_of(buffer, (left..=right).map(|x| (x, BUTTON_BOTTOM))),
        looks_of(buffer, (BUTTON_TOP..=BUTTON_BOTTOM).map(|y| (right, y))),
    ]
}

fn label_of(buffer: &Buffer, left: u16) -> (String, Vec<(Color, Color)>) {
    let cells = || (left + 1..left + BUTTON_WIDTH - 1).map(|x| (x, BUTTON_TOP + 1));
    let symbols = cells().map(|cell| buffer[cell].symbol()).collect();
    (symbols, looks_of(buffer, cells()))
}

#[test]
fn should_draw_approve_and_decline_in_the_lower_right_corner_of_the_pane_beside_the_m_key() {
    let (mut state, later) = shown_state_with(vec![push()]);
    state.press(Key::Tab, later);
    assert_eq!(
        bottom_of_the_pane(&state),
        [
            "│                                                       ┌─────────┐ ┌─────────┐│",
            "│ m  Message                                            │ Approve │ │ Decline ││",
            "│                                                       └─────────┘ └─────────┘│",
            "└──────────────────────────────────────────────────────────────────────────────┘",
        ]
    );
    assert!(
        !drawn_at_width(&state, 5, 80)
            .0
            .iter()
            .any(|line| line.contains(LEGEND))
    );
}

#[test]
fn should_draw_approve_green_and_decline_red() {
    let (state, _) = shown_state_with(vec![push()]);
    assert_eq!(colors_of(&state, "Approve"), [(Color::Black, Color::Green)]);
    assert_eq!(colors_of(&state, "Decline"), [(Color::White, Color::Red)]);
}

#[test]
fn should_draw_a_raised_button_with_light_upper_and_left_edges_and_dark_lower_and_right_edges() {
    let (state, _) = shown_state_with(vec![push()]);
    let buffer = buffer_at_80_columns(&state);
    let light = |background| vec![(Color::White, background)];
    let dark = |background| vec![(Color::Black, background)];
    for (left, background) in [(APPROVE_LEFT, Color::Green), (DECLINE_LEFT, Color::Red)] {
        assert_eq!(
            edges_of(&buffer, left),
            [
                light(background),
                light(background),
                dark(background),
                dark(background),
            ],
            "{left}"
        );
    }
    assert_eq!(
        label_of(&buffer, APPROVE_LEFT),
        (" Approve ".to_owned(), vec![(Color::Black, Color::Green)])
    );
    assert!(
        buffer[(APPROVE_LEFT + 2, BUTTON_TOP + 1)]
            .modifier
            .contains(Modifier::UNDERLINED)
    );
}

#[test]
fn should_mark_the_focused_button_with_a_moving_border() {
    let (mut state, later) = shown_state_with(vec![push()]);
    assert_eq!(
        bottom_of_the_pane(&state)[..3],
        [
            "│                                                       ┏━────────┐ ┌─────────┐│",
            "│ m  Message                                            ┃ Approve │ │ Decline ││",
            "│                                                       ┗─────────┘ └─────────┘│",
        ]
    );
    state.press(Key::Right, later);
    assert_eq!(
        bottom_of_the_pane(&state)[1],
        "│ m  Message                                            │ Approve │ ┃ Decline ││"
    );
    state.press(Key::Tab, later);
    assert!(
        !drawn_at_width(&state, 5, 80)
            .0
            .iter()
            .any(|line| line.contains('┃'))
    );
}

#[test]
fn should_sink_a_pressed_button_with_its_label_one_cell_right_until_its_answer_fires() {
    let (mut state, now) = with_focus_on_decline();
    assert_eq!(state.press(Key::Enter, now), None);
    assert_eq!(
        bottom_of_the_pane(&state),
        [
            "│                                                       ┌─────────┐ ┏━────────┐│",
            "│ m  Message                                            │ Approve │ ┃  Decline││",
            "│                                                       └─────────┘ ┗─────────┘│",
            "└──────────────────────────────────────────────────────────────────────────────┘",
        ]
    );
    let buffer = buffer_at_80_columns(&state);
    let light = vec![(Color::White, Color::Red)];
    let dark = vec![(Color::Black, Color::Red)];
    assert_eq!(
        edges_of(&buffer, DECLINE_LEFT),
        [dark.clone(), dark, light.clone(), light]
    );
    assert_eq!(
        label_of(&buffer, DECLINE_LEFT),
        (
            "  Decline".to_owned(),
            vec![(Color::White, Color::LightRed)]
        )
    );
    assert_eq!(
        colors_of(&state, "Decline"),
        [(Color::White, Color::LightRed)]
    );
    let due = now + SAME_KEY_WINDOW;
    assert_eq!(
        state.due_answer(due.checked_sub(Duration::from_millis(1)).unwrap()),
        None
    );
    state.update_pressed_look(due);
    assert_eq!(state.pressed_button(), Some(AnswerButton::Decline));
    assert!(state.due_answer(due).is_some());
    assert_eq!(state.pressed_button(), None);
    state.update_pressed_look(due + Duration::from_millis(BUTTON_FLASH_MILLIS));
    let buffer = buffer_at_80_columns(&state);
    assert_eq!(
        label_of(&buffer, DECLINE_LEFT),
        (" Decline ".to_owned(), vec![(Color::White, Color::Red)])
    );
    assert_eq!(
        edges_of(&buffer, DECLINE_LEFT)[0],
        [(Color::White, Color::Red)]
    );
}

#[test]
fn should_show_the_press_of_a_key_on_its_button_without_a_move_of_the_focus() {
    let (mut state, later) = shown_state_with(vec![push()]);
    state.press(Key::Right, later);
    assert_eq!(state.press(Key::Character('a'), later), None);
    assert_eq!(
        bottom_of_the_pane(&state)[1],
        "│ m  Message                                            │  Approve│ ┃ Decline ││"
    );
    assert_eq!(
        colors_of(&state, "Approve"),
        [(Color::Black, Color::LightGreen)]
    );
    assert_eq!(state.focused_button(), Some(AnswerButton::Decline));
}

#[test]
fn should_show_no_pressed_look_for_a_press_on_a_prompt_with_its_answer() {
    let (mut state, later) = shown_state_with(vec![push()]);
    state.press(Key::Tab, later);
    state.press(Key::Character('a'), later);
    assert!(state.due_answer(later + SAME_KEY_WINDOW).is_some());
    let again = later + Duration::from_secs(1);
    state.update_pressed_look(again);
    assert_eq!(state.press(Key::Character('a'), again), None);
    assert_eq!(state.notice(), Some("The prompt has its answer"));
    assert_eq!(state.pressed_button(), None);
    assert_shows(
        &drawn_at_width(&state, 5, 80).0,
        "│ m  Message                                            │ Approve │ │ Decline ││",
    );
}

#[test]
fn should_show_the_keys_in_one_line_in_a_pane_too_small_for_the_buttons() {
    let (state, _) = shown_state_with(vec![push()]);
    for (width, height) in [(80, 16), (24, 24)] {
        let lines = drawn_at_size(&state, width, height);
        assert!(
            lines
                .iter()
                .any(|line| line.contains(LEGEND) || line.contains(" a  Approve")),
            "{width}x{height}:\n{}",
            lines.join("\n")
        );
        assert!(!lines.iter().any(|line| line.contains("│ Approve │")));
        assert!(!buffer_of(&state, width, height, UNIX_EPOCH).1.shows_buttons);
    }
    for (width, height) in [(80, 17), (25, 24)] {
        assert_shows(
            &drawn_at_size(&state, width, height),
            "│ Approve │ │ Decline │",
        );
        assert!(buffer_of(&state, width, height, UNIX_EPOCH).1.shows_buttons);
    }
}
