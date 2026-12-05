mod effects_screen;
mod key_taps;
mod list_screen;

use approval_queue::{
    answer::Answer,
    float_in_sound::{FloatInSound, SoundRequest},
    float_ins::{FLOAT_IN_SLIDE_MILLIS, LATE_LANDING_SOUND_MILLIS},
    judge_lines::Verdict,
    key::Key,
};
use effects_screen::{NOW, in_review, judged, noted_state, prompt_with, renote};
use key_taps::answer_without_release;

fn sound(sound: FloatInSound, entry_id: &str) -> SoundRequest {
    SoundRequest {
        sound,
        entry_id: entry_id.to_owned(),
    }
}

#[test]
fn should_click_once_when_a_small_float_in_lands_and_thud_when_a_large_one_lands() {
    for (verdict, landing) in [
        (Verdict::Capped, FloatInSound::Click),
        (Verdict::Suspicious, FloatInSound::Click),
        (Verdict::Dangerous, FloatInSound::Thud),
    ] {
        let mut state = noted_state(vec![prompt_with("1-1", in_review(0))]);
        let judged_prompt = || vec![prompt_with("1-1", judged(verdict))];
        renote(&mut state, judged_prompt(), 0);
        assert_eq!(state.take_sounds(), [], "{verdict:?}");
        renote(&mut state, judged_prompt(), FLOAT_IN_SLIDE_MILLIS - 1);
        assert_eq!(state.take_sounds(), [], "{verdict:?}");
        renote(&mut state, judged_prompt(), FLOAT_IN_SLIDE_MILLIS);
        assert_eq!(state.take_sounds(), [sound(landing, "1-1")], "{verdict:?}");
        renote(&mut state, judged_prompt(), FLOAT_IN_SLIDE_MILLIS + 30);
        assert_eq!(state.take_sounds(), [], "{verdict:?}");
    }
}

#[test]
fn should_make_no_sound_for_a_verdict_of_the_first_read_or_a_swap() {
    let mut state = noted_state(vec![prompt_with("1-1", judged(Verdict::Capped))]);
    renote(
        &mut state,
        vec![prompt_with("1-1", judged(Verdict::Capped))],
        FLOAT_IN_SLIDE_MILLIS,
    );
    assert_eq!(state.take_sounds(), []);
    let mut state = noted_state(vec![prompt_with("1-1", in_review(0))]);
    let judged_prompt = || vec![prompt_with("1-1", judged(Verdict::Capped))];
    renote(&mut state, judged_prompt(), 0);
    renote(&mut state, judged_prompt(), FLOAT_IN_SLIDE_MILLIS);
    assert_eq!(state.take_sounds(), [sound(FloatInSound::Click, "1-1")]);
    let later = NOW + FLOAT_IN_SLIDE_MILLIS + 1_000;
    let pressed_at = std::time::Instant::now();
    assert!(answer_without_release(&mut state, Key::Character('a'), pressed_at).is_some());
    assert_eq!(state.answer_of("1-1"), Some(&Answer::ALLOW));
    state.note_effects(later);
    state.note_effects(later + FLOAT_IN_SLIDE_MILLIS);
    assert_eq!(state.take_sounds(), []);
}

#[test]
fn should_drop_the_sound_of_a_landing_that_the_list_noted_too_late() {
    let mut state = noted_state(vec![prompt_with("1-1", in_review(0))]);
    let judged_prompt = || vec![prompt_with("1-1", judged(Verdict::Capped))];
    renote(&mut state, judged_prompt(), 0);
    renote(
        &mut state,
        judged_prompt(),
        FLOAT_IN_SLIDE_MILLIS + LATE_LANDING_SOUND_MILLIS,
    );
    assert_eq!(state.take_sounds(), []);
}

#[test]
fn should_name_a_freedesktop_theme_sound_for_each_float_in_sound() {
    assert_eq!(FloatInSound::Click.event_id(), "audio-volume-change");
    assert_eq!(FloatInSound::Thud.event_id(), "dialog-warning");
}

#[test]
fn should_read_back_the_datagram_of_a_sound_and_refuse_other_datagrams() {
    for request in [
        sound(FloatInSound::Click, "1795000000123-4"),
        sound(FloatInSound::Thud, "1-1"),
    ] {
        assert_eq!(
            SoundRequest::of_datagram(&request.to_datagram()),
            Some(request)
        );
    }
    for datagram in [
        &b"click"[..],
        b"click ",
        b"bang 1-1",
        b"click 1-1 2",
        b"click ../x",
        b"\xff 1-1",
    ] {
        assert_eq!(SoundRequest::of_datagram(datagram), None, "{datagram:?}");
    }
}
