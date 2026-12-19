mod key_taps;
mod list_screen;

use std::time::{Duration, Instant, UNIX_EPOCH};

use approval_queue::{
    action::Action,
    action::Response as Answer,
    buttons::AnswerButton,
    judge_lines::{GivenVerdict, Verdict},
    judge_state::{JudgeState, Judgment},
    key::Key,
    list_state::ListState,
    listed_entry::ListedEntry,
};
use key_taps::answer_without_release;
use list_screen::{RECEIVED, buffer_of, push};

const VERDICT_AT: u64 = RECEIVED * 1000 + 3_000;
const GREY_APPROVE: &str = "Approve is grey and takes no press";
const GREY_DECLINE: &str = "Decline is grey and takes no press";
const NOT_QUIET: &str = "Too early. Press the key after 1 second without a key.";

fn with_state(state: JudgeState) -> ListedEntry {
    let mut listed = push();
    listed.entry.judge = Some(Judgment {
        state,
        at: VERDICT_AT,
    });
    listed
}

fn dangerous() -> JudgeState {
    JudgeState::Judged(GivenVerdict {
        verdict: Verdict::Dangerous,
        reason: "Not its folder".to_owned(),
        summary: String::new(),
    })
}

fn declined() -> JudgeState {
    let JudgeState::Judged(given) = dangerous() else {
        unreachable!()
    };
    JudgeState::DeclinedByJudge(given)
}

fn in_review(messages: u32) -> JudgeState {
    JudgeState::InReview {
        judging: true,
        messages,
    }
}

fn refreshed(listed: Vec<ListedEntry>) -> (ListState, Instant) {
    let start = Instant::now();
    let mut state = ListState::default();
    state.refresh(list_screen::prompts(listed), start);
    (state, start + Duration::from_secs(5))
}

fn draw_at(state: &mut ListState, after_verdict: u64, at: Instant) {
    let now = UNIX_EPOCH + Duration::from_millis(VERDICT_AT + after_verdict);
    let (_, drawn) = buffer_of(state, 110, 24, now);
    state.show_drawn_pane(drawn, at);
}

fn is_answer(action: Option<&Action>, expected: &Answer) -> bool {
    matches!(action, Some(Action::Answer { answer, .. }) if answer == expected)
}

fn quiet_keys() -> [(char, Action); 4] {
    [
        ('q', Action::Quit),
        ('s', Action::MutePings(Duration::from_mins(10))),
        ('S', Action::MutePings(Duration::from_hours(1))),
        ('u', Action::UnmutePings),
    ]
}

#[test]
fn should_take_both_answer_keys_throughout_a_legacy_opencode_review() {
    for state in [JudgeState::Waiting, in_review(0), dangerous()] {
        for (key, answer) in [('a', Answer::ALLOW), ('d', Answer::Deny { message: None })] {
            let mut listed = with_state(state.clone());
            listed.entry.host = "opencode".into();
            listed.entry.mode = "default".into();
            listed.entry.tool = "OpenCode: shell (host)".into();
            let (mut list, later) = refreshed(vec![listed]);
            draw_at(&mut list, 0, later);
            let action = answer_without_release(
                &mut list,
                Key::Character(key),
                later + Duration::from_secs(2),
            );
            assert!(is_answer(action.as_ref(), &answer), "{state:?} {key}");
        }
    }
}

#[test]
fn should_answer_nothing_at_a_and_d_while_both_buttons_are_grey() {
    for state in [JudgeState::Waiting, in_review(0)] {
        for drawn in [false, true] {
            let (mut list, later) = refreshed(vec![with_state(state.clone())]);
            if drawn {
                draw_at(&mut list, 0, later);
            }
            for (key, at, notice) in [
                ('a', later, GREY_APPROVE),
                ('d', later + Duration::from_secs(2), GREY_DECLINE),
            ] {
                assert_eq!(list.press(Key::Character(key), at), None, "{state:?}");
                assert_eq!(list.notice(), Some(notice));
            }
            assert_eq!(list.answer_of("1-1"), None);
        }
    }
}

#[test]
fn should_answer_nothing_at_enter_on_a_focused_grey_button() {
    let (mut list, later) = refreshed(vec![with_state(in_review(0))]);
    draw_at(&mut list, 0, later);
    assert_eq!(list.focused_button(), Some(AnswerButton::Approve));
    assert_eq!(list.press(Key::Enter, later + Duration::from_secs(2)), None);
    assert_eq!(list.notice(), Some(GREY_APPROVE));
}

