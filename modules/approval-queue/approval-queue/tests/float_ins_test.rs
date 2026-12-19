mod effects_screen;
mod key_taps;
mod list_screen;

use std::time::{Duration, Instant};

use approval_queue::{
    float_ins::{
        FLOAT_IN_BACKGROUND, FLOAT_IN_LANDING_MILLIS, FLOAT_IN_LIFETIME_MILLIS,
        FLOAT_IN_SLIDE_MILLIS, FloatIns, MAX_FLOAT_INS, color_of,
    },
    judge_lines::Verdict,
    judge_state::JudgeState,
    key::Key,
    verdict_badge::Badge,
};
use effects_screen::{
    backgrounds, buffer_at, foregrounds, given, in_review, judged, noted_state, prompt_with,
    renote, rows,
};
use key_taps::answer_without_release;
use ratatui::{buffer::Buffer, layout::Rect, style::Color};

const LANDED: u64 = FLOAT_IN_SLIDE_MILLIS + FLOAT_IN_LANDING_MILLIS;

fn stack(buffer: &Buffer) -> Vec<String> {
    rows(buffer, Rect::new(40, 0, 30, 6))
}

fn judged_while_watched(verdict: Verdict) -> approval_queue::list_state::ListState {
    let mut state = noted_state(vec![prompt_with("1-1", in_review(0))]);
    renote(&mut state, vec![prompt_with("1-1", judged(verdict))], 0);
    state
}

#[test]
fn should_float_in_a_small_event_for_a_safe_or_suspicious_verdict() {
    for (verdict, rows_of_stack, width) in [
        (Verdict::Capped, ["  SAFE  ", "▔▔▔▔▔▔▔▔"], 8),
        (
            Verdict::Suspicious,
            ["  SUSPICIOUS  ", "▔▔▔▔▔▔▔▔▔▔▔▔▔▔"],
            14,
        ),
    ] {
        let state = judged_while_watched(verdict);
        let buffer = buffer_at(&state, LANDED);
        let area = Rect::new((110 - width) / 2, 0, width, 2);
        assert_eq!(rows(&buffer, area), rows_of_stack, "{verdict:?}");
        let event = Badge::of_judge_state(&judged(verdict)).unwrap();
        let text_row = Rect { height: 1, ..area };
        assert_eq!(
            foregrounds(&buffer, text_row),
            [vec![color_of(event); usize::from(width)]]
        );
        assert_eq!(
            backgrounds(&buffer, text_row),
            [vec![FLOAT_IN_BACKGROUND; usize::from(width)]]
        );
        let border = Rect { y: 1, ..text_row };
        assert_eq!(
            foregrounds(&buffer, border),
            [vec![Color::White; usize::from(width)]]
        );
    }
}

#[test]
fn should_float_in_a_large_event_of_3_lines_that_drops_half_a_line_when_it_lands() {
    let state = judged_while_watched(Verdict::Dangerous);
    let area = Rect::new(44, 0, 21, 3);
    let during_slide = rows(&buffer_at(&state, FLOAT_IN_SLIDE_MILLIS - 1), area);
    assert!(!during_slide[1].contains('▀'), "{during_slide:?}");
    assert!(!during_slide[2].contains('▔'), "{during_slide:?}");
    let landed = buffer_at(&state, FLOAT_IN_SLIDE_MILLIS);
    assert_eq!(
        rows(&landed, area),
        [
            "  <!> DANGEROUS <!>  ",
            "▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀",
            "▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔",
        ]
    );
    let shadow = Rect {
        y: 1,
        height: 1,
        ..area
    };
    assert_eq!(
        foregrounds(&landed, shadow),
        [vec![FLOAT_IN_BACKGROUND; 21]]
    );
    assert_eq!(backgrounds(&landed, shadow), [vec![Color::DarkGray; 21]]);
}

#[test]
fn should_slide_in_with_a_sparkle_then_flash_at_the_click() {
    let state = judged_while_watched(Verdict::Capped);
    let area = Rect::new(51, 0, 8, 2);
    let at_start = rows(&buffer_at(&state, 0), area);
    assert!(!at_start[0].contains("SAFE"), "{at_start:?}");
    let sliding = rows(&buffer_at(&state, FLOAT_IN_SLIDE_MILLIS / 2), area);
    assert_ne!(sliding, at_start);
    assert!(
        (0..=FLOAT_IN_SLIDE_MILLIS)
            .step_by(20)
            .any(|at| rows(&buffer_at(&state, at), area).concat().contains('*'))
    );
    let click = buffer_at(&state, FLOAT_IN_SLIDE_MILLIS);
    assert_ne!(backgrounds(&click, area)[0][0], FLOAT_IN_BACKGROUND);
    let after = buffer_at(&state, LANDED);
    assert_eq!(backgrounds(&after, area)[0][0], FLOAT_IN_BACKGROUND);
    assert_eq!(rows(&after, area)[0], "  SAFE  ");
}

#[test]
fn should_discard_an_event_after_10_seconds() {
    let state = judged_while_watched(Verdict::Capped);
    assert!(
        stack(&buffer_at(&state, FLOAT_IN_LIFETIME_MILLIS - 1))
            .concat()
            .contains("SAFE")
    );
    assert!(
        !stack(&buffer_at(&state, FLOAT_IN_LIFETIME_MILLIS))
            .concat()
            .contains("SAFE")
    );
}

