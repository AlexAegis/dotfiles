mod effects_screen;
mod key_taps;
mod list_screen;

use std::time::{Duration, Instant, UNIX_EPOCH};

use approval_queue::{
    effects::{SLIDE_IN_MILLIS, SLIDE_OUT_MILLIS},
    judge_lines::Verdict,
    judge_state::JudgeState,
    key::Key,
    verdict_badge::{Badge, BadgeChange, BadgeFrame},
};
use effects_screen::{
    NOW, backgrounds, buffer_at, foregrounds, given, in_review, judged, noted_state, prompt_with,
    renote, rows,
};
use key_taps::answer_without_release;
use list_screen::{buffer_of, lines_of};
use ratatui::{layout::Rect, style::Color};
use serde_json::json;

const BADGE: Rect = Rect::new(88, 2, 21, 3);
const COLUMN: Rect = Rect::new(87, 1, 22, 17);
const SHADOW: &str = "▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀";
const BLANK: &str = "                     ";

fn declined() -> JudgeState {
    JudgeState::DeclinedByJudge(given(Verdict::Dangerous))
}

#[test]
fn should_draw_each_verdict_as_a_colored_badge_of_3_lines_one_line_below_the_first_line() {
    for (state, word, note, (foreground, background)) in [
        (
            judged(Verdict::Capped),
            "        SAFE         ",
            "   needs approval    ",
            (Color::Black, Color::Green),
        ),
        (
            JudgeState::ApprovedByJudge(given(Verdict::Safe)),
            "      APPROVED       ",
            "    by the judge     ",
            (Color::Black, Color::LightGreen),
        ),
        (
            judged(Verdict::Suspicious),
            "     SUSPICIOUS      ",
            BLANK,
            (Color::Black, Color::Yellow),
        ),
        (
            judged(Verdict::Dangerous),
            "      DANGEROUS      ",
            BLANK,
            (Color::White, Color::Red),
        ),
        (
            declined(),
            "      DECLINED       ",
            "    by the judge     ",
            (Color::White, Color::Red),
        ),
    ] {
        let state = noted_state(vec![prompt_with("1-1", state)]);
        let buffer = buffer_at(&state, 0);
        assert_eq!(rows(&buffer, BADGE), [word, note, SHADOW], "{word}");
        assert_eq!(rows(&buffer, Rect { y: 1, ..BADGE })[0], BLANK);
        let face = Rect { height: 2, ..BADGE };
        assert_eq!(foregrounds(&buffer, face), vec![vec![foreground; 21]; 2]);
        assert_eq!(backgrounds(&buffer, face), vec![vec![background; 21]; 2]);
        let edge = Rect {
            y: 4,
            height: 1,
            ..BADGE
        };
        assert_eq!(foregrounds(&buffer, edge), [vec![background; 21]]);
        assert_eq!(backgrounds(&buffer, edge), [vec![Color::DarkGray; 21]]);
    }
}

#[test]
fn should_draw_no_badge_for_a_prompt_without_a_verdict() {
    for state in [
        JudgeState::Waiting,
        in_review(0),
        JudgeState::NotJudged,
        JudgeState::NoJudge,
    ] {
        let state = noted_state(vec![prompt_with("1-1", state)]);
        let buffer = buffer_at(&state, 0);
        assert!(!rows(&buffer, COLUMN).concat().contains('▀'));
    }
}

#[test]
fn should_wrap_the_text_of_the_pane_beside_the_column_of_the_badge_and_the_summary() {
    let rows_with_command = |judge: JudgeState| {
        let mut listed = prompt_with("1-1", judge);
        listed.entry.input = json!({ "command": "x".repeat(50) })
            .as_object()
            .unwrap()
            .clone();
        let state = noted_state(vec![listed]);
        let buffer = buffer_at(&state, 0);
        let text = rows(&buffer, Rect::new(45, 1, 64, 17));
        (
            text.iter().filter(|row| row.contains("xxx")).count(),
            rows(&buffer, COLUMN).concat().contains('x'),
        )
    };
    assert_eq!(rows_with_command(judged(Verdict::Capped)), (4, false));
    assert_eq!(rows_with_command(JudgeState::NotJudged), (2, true));
    let state = noted_state(vec![prompt_with("1-1", judged(Verdict::Capped))]);
    let column = rows(&buffer_at(&state, 0), COLUMN);
    assert_eq!(
        column[5..9],
        [
            " Removes the worktree ",
            "                      ",
            " judge: Not its folder",
            "                      ",
        ]
    );
}

