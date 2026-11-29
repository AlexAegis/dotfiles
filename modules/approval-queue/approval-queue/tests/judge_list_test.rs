mod list_screen;

use std::time::{Duration, UNIX_EPOCH};

use approval_queue::{
    judge_lines::{GivenVerdict, Verdict},
    judge_state::{JudgeState, Judgment},
    list_state::ListState,
    listed_entry::ListedEntry,
    request::Risk,
};
use list_screen::{RECEIVED, assert_shows, buffer_of, lines_of, push, state_with};
use ratatui::{buffer::Buffer, style::Color};

const VERDICT_AT: u64 = RECEIVED * 1000 + 3_000;

fn with_state(state: JudgeState) -> ListedEntry {
    let mut listed = push();
    listed.entry.judge = Some(Judgment {
        state,
        at: VERDICT_AT,
    });
    listed
}

fn given(verdict: Verdict) -> GivenVerdict {
    GivenVerdict {
        verdict,
        reason: "Not its folder".to_owned(),
        summary: "Removes the worktree".to_owned(),
    }
}

fn buffer_after(state: &ListState, after_verdict: u64) -> Buffer {
    let now = UNIX_EPOCH + Duration::from_millis(VERDICT_AT + after_verdict);
    buffer_of(state, 110, 24, now).0
}

fn shown(state: &ListState, after_verdict: u64) -> Vec<String> {
    lines_of(&buffer_after(state, after_verdict))
}

fn backgrounds_of_row(buffer: &Buffer, text: &str) -> Vec<Color> {
    let lines = lines_of(buffer);
    let y = lines.iter().position(|line| line.contains(text)).unwrap();
    let byte = lines[y].find(text).unwrap();
    let x = u16::try_from(lines[y][..byte].chars().count()).unwrap();
    let y = u16::try_from(y).unwrap();
    (x - 1..x + 8).map(|x| buffer[(x, y)].bg).collect()
}

#[test]
fn should_show_each_judge_state_in_place_of_the_risk_mark_in_the_row_and_the_pane() {
    let review = |judging| JudgeState::InReview {
        judging,
        messages: 0,
    };
    for (state, mark) in [
        (JudgeState::Waiting, "waiting"),
        (review(false), "waiting for a judge"),
        (review(true), "in review"),
        (JudgeState::Judged(given(Verdict::Capped)), "safe"),
        (JudgeState::Judged(given(Verdict::Suspicious)), "suspicious"),
        (JudgeState::Judged(given(Verdict::Dangerous)), "dangerous"),
        (JudgeState::NotJudged, "not judged"),
        (
            JudgeState::DeclinedByJudge(given(Verdict::Dangerous)),
            "declined by the judge",
        ),
    ] {
        let mut listed = with_state(state);
        listed.entry.risk = Some(Risk::Ok);
        let (state, _) = state_with(vec![listed]);
        let lines = shown(&state, 0);
        assert!(
            lines[2].contains(&format!(" {mark} ││")),
            "{mark}: {}",
            lines[2]
        );
        assert!(
            lines[0].ends_with(&format!(" {mark} ┐")),
            "{mark}: {}",
            lines[0]
        );
        assert_shows(&lines, &format!("│judge: {mark} "));
        assert!(!lines.iter().any(|line| line.contains(" okay ")), "{mark}");
    }
}

#[test]
fn should_show_the_reason_and_the_summary_of_a_verdict_in_the_pane() {
    let (state, _) = state_with(vec![with_state(JudgeState::Judged(given(
        Verdict::Suspicious,
    )))]);
    let lines = shown(&state, 0);
    assert_shows(&lines, "│judge reason: Not its folder ");
    assert_shows(&lines, "│judge summary: Removes the worktree ");
}