#[test]
fn should_take_d_but_not_a_in_the_review_of_a_list_only_prompt() {
    let mut listed = with_state(in_review(0));
    listed.entry.list_only = true;
    let (mut list, later) = refreshed(vec![listed]);
    assert_eq!(list.press(Key::Character('a'), later), None);
    let declined = answer_without_release(
        &mut list,
        Key::Character('d'),
        later + Duration::from_secs(2),
    );
    assert!(is_answer(
        declined.as_ref(),
        &Answer::Deny { message: None }
    ));
}

#[test]
fn should_take_a_only_10_seconds_after_a_dangerous_verdict_as_the_last_draw_showed() {
    let (mut list, later) = refreshed(vec![with_state(dangerous())]);
    assert_eq!(list.press(Key::Character('a'), later), None);
    draw_at(&mut list, 9_999, later);
    assert_eq!(
        list.press(Key::Character('a'), later + Duration::from_secs(2)),
        None
    );
    assert_eq!(list.notice(), Some(GREY_APPROVE));
    draw_at(&mut list, 10_000, later + Duration::from_secs(2));
    let approved = answer_without_release(
        &mut list,
        Key::Character('a'),
        later + Duration::from_secs(4),
    );
    assert!(is_answer(approved.as_ref(), &Answer::ALLOW));
}

#[test]
fn should_take_a_at_once_when_approve_turns_active_after_a_dangerous_verdict() {
    let (mut list, later) = refreshed(vec![with_state(dangerous())]);
    draw_at(&mut list, 9_999, later);
    draw_at(&mut list, 10_000, later);
    let approved = answer_without_release(
        &mut list,
        Key::Character('a'),
        later + Duration::from_millis(1),
    );
    assert!(is_answer(approved.as_ref(), &Answer::ALLOW));
}

#[test]
fn should_reject_an_approval_queued_before_the_button_became_active() {
    for key in [Key::Character('a'), Key::Enter] {
        let (mut list, later) = refreshed(vec![with_state(dangerous())]);
        draw_at(&mut list, 9_999, later);
        list.note_keys_queued_since(later);
        draw_at(&mut list, 10_000, later + Duration::from_millis(1));
        assert_eq!(
            answer_without_release(&mut list, key, later + Duration::from_secs(2)),
            None
        );
        assert_eq!(list.answer_of("1-1"), None);
    }
}

#[test]
fn should_keep_a_decline_across_the_end_of_the_approval_delay() {
    let (mut list, later) = refreshed(vec![with_state(dangerous())]);
    draw_at(&mut list, 9_600, later);
    list.press(Key::Character('d'), later);
    let fire = later + Duration::from_millis(700);
    draw_at(&mut list, 10_300, fire);
    assert!(is_answer(
        list.due_answer(fire).as_ref(),
        &Answer::Deny { message: None }
    ));
}

#[test]
fn should_require_a_new_gesture_even_when_a_read_error_recovers_before_release() {
    use command_center_api::ReadStatus;
    let listed = with_state(JudgeState::NotJudged);
    let (mut list, later) = refreshed(vec![listed.clone()]);
    list.press(Key::Character('a'), later);
    for status in [ReadStatus::Degraded, ReadStatus::Initial] {
        list.refresh(vec![listed.clone().prompt(status).unwrap()], later);
    }
    assert_eq!(list.due_answer(later + Duration::from_secs(1)), None);
    assert_eq!(list.answer_of("1-1"), None);
}

#[test]
fn should_start_the_quiet_time_of_q_s_and_u_when_approve_turns_active() {
    for (key, action) in quiet_keys() {
        let (mut list, later) = refreshed(vec![with_state(dangerous())]);
        draw_at(&mut list, 9_999, later);
        let turned_active = later + Duration::from_secs(2);
        draw_at(&mut list, 10_000, turned_active);
        let early = turned_active + Duration::from_millis(50);
        assert_eq!(list.press(Key::Character(key), early), None, "{key}");
        assert_eq!(list.notice(), Some(NOT_QUIET), "{key}");
        let quiet = early + Duration::from_secs(1);
        assert_eq!(list.press(Key::Character(key), quiet), Some(action));
    }
}

#[test]
fn should_start_no_quiet_time_at_a_draw_that_turns_no_button_active() {
    let (mut list, later) = refreshed(vec![with_state(dangerous())]);
    draw_at(&mut list, 10_000, later);
    draw_at(&mut list, 11_000, later + Duration::from_secs(2));
    let early = later + Duration::from_secs(2) + Duration::from_millis(50);
    assert_eq!(list.press(Key::Character('q'), early), Some(Action::Quit));
}

