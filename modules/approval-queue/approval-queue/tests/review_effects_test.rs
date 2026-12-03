mod effects_screen;
mod list_screen;

use std::time::{Duration, Instant, UNIX_EPOCH};

use approval_queue::{
    effects::{BOUNCE_MILLIS, BOUNCE_PERIOD_MILLIS, FLASH_MILLIS, STRIPE_STEP_MILLIS},
    judge_state::JudgeState,
    list_state::ListState,
};
use effects_screen::{
    NOW, backgrounds, buffer_at, foregrounds, in_review, noted_state, prompt_with, renote, rows,
};
use list_screen::{buffer_of, lines_of};
use ratatui::{
    layout::Rect,
    style::Color::{self, Blue as D, LightBlue as L},
};

const ROW_MARK: Rect = Rect::new(32, 2, 11, 1);
const PANE_MARK: Rect = Rect::new(98, 0, 11, 1);

fn reviewed() -> ListState {
    noted_state(vec![prompt_with("1-1", in_review(0))])
}

#[test]
fn should_draw_white_text_on_slanted_blue_stripes_that_move_one_cell_each_step() {
    let state = reviewed();
    let first = buffer_at(&state, 0);
    assert_eq!(rows(&first, ROW_MARK), [" in review "]);
    assert_eq!(
        backgrounds(&first, ROW_MARK),
        [vec![L, L, D, D, L, L, D, D, L, L, D]]
    );
    assert_eq!(foregrounds(&first, ROW_MARK), [vec![Color::White; 11]]);
    let below = Rect { y: 3, ..ROW_MARK };
    let slanted = backgrounds(&first, PANE_MARK);
    assert_eq!(slanted, [vec![L, L, D, D, L, L, D, D, L, L, D]]);
    assert_ne!(backgrounds(&first, below), backgrounds(&first, ROW_MARK));
    let step = buffer_at(&state, STRIPE_STEP_MILLIS);
    assert_eq!(
        backgrounds(&step, ROW_MARK),
        [vec![L, D, D, L, L, D, D, L, L, D, D]]
    );
}

#[test]
fn should_bounce_one_or_two_letters_one_line_up_for_a_moment_of_each_period() {
    let state = reviewed();
    let area = Rect {
        y: 1,
        height: 2,
        ..ROW_MARK
    };
    for at in [
        0,
        BOUNCE_PERIOD_MILLIS - 1,
        BOUNCE_PERIOD_MILLIS + BOUNCE_MILLIS,
    ] {
        assert_eq!(rows(&buffer_at(&state, at), area)[1], " in review ", "{at}");
    }
    let bounced = rows(&buffer_at(&state, BOUNCE_PERIOD_MILLIS), area);
    assert_eq!(bounced, [" i      e4s", "  n revi w "]);
    let next = rows(&buffer_at(&state, 2 * BOUNCE_PERIOD_MILLIS + 50), area);
    assert_eq!(next, ["         ws", " in revie O"]);
}

#[test]
fn should_keep_the_letters_of_the_mark_of_the_pane_inside_the_pane_in_the_stacked_layout() {
    let state = reviewed();
    let lines_after = |after: u64| {
        let now = UNIX_EPOCH + Duration::from_millis(NOW + after);
        lines_of(&buffer_of(&state, 80, 30, now).0)
    };
    let calm = lines_after(BOUNCE_PERIOD_MILLIS + BOUNCE_MILLIS);
    let pane_top = calm
        .iter()
        .rposition(|line| line.starts_with('┌') && line.contains("in review"))
        .unwrap();
    assert!(pane_top > 0);
    for cycle in 1..=20 {
        let bounced = lines_after(cycle * BOUNCE_PERIOD_MILLIS + 50);
        assert_eq!(bounced[pane_top - 1], calm[pane_top - 1], "cycle {cycle}");
    }
}

#[test]
fn should_pop_a_small_bubble_at_one_end_of_the_mark() {
    let state = reviewed();
    for (at, row) in [
        (899, " in review "),
        (900, "oin review "),
        (1_050, "Oin review "),
        (1_200, "*in review "),
        (1_350, " in review "),
        (2_900, " in reviewo"),
    ] {
        assert_eq!(rows(&buffer_at(&state, at), ROW_MARK), [row], "{at}");
    }
}

#[test]
fn should_flash_the_mark_at_each_message_of_the_conversation() {
    let mut state = reviewed();
    renote(&mut state, vec![prompt_with("1-1", in_review(1))], 500);
    let flash = foregrounds(&buffer_at(&state, 500), ROW_MARK);
    assert!(
        flash[0].iter().all(|color| matches!(color, Color::Rgb(..))),
        "{flash:?}"
    );
    let after = foregrounds(&buffer_at(&state, 500 + FLASH_MILLIS), ROW_MARK);
    assert_eq!(after, [vec![Color::White; 11]]);
    renote(&mut state, vec![prompt_with("1-1", in_review(1))], 1_000);
    assert_eq!(
        foregrounds(&buffer_at(&state, 1_000), ROW_MARK),
        [vec![Color::White; 11]]
    );
}

#[test]
fn should_show_a_prompt_that_waits_for_a_judge_without_motion() {
    let waiting = JudgeState::InReview {
        judging: false,
        messages: 0,
    };
    let state = noted_state(vec![prompt_with("1-1", waiting)]);
    let mark = Rect {
        x: 22,
        width: 21,
        ..ROW_MARK
    };
    for at in [0, STRIPE_STEP_MILLIS, BOUNCE_PERIOD_MILLIS, 900] {
        let buffer = buffer_at(&state, at);
        assert_eq!(rows(&buffer, mark), [" waiting for a judge "]);
        assert_eq!(backgrounds(&buffer, mark), [vec![Color::Blue; 21]]);
    }
}

#[test]
fn should_draw_every_frame_while_a_review_runs() {
    for (judging, animates) in [(true, true), (false, false)] {
        let mut state = noted_state(vec![prompt_with(
            "1-1",
            JudgeState::InReview {
                judging,
                messages: 0,
            },
        )]);
        let now = UNIX_EPOCH + Duration::from_millis(NOW);
        let (_, drawn_pane) = buffer_of(&state, 110, 24, now);
        state.show_drawn_pane(drawn_pane, Instant::now());
        assert_eq!(state.animates(), animates);
    }
}
