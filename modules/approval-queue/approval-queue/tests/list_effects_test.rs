mod effects_screen;
mod list_screen;

use std::collections::HashMap;

use approval_queue::{
    action::Response as Answer,
    effects::{FLASH_MILLIS, SLIDE_IN_MILLIS, TITLE_WAVE_MILLIS},
    float_in_sound::FloatInSound,
    float_ins::{FLOAT_IN_LANDING_MILLIS, FLOAT_IN_SLIDE_MILLIS, FLOAT_IN_SWAP_MILLIS},
    judge_lines::Verdict,
    judge_state::JudgeState,
    list_effects::ListEffects,
    verdict_badge::{Badge, BadgeFrame},
};
use command_center_api::{Prompt, ReadStatus};
use effects_screen::{given, in_review, judged};

fn prompt_with(id: &str, state: JudgeState) -> Prompt {
    effects_screen::prompt_with(id, state)
        .prompt(ReadStatus::Initial)
        .unwrap()
}

const AT: u64 = 1_000_000;

fn noted(before: &[Prompt], after: &[Prompt]) -> ListEffects {
    let mut effects = ListEffects::default();
    effects.note(before, &HashMap::new(), AT - 1_000);
    effects.note(after, &HashMap::new(), AT);
    effects
}

#[test]
fn should_start_no_effect_at_the_first_read() {
    let entries = [
        prompt_with("1-1", judged(Verdict::Dangerous)),
        prompt_with("2-1", in_review(3)),
    ];
    let mut effects = ListEffects::default();
    effects.note(&entries, &HashMap::new(), AT);
    assert_eq!(effects.float_ins().shown(AT).count(), 0);
    assert_eq!(
        effects.badge_frame("1-1", Badge::Dangerous, AT),
        BadgeFrame::Rest(Badge::Dangerous)
    );
    assert_eq!(effects.message_flash_elapsed("2-1", AT), None);
    assert!(!effects.animates(&entries[..1], AT));
}

#[test]
fn should_animate_a_new_verdict_until_its_badge_and_its_event_rest() {
    let after = [prompt_with("1-1", judged(Verdict::Capped))];
    let effects = noted(&[prompt_with("1-1", in_review(0))], &after);
    let rest = AT + (SLIDE_IN_MILLIS).max(FLOAT_IN_SLIDE_MILLIS + FLOAT_IN_LANDING_MILLIS);
    assert!(effects.animates(&after, AT));
    assert!(effects.animates(&after, rest - 1));
    assert!(!effects.animates(&after, rest));
}

#[test]
fn should_swap_the_event_of_an_answered_prompt_and_keep_its_badge_at_rest() {
    let entries = [prompt_with("1-1", judged(Verdict::Suspicious))];
    let mut effects = noted(&[prompt_with("1-1", in_review(0))], &entries);
    let answered = HashMap::from([("1-1".to_owned(), Answer::ALLOW)]);
    let answered_at = AT + 1_000;
    effects.note(&entries, &answered, answered_at);
    assert_eq!(
        effects.badge_frame("1-1", Badge::Suspicious, answered_at),
        BadgeFrame::Rest(Badge::Suspicious)
    );
    let shown: Vec<(Badge, u64)> = effects
        .float_ins()
        .shown(answered_at)
        .map(|item| (item.event, item.updated_at_millis))
        .collect();
    assert_eq!(shown, [(Badge::Approved, answered_at)]);
    let rest = answered_at + FLOAT_IN_SWAP_MILLIS;
    assert!(effects.animates(&entries, rest - 1));
    assert!(!effects.animates(&entries, rest));
}

