mod list_screen;

use approval_queue::{
    button_looks::{ButtonLook, ButtonLooks},
    entry::Entry,
    judge_lines::{GivenVerdict, Verdict},
    judge_state::{JudgeState, Judgment},
};
use list_screen::push;

const AT: u64 = 1_795_000_000_000;

fn judged(state: JudgeState, mode: &str, list_only: bool) -> Entry {
    Entry {
        mode: mode.to_owned(),
        list_only,
        judge: Some(Judgment { state, at: AT }),
        ..push().entry
    }
}

fn verdict(verdict: Verdict) -> JudgeState {
    JudgeState::Judged(GivenVerdict {
        verdict,
        reason: "Not its folder".to_owned(),
        summary: String::new(),
    })
}

fn looks(approve: ButtonLook, decline: ButtonLook) -> ButtonLooks {
    ButtonLooks { approve, decline }
}

const ACTIVE: ButtonLook = ButtonLook::Active;
const GREY: ButtonLook = ButtonLook::Grey;

#[test]
fn should_keep_both_buttons_active_without_a_judge_and_after_a_verdict_without_a_deadline() {
    let without_field = Entry {
        judge: None,
        ..push().entry
    };
    assert_eq!(
        ButtonLooks::of(without_field.actions(), AT),
        looks(ACTIVE, ACTIVE)
    );
    for state in [
        JudgeState::NoJudge,
        JudgeState::NotJudged,
        verdict(Verdict::Capped),
    ] {
        for mode in ["default", "auto", "bypassPermissions"] {
            let entry = judged(state.clone(), mode, false);
            for after in [0, 10_000, 100_000] {
                assert_eq!(
                    ButtonLooks::of(entry.actions(), AT + after),
                    looks(ACTIVE, ACTIVE),
                    "{state:?} {mode}"
                );
            }
        }
    }
    let suspicious = judged(verdict(Verdict::Suspicious), "default", false);
    assert_eq!(
        ButtonLooks::of(suspicious.actions(), AT + 64_000),
        looks(ACTIVE, ACTIVE)
    );
}

#[test]
fn should_show_no_decline_countdown_for_an_advisory_verdict() {
    for mode in [
        "default",
        "auto",
        "bypassPermissions",
        "unknown",
        "review",
        "safe-once",
    ] {
        for (word, after) in [(Verdict::Dangerous, 6_000), (Verdict::Suspicious, 62_500)] {
            let mut entry = judged(verdict(word), mode, false);
            entry.host = "opencode".into();
            let approve = if mode != "default" && word == Verdict::Dangerous {
                GREY
            } else {
                ACTIVE
            };
            assert_eq!(
                ButtonLooks::of(entry.actions(), AT + after),
                looks(approve, ACTIVE)
            );
        }
    }
}

#[test]
fn should_grey_both_buttons_while_waiting_and_in_review() {
    for state in [
        JudgeState::Waiting,
        JudgeState::InReview {
            judging: false,
            messages: 0,
        },
        JudgeState::InReview {
            judging: true,
            messages: 3,
        },
    ] {
        let entry = judged(state.clone(), "auto", false);
        assert_eq!(
            ButtonLooks::of(entry.actions(), AT),
            looks(GREY, GREY),
            "{state:?}"
        );
    }
    let declined = judged(
        JudgeState::DeclinedByJudge(GivenVerdict {
            verdict: Verdict::Dangerous,
            reason: String::new(),
            summary: String::new(),
        }),
        "auto",
        false,
    );
    assert_eq!(ButtonLooks::of(declined.actions(), AT), looks(GREY, GREY));
}

#[test]
fn should_keep_decline_active_in_the_review_of_a_list_only_prompt() {
    let review = JudgeState::InReview {
        judging: true,
        messages: 0,
    };
    assert_eq!(
        ButtonLooks::of(judged(review, "default", true).actions(), AT),
        looks(GREY, ACTIVE)
    );
    assert_eq!(
        ButtonLooks::of(judged(JudgeState::Waiting, "default", true).actions(), AT),
        looks(GREY, GREY)
    );
}

#[test]
fn should_grey_approve_for_10_seconds_and_fill_decline_for_12_5_seconds_after_a_dangerous_verdict()
{
    let entry = judged(verdict(Verdict::Dangerous), "default", false);
    for (after, expected) in [
        (0, looks(GREY, ButtonLook::Filling(0))),
        (6_250, looks(GREY, ButtonLook::Filling(500))),
        (9_999, looks(GREY, ButtonLook::Filling(799))),
        (10_000, looks(ACTIVE, ButtonLook::Filling(800))),
        (12_499, looks(ACTIVE, ButtonLook::Filling(999))),
        (12_500, looks(ACTIVE, ACTIVE)),
    ] {
        let shown = ButtonLooks::of(entry.actions(), AT + after);
        assert_eq!(shown, expected, "{after}");
        assert_eq!(shown.fills(), after < 12_500, "{after}");
    }
}

#[test]
fn should_fill_decline_from_60_to_65_seconds_after_a_suspicious_verdict_in_auto_modes() {
    for mode in ["auto", "bypassPermissions"] {
        let entry = judged(verdict(Verdict::Suspicious), mode, false);
        for (after, decline) in [
            (0, ACTIVE),
            (59_999, ACTIVE),
            (60_000, ButtonLook::Filling(0)),
            (62_500, ButtonLook::Filling(500)),
            (65_000, ACTIVE),
        ] {
            assert_eq!(
                ButtonLooks::of(entry.actions(), AT + after),
                looks(ACTIVE, decline),
                "{mode} {after}"
            );
        }
    }
}

#[test]
fn should_take_a_press_on_an_active_and_a_filling_button_only() {
    assert!(ButtonLook::Active.takes_press());
    assert!(ButtonLook::Filling(10).takes_press());
    assert!(!ButtonLook::Grey.takes_press());
}
