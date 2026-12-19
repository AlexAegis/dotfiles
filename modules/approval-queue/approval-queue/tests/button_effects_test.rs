mod effects_screen;
mod key_taps;
mod list_screen;

use std::time::{Duration, Instant, UNIX_EPOCH};

use approval_queue::{
    action::Action,
    action::Response as Answer,
    button_effects::{
        BUTTON_FLASH_MILLIS, MOVING_BORDER_LENGTH, MOVING_BORDER_STEP_MILLIS, moving_border,
        ring_of,
    },
    judge_lines::Verdict,
    key::Key,
    list_state::{KEY_RELEASE_GRACE, ListState},
};
use effects_screen::{in_review, judged, noted_state, prompt_with, renote, rows};
use key_taps::answer_without_release;
use list_screen::{buffer_of, push, shown_state_with};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Color,
    widgets::{Block, Widget},
};

const APPROVE: Rect = Rect::new(56, 18, 11, 3);

fn drawn_at(state: &ListState, millis: u64) -> Buffer {
    buffer_of(state, 80, 24, UNIX_EPOCH + Duration::from_millis(millis)).0
}

#[test]
fn should_walk_the_ring_of_a_border_clockwise_from_the_upper_left_corner() {
    let ring = ring_of(Rect::new(0, 0, 4, 3));
    let expected: Vec<Position> = [
        (0, 0),
        (1, 0),
        (2, 0),
        (3, 0),
        (3, 1),
        (3, 2),
        (2, 2),
        (1, 2),
        (0, 2),
        (0, 1),
    ]
    .into_iter()
    .map(|(x, y)| Position::new(x, y))
    .collect();
    assert_eq!(ring, expected);
    assert_eq!(ring_of(Rect::new(0, 0, 11, 3)).len(), 24);
    assert_eq!(ring_of(Rect::new(0, 0, 1, 3)), Vec::<Position>::new());
}

#[test]
fn should_move_a_thick_part_of_the_border_one_cell_each_step() {
    let area = Rect::new(0, 0, 6, 3);
    let drawn = |now| {
        let mut buffer = Buffer::empty(area);
        Block::bordered().render(area, &mut buffer);
        moving_border(&mut buffer, area, now);
        rows(&buffer, area)
    };
    assert_eq!(drawn(0), ["┏━━━─┐", "│    │", "└────┘"]);
    assert_eq!(
        drawn(MOVING_BORDER_STEP_MILLIS - 1),
        ["┏━━━─┐", "│    │", "└────┘"]
    );
    assert_eq!(
        drawn(MOVING_BORDER_STEP_MILLIS * 3),
        ["┌──━━┓", "│    ┃", "└────┘"]
    );
    assert_eq!(drawn(MOVING_BORDER_STEP_MILLIS * 14), drawn(0));
    let heavy = drawn(MOVING_BORDER_STEP_MILLIS * 7)
        .concat()
        .chars()
        .filter(|symbol| "┏━┓┃┛┗".contains(*symbol))
        .count();
    assert_eq!(heavy, MOVING_BORDER_LENGTH);
}

#[test]
fn should_move_the_border_only_of_the_focused_button() {
    let (mut state, later) = shown_state_with(vec![push()]);
    state.press(Key::Tab, later);
    let unfocused = rows(&drawn_at(&state, 0), APPROVE);
    assert_eq!(unfocused[0], "┌─────────┐");
    state.press(Key::Tab, later);
    let first = rows(&drawn_at(&state, 0), APPROVE);
    let next = rows(&drawn_at(&state, MOVING_BORDER_STEP_MILLIS), APPROVE);
    assert_eq!(first[0], "┏━━━──────┐");
    assert_eq!(next[0], "┌━━━━─────┐");
}

#[test]
fn should_flash_the_face_of_a_pressed_button_when_its_answer_fires() {
    let (mut state, later) = shown_state_with(vec![push()]);
    assert_eq!(state.press(Key::Character('a'), later), None);
    let face = Rect::new(57, 19, 9, 1);
    let face_colors = |state: &ListState| {
        let buffer = drawn_at(state, 0);
        (face.x..face.right())
            .map(|x| buffer[(x, face.y)].bg)
            .collect::<Vec<Color>>()
    };
    assert_eq!(face_colors(&state), [Color::LightGreen; 9]);
    state.release(&Key::Character('a'), later);
    let fired = later + KEY_RELEASE_GRACE;
    state.update_pressed_look(fired);
    assert_eq!(face_colors(&state), [Color::LightGreen; 9]);
    assert!(state.due_answer(fired).is_some());
    state.update_pressed_look(fired);
    let flash = face_colors(&state);
    assert!(
        flash.iter().all(|color| matches!(color, Color::Rgb(..))),
        "{flash:?}"
    );
    state.update_pressed_look(fired + Duration::from_millis(BUTTON_FLASH_MILLIS / 2));
    let fading = face_colors(&state);
    assert_ne!(fading, flash);
    state.update_pressed_look(fired + Duration::from_millis(BUTTON_FLASH_MILLIS));
    assert_eq!(face_colors(&state), [Color::Green; 9]);
}

#[test]
fn should_answer_and_refuse_the_same_keys_while_the_effects_run() {
    let pressed_at = Instant::now() + Duration::from_secs(5);
    let mut judged_state = noted_state(vec![prompt_with("1-1", in_review(0))]);
    renote(
        &mut judged_state,
        vec![prompt_with("1-1", judged(Verdict::Capped))],
        0,
    );
    let action = answer_without_release(&mut judged_state, Key::Character('d'), pressed_at);
    assert_eq!(
        action,
        Some(Action::Answer {
            target: judged_state.selected().unwrap().target.clone(),
            answer: Answer::Deny { message: None },
        })
    );
    let mut reviewed = noted_state(vec![prompt_with("1-1", in_review(0))]);
    renote(&mut reviewed, vec![prompt_with("1-1", in_review(1))], 0);
    assert_eq!(reviewed.press(Key::Character('a'), pressed_at), None);
    assert_eq!(
        reviewed.notice(),
        Some("Approve is grey and takes no press")
    );
}