#[test]
fn should_float_in_the_decline_of_the_judge_that_it_reads_for_a_prompt_that_left() {
    let dangerous = [prompt_with("1-1", judged(Verdict::Dangerous))];
    let mut effects = noted(&dangerous, &dangerous);
    assert_eq!(effects.entries_that_left(&dangerous), Vec::<String>::new());
    assert_eq!(effects.entries_that_left(&[]), ["1-1"]);
    let left_at = AT + 12_500;
    let not_declined = prompt_with("1-1", judged(Verdict::Dangerous)).details.judge;
    effects.note_judgment_of_left_entry("1-1", &not_declined.unwrap(), left_at);
    assert_eq!(effects.float_ins().shown(left_at).count(), 0);
    let declined = prompt_with(
        "1-1",
        JudgeState::DeclinedByJudge(given(Verdict::Dangerous)),
    );
    effects.note_judgment_of_left_entry("1-1", declined.details.judge.as_ref().unwrap(), left_at);
    effects.note(&[], &HashMap::new(), left_at);
    let shown: Vec<Badge> = effects
        .float_ins()
        .shown(left_at)
        .map(|item| item.event)
        .collect();
    assert_eq!(shown, [Badge::DeclinedByJudge]);
    effects.note(&[], &HashMap::new(), left_at + FLOAT_IN_SLIDE_MILLIS);
    let sounds = effects.take_sounds();
    assert_eq!(sounds.len(), 1);
    assert_eq!(sounds[0].sound, FloatInSound::Thud);
}

#[test]
fn should_float_in_no_second_decline_of_the_judge_that_the_list_saw_before_the_prompt_left() {
    let declined = [prompt_with(
        "1-1",
        JudgeState::DeclinedByJudge(given(Verdict::Dangerous)),
    )];
    let mut effects = noted(&[prompt_with("1-1", judged(Verdict::Dangerous))], &declined);
    assert_eq!(effects.float_ins().shown(AT).count(), 1);
    let left_at = AT + 20_000;
    effects.note_judgment_of_left_entry(
        "1-1",
        declined[0].details.judge.as_ref().unwrap(),
        left_at,
    );
    assert_eq!(effects.float_ins().shown(left_at).count(), 0);
}

#[test]
fn should_flash_once_for_each_new_message_count() {
    let after = [prompt_with("1-1", in_review(2))];
    let mut effects = noted(&[prompt_with("1-1", in_review(1))], &after);
    assert_eq!(effects.message_flash_elapsed("1-1", AT + 10), Some(10));
    assert_eq!(
        effects.message_flash_elapsed("1-1", AT + FLASH_MILLIS),
        None
    );
    effects.note(&after, &HashMap::new(), AT + 500);
    assert_eq!(effects.message_flash_elapsed("1-1", AT + 500), None);
}

#[test]
fn should_pop_a_title_that_changed_and_animate_a_pending_one() {
    let mut before = prompt_with("1-1", JudgeState::NoJudge);
    before.details.title_pending = true;
    let mut after = before.clone();
    after.details.title = Some("Push one commit".to_owned());
    after.details.title_pending = false;
    let effects = noted(std::slice::from_ref(&before), std::slice::from_ref(&after));
    assert_eq!(effects.title_wave_elapsed("1-1", AT), Some(0));
    assert_eq!(
        effects.title_wave_elapsed("1-1", AT + TITLE_WAVE_MILLIS),
        None
    );
    assert!(!effects.animates(std::slice::from_ref(&after), AT + TITLE_WAVE_MILLIS));
    assert!(effects.animates(&[before], AT + TITLE_WAVE_MILLIS));
}

#[test]
fn should_forget_the_effects_of_a_prompt_that_left() {
    let mut effects = noted(
        &[prompt_with("1-1", in_review(0))],
        &[prompt_with("1-1", judged(Verdict::Capped))],
    );
    effects.note(&[], &HashMap::new(), AT + 1);
    assert_eq!(
        effects.badge_frame("1-1", Badge::Safe, AT + 1),
        BadgeFrame::Rest(Badge::Safe)
    );
    assert_eq!(effects.float_ins().shown(AT + 1).count(), 1);
}