#[test]
fn should_update_an_event_in_place_and_start_its_10_seconds_again() {
    let mut state = noted_state(vec![
        prompt_with("1-1", in_review(0)),
        prompt_with("2-1", in_review(0)),
    ]);
    renote(
        &mut state,
        vec![
            prompt_with("1-1", judged(Verdict::Dangerous)),
            prompt_with("2-1", judged(Verdict::Suspicious)),
        ],
        0,
    );
    renote(
        &mut state,
        vec![
            prompt_with(
                "1-1",
                JudgeState::DeclinedByJudge(given(Verdict::Dangerous)),
            ),
            prompt_with("2-1", judged(Verdict::Suspicious)),
        ],
        3_000,
    );
    let updated = stack(&buffer_at(&state, 3_000 + LANDED));
    assert!(updated[0].contains("<!> DECLINED <!>"), "{updated:?}");
    assert!(updated[3].contains("SUSPICIOUS"), "{updated:?}");
    let later = stack(&buffer_at(&state, FLOAT_IN_LIFETIME_MILLIS + 1));
    assert!(later[0].contains("DECLINED"), "{later:?}");
    assert!(!later.concat().contains("SUSPICIOUS"), "{later:?}");
}

#[test]
fn should_swap_the_event_of_the_prompt_for_the_decision_of_the_owner() {
    for (key, word) in [('a', "LGTM!"), ('d', "DECLINED")] {
        let mut state = judged_while_watched(Verdict::Capped);
        let pressed_at = Instant::now() + Duration::from_secs(5);
        assert!(answer_without_release(&mut state, Key::Character(key), pressed_at).is_some());
        renote(
            &mut state,
            vec![prompt_with("1-1", judged(Verdict::Capped))],
            900,
        );
        assert!(stack(&buffer_at(&state, 900)).concat().contains("SAFE"));
        state.confirm_answer("1-1");
        renote(
            &mut state,
            vec![prompt_with("1-1", judged(Verdict::Capped))],
            1_000,
        );
        let swapped = stack(&buffer_at(&state, 1_000 + LANDED));
        assert!(swapped[0].contains(word), "{swapped:?}");
        assert!(!swapped.concat().contains("SAFE"), "{swapped:?}");
    }
}

#[test]
fn should_add_no_event_for_a_decision_on_a_prompt_whose_event_left() {
    let mut state = judged_while_watched(Verdict::Capped);
    renote(
        &mut state,
        vec![prompt_with("1-1", judged(Verdict::Capped))],
        FLOAT_IN_LIFETIME_MILLIS,
    );
    let pressed_at = Instant::now() + Duration::from_secs(5);
    assert!(answer_without_release(&mut state, Key::Character('a'), pressed_at).is_some());
    state.confirm_answer("1-1");
    let at = FLOAT_IN_LIFETIME_MILLIS + 100;
    renote(
        &mut state,
        vec![prompt_with("1-1", judged(Verdict::Capped))],
        at,
    );
    assert!(
        !stack(&buffer_at(&state, at + LANDED))
            .concat()
            .contains("LGTM")
    );
}

#[test]
fn should_float_in_nothing_for_the_verdicts_that_the_list_finds_at_its_first_read() {
    let state = noted_state(vec![prompt_with("1-1", judged(Verdict::Dangerous))]);
    assert!(!stack(&buffer_at(&state, LANDED)).concat().contains("<!>"));
}

#[test]
fn should_keep_at_most_5_events_with_the_oldest_at_the_top() {
    let mut float_ins = FloatIns::default();
    for index in 0..=MAX_FLOAT_INS {
        float_ins.add(&format!("{index}-1"), Badge::Safe, 1_000);
    }
    let ids: Vec<&str> = float_ins
        .shown(1_000)
        .map(|item| item.entry_id.as_str())
        .collect();
    assert_eq!(ids, ["1-1", "2-1", "3-1", "4-1", "5-1"]);
    assert!(!float_ins.update("0-1", Badge::Approved, 1_000));
    assert!(float_ins.update("3-1", Badge::Approved, 2_000));
    assert!(float_ins.animates(2_000 + 399));
    assert!(!float_ins.animates(2_000 + 400));
    float_ins.discard_old(1_000 + FLOAT_IN_LIFETIME_MILLIS);
    assert_eq!(float_ins.shown(0).count(), 1);
}

#[test]
fn should_keep_burst_approvals_visible_for_full_lifetime_before_queued_overflow() {
    let mut float_ins = FloatIns::default();
    for index in 1..=10 {
        float_ins.add(&format!("{index}-1"), Badge::ApprovedByJudge, 1_000);
    }
    let ids = |items: &FloatIns, at: u64| -> Vec<String> {
        items.shown(at).map(|item| item.entry_id.clone()).collect()
    };
    assert_eq!(ids(&float_ins, 1_000), ["1-1", "2-1", "3-1", "4-1", "5-1"]);
    let mut t = 1_000;
    while t < 1_000 + FLOAT_IN_LIFETIME_MILLIS {
        float_ins.discard_old(t);
        let _ = float_ins.take_landing_sounds(t);
        assert_eq!(
            ids(&float_ins, t),
            ["1-1", "2-1", "3-1", "4-1", "5-1"],
            "at {t}"
        );
        t += 30;
    }
    let next = 1_000 + FLOAT_IN_LIFETIME_MILLIS;
    float_ins.discard_old(next);
    assert_eq!(ids(&float_ins, next), ["6-1", "7-1", "8-1", "9-1", "10-1"]);
    assert!(float_ins.animates(next));
}