#[test]
fn should_show_the_verdict_as_text_in_a_pane_too_narrow_for_the_badge() {
    let state = noted_state(vec![prompt_with("1-1", judged(Verdict::Capped))]);
    let now = UNIX_EPOCH + Duration::from_millis(NOW);
    let lines = lines_of(&buffer_of(&state, 50, 40, now).0);
    let text = lines.join("\n");
    assert!(!text.contains('▀'), "{text}");
    for part in [
        "judge: safe",
        "judge reason: Not its folder",
        "judge summary: Removes the",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
}

#[test]
fn should_slide_the_badge_in_from_the_right_when_the_verdict_comes() {
    let mut state = noted_state(vec![prompt_with("1-1", in_review(0))]);
    renote(
        &mut state,
        vec![prompt_with("1-1", judged(Verdict::Capped))],
        0,
    );
    assert_eq!(rows(&buffer_at(&state, 0), BADGE), [BLANK; 3]);
    let halfway = rows(&buffer_at(&state, SLIDE_IN_MILLIS / 2), BADGE);
    assert_eq!(
        halfway,
        [
            " ▍▋     SAFE         ",
            " ▍▋needs approval    ",
            " ▍▋▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀",
        ]
    );
    assert_eq!(
        rows(&buffer_at(&state, SLIDE_IN_MILLIS), BADGE)[0],
        "        SAFE         "
    );
}

#[test]
fn should_keep_the_verdict_on_the_badge_and_swap_the_float_in_at_the_decision_of_the_owner() {
    for (key, event) in [('a', Badge::Approved), ('d', Badge::DeclinedByOwner)] {
        let mut state = noted_state(vec![prompt_with("1-1", in_review(0))]);
        let suspicious = || vec![prompt_with("1-1", judged(Verdict::Suspicious))];
        renote(&mut state, suspicious(), 0);
        let pressed_at = Instant::now() + Duration::from_secs(5);
        assert!(answer_without_release(&mut state, Key::Character(key), pressed_at).is_some());
        renote(&mut state, suspicious(), 900);
        assert_eq!(
            state
                .effects()
                .float_ins()
                .shown(NOW + 900)
                .next()
                .unwrap()
                .event,
            Badge::Suspicious
        );
        state.confirm_answer("1-1");
        renote(&mut state, suspicious(), 1_000);
        for after in [
            1_000,
            1_000 + SLIDE_OUT_MILLIS / 2,
            1_000 + SLIDE_OUT_MILLIS + SLIDE_IN_MILLIS / 2,
        ] {
            assert_eq!(
                rows(&buffer_at(&state, after), BADGE)[0],
                "     SUSPICIOUS      "
            );
        }
        let events: Vec<Badge> = state
            .effects()
            .float_ins()
            .shown(NOW + 1_000)
            .map(|item| item.event)
            .collect();
        assert_eq!(events, [event]);
    }
}

#[test]
fn should_give_each_moment_of_a_change_of_the_badge_its_frame() {
    let change = BadgeChange {
        before: Some(Badge::Dangerous),
        after: Badge::DeclinedByJudge,
        at_millis: 1_000,
    };
    let at = |now| BadgeFrame::at(Badge::DeclinedByJudge, Some(&change), now);
    assert_eq!(at(1_000), BadgeFrame::SlidingOut(Badge::Dangerous, 0));
    assert_eq!(at(1_199), BadgeFrame::SlidingOut(Badge::Dangerous, 199));
    assert_eq!(at(1_200), BadgeFrame::SlidingIn(Badge::DeclinedByJudge, 0));
    assert_eq!(
        at(1_499),
        BadgeFrame::SlidingIn(Badge::DeclinedByJudge, 299)
    );
    assert_eq!(at(1_500), BadgeFrame::Rest(Badge::DeclinedByJudge));
    assert_eq!(
        BadgeFrame::at(Badge::Dangerous, Some(&change), 1_000),
        BadgeFrame::Rest(Badge::Dangerous)
    );
    let first = BadgeChange {
        before: None,
        ..change
    };
    assert_eq!(
        BadgeFrame::at(Badge::DeclinedByJudge, Some(&first), 1_000),
        BadgeFrame::SlidingIn(Badge::DeclinedByJudge, 0)
    );
    assert!(!BadgeFrame::Rest(Badge::Safe).moves());
}