#[test]
fn should_keep_the_risk_mark_of_a_prompt_without_a_judge() {
    for judge in [
        None,
        Some(Judgment {
            state: JudgeState::NoJudge,
            at: VERDICT_AT,
        }),
    ] {
        let mut listed = push();
        listed.entry.judge = judge;
        listed.entry.risk = Some(Risk::Suspicious);
        let (state, _) = state_with(vec![listed]);
        let lines = shown(&state, 0);
        assert!(lines[2].contains(" suspicious ││"), "{}", lines[2]);
        assert!(!lines.iter().any(|line| line.contains("judge")));
    }
}

#[test]
fn should_draw_the_pane_of_a_prompt_in_review_with_grey_buttons() {
    let (state, _) = state_with(vec![with_state(JudgeState::InReview {
        judging: true,
        messages: 2,
    })]);
    let buffer = buffer_after(&state, 0);
    let lines = lines_of(&buffer);
    assert_eq!(
        lines[17..23],
        [
            "│                                          ││                                                                │",
            "│                                          ││                                         ┌─────────┐ ┌─────────┐│",
            "│                                          ││ m  Message                              │ Approve │ │ Decline ││",
            "│                                          ││                                         └─────────┘ └─────────┘│",
            "└──────────────────────────────────────────┘└────────────────────────────────────────────────────────────────┘",
            "",
        ]
    );
    assert_eq!(
        lines[23],
        "j/k select   PgUp/PgDn scroll   s/S mute pings 10 min/1 hour   u unmute   q quit"
    );
    assert_eq!(backgrounds_of_row(&buffer, "Approve"), [Color::Gray; 9]);
    assert_eq!(backgrounds_of_row(&buffer, "Decline"), [Color::Gray; 9]);
}

#[test]
fn should_grey_approve_for_10_seconds_after_a_dangerous_verdict() {
    let (state, _) = state_with(vec![with_state(JudgeState::Judged(given(
        Verdict::Dangerous,
    )))]);
    assert_eq!(
        backgrounds_of_row(&buffer_after(&state, 9_999), "Approve"),
        [Color::Gray; 9]
    );
    assert_eq!(
        backgrounds_of_row(&buffer_after(&state, 10_000), "Approve"),
        [Color::Green; 9]
    );
}

#[test]
fn should_fill_decline_toward_the_deadline_of_a_dangerous_verdict() {
    let (state, _) = state_with(vec![with_state(JudgeState::Judged(given(
        Verdict::Dangerous,
    )))]);
    let fill = Color::LightRed;
    let rest = Color::Red;
    for (after, filled) in [(0, 0), (6_250, 4), (11_200, 8), (12_500, 0)] {
        let mut expected = vec![fill; filled];
        expected.resize(9, rest);
        assert_eq!(
            backgrounds_of_row(&buffer_after(&state, after), "Decline"),
            expected,
            "{after}"
        );
    }
}

#[test]
fn should_fill_decline_only_in_the_last_5_seconds_of_a_suspicious_verdict_in_auto_mode() {
    let (state, _) = state_with(vec![with_state(JudgeState::Judged(given(
        Verdict::Suspicious,
    )))]);
    assert_eq!(
        backgrounds_of_row(&buffer_after(&state, 59_000), "Decline"),
        [Color::Red; 9]
    );
    let mut half = vec![Color::LightRed; 4];
    half.resize(9, Color::Red);
    assert_eq!(
        backgrounds_of_row(&buffer_after(&state, 62_500), "Decline"),
        half
    );
    assert_eq!(
        backgrounds_of_row(&buffer_after(&state, 59_000), "Approve"),
        [Color::Green; 9]
    );
}

#[test]
fn should_keep_decline_active_in_the_review_of_a_list_only_prompt() {
    let mut listed = with_state(JudgeState::InReview {
        judging: false,
        messages: 0,
    });
    listed.entry.list_only = true;
    let (state, _) = state_with(vec![listed]);
    let buffer = buffer_after(&state, 0);
    assert_eq!(backgrounds_of_row(&buffer, "Approve"), [Color::Gray; 9]);
    assert_eq!(backgrounds_of_row(&buffer, "Decline"), [Color::Red; 9]);
}
