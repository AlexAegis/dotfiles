mod effects_screen;
mod list_screen;

use std::time::{Duration, UNIX_EPOCH};

use approval_queue::{
    command_center_page::CommandCenterPage,
    command_center_view::draw,
    float_ins::{FLOAT_IN_BACKGROUND, FLOAT_IN_LANDING_MILLIS, FLOAT_IN_SLIDE_MILLIS},
    judge_lines::Verdict,
    list_state::ListState,
};
use effects_screen::{NOW, in_review, judged, noted_state, prompt_with, renote};
use list_screen::{buffer_of, lines_of, push, state_with};
use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::{Buffer, Cell},
    style::Modifier,
};

const DURING_SLIDE: u64 = FLOAT_IN_SLIDE_MILLIS / 2;
const LANDED: u64 = FLOAT_IN_SLIDE_MILLIS + FLOAT_IN_LANDING_MILLIS;

fn window_at(state: &ListState, width: u16, height: u16, after: u64) -> Buffer {
    let millis = NOW + after;
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| {
            draw(
                frame,
                CommandCenterPage::Queue,
                state,
                UNIX_EPOCH + Duration::from_millis(millis),
                millis,
            );
        })
        .unwrap();
    terminal.backend().buffer().clone()
}

fn page_at(state: &ListState, width: u16, height: u16, after: u64) -> Buffer {
    buffer_of(
        state,
        width,
        height,
        UNIX_EPOCH + Duration::from_millis(NOW + after),
    )
    .0
}

fn row_of(buffer: &Buffer, y: u16) -> Vec<Cell> {
    (0..buffer.area.width)
        .map(|x| buffer[(x, y)].clone())
        .collect()
}

fn state_with_float_ins(verdicts: &[Verdict]) -> ListState {
    let ids: Vec<String> = (1..=verdicts.len()).map(|n| format!("1-{n}")).collect();
    let mut state = noted_state(ids.iter().map(|id| prompt_with(id, in_review(0))).collect());
    let judged_prompts = ids
        .iter()
        .zip(verdicts)
        .map(|(id, verdict)| prompt_with(id, judged(*verdict)))
        .collect();
    renote(&mut state, judged_prompts, 0);
    state
}

#[test]
fn should_draw_the_tab_bar_in_the_first_row_with_the_label_of_the_queue_reversed() {
    let (state, _) = state_with(vec![push()]);
    let window = window_at(&state, 110, 24, 0);
    assert_eq!(lines_of(&window)[0], " Queue");
    let reversed: Vec<u16> = (0..110)
        .filter(|x| window[(*x, 0)].modifier.contains(Modifier::REVERSED))
        .collect();
    assert_eq!(reversed, [1, 2, 3, 4, 5]);
}

#[test]
fn should_draw_the_page_below_the_tab_bar_as_it_draws_in_an_area_of_that_size() {
    let state = state_with_float_ins(&[Verdict::Capped, Verdict::Dangerous]);
    for (width, height) in [(110, 24), (50, 24), (20, 10)] {
        let window = window_at(&state, width, height, LANDED);
        let page = page_at(&state, width, height - 1, LANDED);
        for y in 0..height - 1 {
            assert!(
                row_of(&window, y + 1) == row_of(&page, y),
                "{width} x {height}: row {} of the window is not row {y} of the page:\n{:?}\n{:?}",
                y + 1,
                lines_of(&window),
                lines_of(&page)
            );
        }
    }
}

#[test]
fn should_draw_each_size_up_to_110_by_12_with_a_small_and_a_large_float_in_without_a_panic() {
    let state = state_with_float_ins(&[Verdict::Capped, Verdict::Dangerous]);
    for width in 0..=110 {
        for height in 0..=12 {
            for after in [DURING_SLIDE, LANDED] {
                window_at(&state, width, height, after);
            }
        }
    }
}

#[test]
fn should_start_a_sliding_float_in_in_row_1_and_leave_the_tab_bar_as_drawn_without_it() {
    let sliding = window_at(
        &state_with_float_ins(&[Verdict::Dangerous]),
        110,
        24,
        FLOAT_IN_SLIDE_MILLIS - 1,
    );
    let without = window_at(
        &noted_state(vec![prompt_with("1-1", judged(Verdict::Dangerous))]),
        110,
        24,
        FLOAT_IN_SLIDE_MILLIS - 1,
    );
    assert_eq!(row_of(&sliding, 0), row_of(&without, 0));
    let has_float_in_background =
        |buffer: &Buffer| (44..65).any(|x| buffer[(x, 1)].bg == FLOAT_IN_BACKGROUND);
    assert!(has_float_in_background(&sliding));
    assert!(!has_float_in_background(&without));
}
