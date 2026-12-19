use std::time::{Duration, UNIX_EPOCH};

use approval_queue::{
    answer::Answer,
    judge_deadlines::{DeadlinePolicy, DeclineDeadline, TimedDecline, judge_decline, millis_of},
    judge_lines::{GivenVerdict, Verdict},
    judge_state::{JudgeState, Judgment},
};

const VERDICT_AT: u64 = 1_795_000_000_000;
const MODES: [TimedDecline; 2] = [TimedDecline::Dangerous, TimedDecline::DangerousOrSuspicious];

fn judged(verdict: Verdict) -> Judgment {
    Judgment {
        state: JudgeState::Judged(GivenVerdict {
            verdict,
            reason: "Not its folder".to_owned(),
            summary: String::new(),
        }),
        at: VERDICT_AT,
    }
}

#[test]
fn should_decline_a_dangerous_verdict_after_12_5_seconds_in_each_mode() {
    for mode in MODES {
        assert_eq!(
            DeclineDeadline::of(&judged(Verdict::Dangerous), mode),
            Some(DeclineDeadline {
                fill_from: VERDICT_AT,
                at: VERDICT_AT + 12_500,
            }),
            "{mode:?}"
        );
    }
}

#[test]
fn should_decline_a_suspicious_verdict_after_65_seconds_only_in_the_autonomous_modes() {
    for mode in MODES {
        let deadline = DeclineDeadline::of(&judged(Verdict::Suspicious), mode);
        if mode == TimedDecline::DangerousOrSuspicious {
            assert_eq!(
                deadline,
                Some(DeclineDeadline {
                    fill_from: VERDICT_AT + 60_000,
                    at: VERDICT_AT + 65_000,
                }),
                "{mode:?}"
            );
        } else {
            assert_eq!(deadline, None, "{mode:?}");
        }
    }
}

#[test]
fn should_have_no_deadline_without_a_verdict_that_declines() {
    for mode in MODES {
        assert_eq!(DeclineDeadline::of(&judged(Verdict::Capped), mode), None);
        for state in [
            JudgeState::Waiting,
            JudgeState::NoJudge,
            JudgeState::NotJudged,
            JudgeState::InReview {
                judging: true,
                messages: 0,
            },
        ] {
            let judgment = Judgment {
                state,
                at: VERDICT_AT,
            };
            assert_eq!(DeclineDeadline::of(&judgment, mode), None);
        }
    }
}

#[test]
fn should_fill_from_its_start_to_the_deadline() {
    let deadline = DeclineDeadline::of(
        &judged(Verdict::Suspicious),
        TimedDecline::DangerousOrSuspicious,
    )
    .unwrap();
    for (after, filled) in [
        (59_999, None),
        (60_000, Some(0)),
        (62_500, Some(500)),
        (64_999, Some(999)),
        (65_000, None),
    ] {
        assert_eq!(
            deadline.filled_per_mille(VERDICT_AT + after),
            filled,
            "{after}"
        );
    }
    let dangerous =
        DeclineDeadline::of(&judged(Verdict::Dangerous), TimedDecline::Dangerous).unwrap();
    assert_eq!(dangerous.filled_per_mille(VERDICT_AT), Some(0));
    assert_eq!(dangerous.filled_per_mille(VERDICT_AT + 6_250), Some(500));
    assert_eq!(dangerous.filled_per_mille(VERDICT_AT - 1), None);
}

#[test]
fn should_name_the_judge_in_the_message_of_its_decline() {
    assert_eq!(
        judge_decline("Not its folder"),
        Answer::Deny {
            message: Some("The judge declined: Not its folder".to_owned()),
        }
    );
    assert_eq!(
        judge_decline(""),
        Answer::Deny {
            message: Some("The judge declined".to_owned()),
        }
    );
    judge_decline(&"a".repeat(200)).check().unwrap();
}

#[test]
fn should_count_the_milliseconds_since_1970() {
    assert_eq!(millis_of(UNIX_EPOCH + Duration::from_millis(1234)), 1234);
    assert_eq!(millis_of(UNIX_EPOCH - Duration::from_secs(1)), 0);
}
