mod effects_screen;
mod list_screen;

use std::time::{Duration, Instant, UNIX_EPOCH};

use approval_queue::{
    effects::{SHIMMER_LEVELS, SHIMMER_STEP_MILLIS, TITLE_WAVE_MILLIS},
    judge_state::JudgeState,
    list_state::ListState,
    listed_entry::ListedEntry,
};
use effects_screen::{
    NOW, backgrounds, buffer_at, foregrounds, noted_state, prompt_with, renote, rows,
};
use list_screen::{buffer_of, lines_of};
use ratatui::{buffer::Buffer, layout::Rect, style::Color};

const TITLE: &str = "Push one commit";
const ROW_TITLE: Rect = Rect::new(1, 2, 15, 1);

fn titled(title: &str, is_pending: bool) -> ListedEntry {
    let mut listed = prompt_with("1-1", JudgeState::NoJudge);
    listed.entry.title = Some(title.to_owned());
    listed.entry.title_pending = is_pending;
    listed
}

fn pane_title(buffer: &Buffer) -> Rect {
    let lines = lines_of(buffer);
    let y = lines
        .iter()
        .position(|line| line.contains(&format!("││{TITLE}")))
        .unwrap();
    Rect::new(45, u16::try_from(y).unwrap(), 15, 1)
}

fn pending() -> ListState {
    noted_state(vec![titled(TITLE, true)])
}

#[test]
fn should_move_the_brightness_over_a_pending_title_in_the_row_and_the_pane() {
    let state = pending();
    let first = buffer_at(&state, 0);
    assert_eq!(rows(&first, ROW_TITLE), [TITLE]);
    let pane = pane_title(&first);
    for area in [ROW_TITLE, pane] {
        let colors = foregrounds(&first, area);
        assert!(
            colors[0].iter().all(|color| SHIMMER_LEVELS.contains(color)),
            "{colors:?}"
        );
    }
    let (white, grey, dark) = (Color::White, Color::Gray, Color::DarkGray);
    assert_eq!(
        foregrounds(&first, ROW_TITLE),
        [vec![
            grey, grey, dark, white, white, grey, dark, grey, grey, dark, grey, white, grey, grey,
            grey,
        ]]
    );
    let next = buffer_at(&state, SHIMMER_STEP_MILLIS);
    assert_ne!(
        foregrounds(&next, ROW_TITLE),
        foregrounds(&first, ROW_TITLE)
    );
}

#[test]
fn should_draw_a_settled_title_in_its_own_colors() {
    let state = noted_state(vec![titled(TITLE, false)]);
    let buffer = buffer_at(&state, 0);
    assert_eq!(foregrounds(&buffer, ROW_TITLE), [vec![Color::Reset; 15]]);
    assert_eq!(
        foregrounds(&buffer, pane_title(&buffer)),
        [vec![Color::Reset; 15]]
    );
}

#[test]
fn should_pop_a_new_title_in_with_a_wave_of_brightness_that_settles() {
    let mut state = noted_state(vec![titled("Bash git push", true)]);
    renote(&mut state, vec![titled(TITLE, false)], 0);
    let start = buffer_at(&state, 0);
    assert_eq!(rows(&start, ROW_TITLE), ["P              "]);
    assert_eq!(backgrounds(&start, ROW_TITLE)[0][0], Color::White);
    let halfway = buffer_at(&state, TITLE_WAVE_MILLIS / 2);
    assert_eq!(rows(&halfway, ROW_TITLE), ["Push one c     "]);
    let (white, grey, reset) = (Color::White, Color::Gray, Color::Reset);
    assert_eq!(
        backgrounds(&halfway, ROW_TITLE),
        [vec![
            reset, reset, reset, reset, reset, grey, grey, white, white, white, reset, reset,
            reset, reset, reset,
        ]]
    );
    let settled = buffer_at(&state, TITLE_WAVE_MILLIS);
    assert_eq!(rows(&settled, ROW_TITLE), [TITLE]);
    assert_eq!(foregrounds(&settled, ROW_TITLE), [vec![Color::Reset; 15]]);
    state.note_effects(NOW + TITLE_WAVE_MILLIS - 1);
    assert!(state.animates());
    let now = UNIX_EPOCH + Duration::from_millis(NOW + TITLE_WAVE_MILLIS);
    let (_, drawn_pane) = buffer_of(&state, 110, 24, now);
    state.show_drawn_pane(drawn_pane, Instant::now());
    state.note_effects(NOW + TITLE_WAVE_MILLIS);
    assert!(!state.animates());
}
