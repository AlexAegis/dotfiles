mod key_taps;
mod list_screen;

use std::time::{Duration, UNIX_EPOCH};

use approval_queue::{
    judge_lines::{GivenVerdict, Verdict},
    judge_state::{JudgeState, Judgment},
    key::Key,
    list_state::ListState,
    listed_entry::ListedEntry,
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
fn should_show_each_judge_state_as_the_mark_of_the_row_and_the_pane() {
    let review = |judging| JudgeState::InReview {
        judging,
        messages: 0,
    };
    for (state, mark, is_in_head) in [
        (JudgeState::Waiting, "waiting", true),
        (review(false), "waiting for a judge", true),
        (review(true), "in review", true),
        (JudgeState::Judged(given(Verdict::Capped)), "safe", false),
        (
            JudgeState::Judged(given(Verdict::Suspicious)),
            "suspicious",
            false,
        ),
        (
            JudgeState::Judged(given(Verdict::Dangerous)),
            "dangerous",
            false,
        ),
        (JudgeState::NotJudged, "not judged", true),
        (
            JudgeState::DeclinedByJudge(given(Verdict::Dangerous)),
            "declined by the judge",
            false,
        ),
    ] {
        let (state, _) = state_with(vec![with_state(state)]);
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
        assert_eq!(
            lines.iter().any(|line| line.contains("│judge: ")),
            is_in_head,
            "{mark}"
        );
    }
}

#[test]
fn should_show_the_summary_and_the_reason_of_a_verdict_below_the_badge() {
    let (state, _) = state_with(vec![with_state(JudgeState::Judged(given(
        Verdict::Suspicious,
    )))]);
    let lines = shown(&state, 0);
    assert_shows(&lines, "master           Removes the worktree │");
    assert_shows(&lines, "1a2b:master       judge: Not its folder│");
    assert!(!lines.iter().any(|line| line.contains("judge reason")));
}

#[test]
fn should_show_no_mark_for_a_prompt_without_a_judge() {
    for judge in [
        None,
        Some(Judgment {
            state: JudgeState::NoJudge,
            at: VERDICT_AT,
        }),
    ] {
        let mut listed = push();
        listed.entry.judge = judge;
        let (state, _) = state_with(vec![listed]);
        let lines = shown(&state, 0);
        assert!(
            lines[2].starts_with("│Bash git push origin 1a2b:master          ││"),
            "{}",
            lines[2]
        );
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
            "│                                          ││                                         ┏─────────┐ ┌─────────┐│",
            "│                                          ││ m  Message                              ┃ Approve │ │ Decline ││",
            "│                                          ││                                         ┗━────────┘ └─────────┘│",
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
fn should_grey_answered_opencode_buttons_and_restore_them_if_storage_fails() {
    for key in ['a', 'd'] {
        let mut listed = with_state(JudgeState::InReview {
            judging: true,
            messages: 1,
        });
        listed.entry.host = "opencode".into();
        listed.entry.mode = "default".into();
        let (mut state, now) = list_screen::shown_state_with(vec![listed.clone()]);
        let answer = key_taps::answer_without_release(&mut state, Key::Character(key), now);
        assert!(answer.is_some());
        state.update_pressed_look(now + Duration::from_secs(2));
        let answered = buffer_after(&state, 6_000);
        for name in ["Approve", "Decline"] {
            assert_eq!(backgrounds_of_row(&answered, name), [Color::Gray; 9]);
        }
        state.report_refused_answer(&listed.id, "Storage failed");
        let pending = buffer_after(&state, 7_000);
        assert_eq!(backgrounds_of_row(&pending, "Approve"), [Color::Green; 9]);
        assert_eq!(backgrounds_of_row(&pending, "Decline"), [Color::Red; 9]);
        let retry = now + Duration::from_secs(5);
        assert_eq!(
            key_taps::answer_without_release(&mut state, Key::Character(key), retry),
            answer
        );
    }
}

#[test]
fn should_grey_answered_review_buttons_for_both_connectors() {
    for (host, mode) in [("opencode", "review"), ("claude-code", "default")] {
        let mut listed = with_state(JudgeState::Judged(given(Verdict::Capped)));
        listed.entry.host = host.into();
        listed.entry.mode = mode.into();
        let (mut state, now) = list_screen::shown_state_with(vec![listed]);
        let answer = key_taps::answer_without_release(&mut state, Key::Character('a'), now);
        assert!(answer.is_some());
        state.update_pressed_look(now + Duration::from_secs(2));
        let answered = buffer_after(&state, 6_000);
        for name in ["Approve", "Decline"] {
            assert_eq!(backgrounds_of_row(&answered, name), [Color::Gray; 9]);
        }
    }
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