#[test]
fn should_take_d_during_the_fill_of_a_dangerous_verdict() {
    let (mut list, later) = refreshed(vec![with_state(dangerous())]);
    draw_at(&mut list, 5_000, later);
    let declined = answer_without_release(&mut list, Key::Character('d'), later);
    assert!(is_answer(
        declined.as_ref(),
        &Answer::Deny { message: None }
    ));
}

#[test]
fn should_take_a_at_once_after_a_change_of_the_judge_state_of_the_selected_entry() {
    let (mut list, later) = refreshed(vec![with_state(JudgeState::Waiting)]);
    assert_eq!(list.press(Key::Character('d'), later), None);
    list.refresh(
        list_screen::prompts(vec![with_state(JudgeState::NoJudge)]),
        later,
    );
    let approved = answer_without_release(
        &mut list,
        Key::Character('a'),
        later + Duration::from_millis(1),
    );
    assert!(is_answer(approved.as_ref(), &Answer::ALLOW));
}

#[test]
fn should_start_the_quiet_time_of_q_s_and_u_when_the_judge_state_of_the_selected_entry_changes() {
    for (key, action) in quiet_keys() {
        let (mut list, later) = refreshed(vec![with_state(JudgeState::Waiting)]);
        list.refresh(
            list_screen::prompts(vec![with_state(JudgeState::NoJudge)]),
            later,
        );
        let early = later + Duration::from_millis(900);
        assert_eq!(list.press(Key::Character(key), early), None, "{key}");
        assert_eq!(list.notice(), Some(NOT_QUIET), "{key}");
        let quiet = later + Duration::from_millis(2_000);
        assert_eq!(list.press(Key::Character(key), quiet), Some(action));
    }
}

#[test]
fn should_keep_the_quiet_time_of_q_at_a_message_of_the_judge() {
    let mut listed = with_state(in_review(0));
    let (mut list, later) = refreshed(vec![listed.clone()]);
    listed.entry.judge = Some(Judgment {
        state: in_review(1),
        at: VERDICT_AT + 500,
    });
    list.refresh(list_screen::prompts(vec![listed]), later);
    let early = later + Duration::from_millis(100);
    assert_eq!(list.press(Key::Character('q'), early), Some(Action::Quit));
}

fn draft_on_dangerous() -> (ListState, Instant) {
    let (mut list, later) = refreshed(vec![with_state(dangerous())]);
    list.press(Key::Character('m'), later);
    for character in "wait".chars() {
        list.press(Key::Character(character), later);
    }
    (list, later)
}

#[test]
fn should_keep_the_draft_and_show_that_the_judge_declined_when_its_entry_left_declined() {
    let (mut list, later) = draft_on_dangerous();
    list.refresh(list_screen::prompts(vec![with_state(declined())]), later);
    list.refresh(Vec::new(), later + Duration::from_millis(250));
    assert_eq!(list.message(), Some("wait"));
    assert_eq!(
        list.notice(),
        Some("The judge declined the prompt. Esc closes the message.")
    );
}

#[test]
fn should_show_that_the_judge_declined_from_the_judgment_read_after_the_entry_left() {
    let (mut list, later) = draft_on_dangerous();
    list.refresh(Vec::new(), later);
    assert_eq!(list.draft_entry_that_left(), Some("1-1"));
    assert_eq!(
        list.notice(),
        Some("The prompt left the queue. Esc closes the message.")
    );
    list.show_judgment_of_left_draft(None);
    assert_eq!(
        list.notice(),
        Some("The prompt left the queue. Esc closes the message.")
    );
    list.show_judgment_of_left_draft(Some(Judgment {
        state: declined(),
        at: VERDICT_AT + 12_500,
    }));
    assert_eq!(list.message(), Some("wait"));
    assert_eq!(
        list.notice(),
        Some("The judge declined the prompt. Esc closes the message.")
    );
}

#[test]
fn should_animate_while_decline_fills_and_buttons_show() {
    let (mut list, later) = refreshed(vec![with_state(dangerous())]);
    assert!(!list.animates());
    draw_at(&mut list, 5_000, later);
    assert!(list.animates());
    draw_at(&mut list, 12_500, later);
    assert!(!list.animates());
    let (mut capped, later) = refreshed(vec![with_state(JudgeState::Judged(GivenVerdict {
        verdict: Verdict::Capped,
        reason: String::new(),
        summary: String::new(),
    }))]);
    draw_at(&mut capped, 5_000, later);
    assert!(!capped.animates());
}
