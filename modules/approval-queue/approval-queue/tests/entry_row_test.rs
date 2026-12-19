mod list_screen;

use std::time::{Duration, UNIX_EPOCH};

use approval_queue::{
    judge_lines::{GivenVerdict, Verdict},
    judge_state::{JudgeState, Judgment},
    key::Key,
    list_state::SAME_KEY_WINDOW,
    list_view,
};
use list_screen::{
    RECEIVED, assert_shows, colors_of, drawn_at_width, listed, marks_with_modifier, push, screen,
    state_with,
};
use ratatui::{
    Terminal,
    backend::TestBackend,
    style::{Color, Modifier},
};
use serde_json::json;

#[test]
fn should_show_each_waiting_prompt_as_an_entry_with_its_kind_title_and_details() {
    let write = listed(
        "2-1",
        "alex",
        "Write",
        &json!({ "file_path": "/home/alex/notes.md", "content": "text" }),
        None,
    );
    let (state, _) = state_with(vec![push(), write]);
    let lines = screen(&state, 125);
    assert_shows(&lines, " approval-queue: 2 waiting ");
    let kinds: Vec<&String> = lines
        .iter()
        .filter(|line| line.starts_with("│PERMISSION") && line.contains(" 2m││"))
        .collect();
    assert_eq!(kinds.len(), 2, "{}", lines.join("\n"));
    assert_shows(&lines, "│Bash git push origin 1a2b:master ");
    assert_shows(&lines, "│agent  Bash  pont  0a1b ");
    assert_shows(&lines, "│Write /home/alex/notes.md ");
    assert_shows(&lines, "│alex  Write  pont  0a1b ");
}

#[test]
fn should_show_only_the_selected_entry_reversed() {
    let second = listed("1-2", "agent", "Bash", &json!({ "command": "ls" }), None);
    let (mut state, later) = state_with(vec![push(), second]);
    state.press(Key::Down, later);
    let mut terminal = Terminal::new(TestBackend::new(110, 24)).unwrap();
    terminal
        .draw(|frame| {
            let window = frame.area();
            list_view::draw(
                frame,
                window,
                &state,
                UNIX_EPOCH + Duration::from_secs(RECEIVED),
                RECEIVED * 1000,
            );
        })
        .unwrap();
    let buffer = terminal.backend().buffer();
    let is_reversed = |row| buffer[(1, row)].modifier.contains(Modifier::REVERSED);
    let reversed: Vec<u16> = (0..24).filter(|row| is_reversed(*row)).collect();
    assert_eq!(reversed, [5, 6, 7]);
}

#[test]
fn should_not_draw_the_wait_over_the_kind_in_a_narrow_list() {
    let (state, _) = state_with(vec![push()]);
    let narrow = drawn_at_width(&state, 5, 14).0;
    assert_shows(&narrow, "│PERMISSION  │");
    let wide = drawn_at_width(&state, 5, 15).0;
    assert_shows(&wide, "│PERMISSION 5s│");
}

#[test]
fn should_show_the_age_in_its_largest_whole_unit() {
    let (state, _) = state_with(vec![push()]);
    for (seconds, age) in [
        (0, "0s"),
        (59, "59s"),
        (60, "1m"),
        (3599, "59m"),
        (3600, "1h"),
        (86_399, "23h"),
        (86_400, "1d"),
    ] {
        assert_shows(&screen(&state, seconds), &format!("  {age}││"));
    }
}

#[test]
fn should_show_the_answer_in_place_of_the_age() {
    for (key, shown) in [('a', "approved"), ('d', "declined")] {
        let (mut state, later) = state_with(vec![push()]);
        state.press(Key::Character(key), later);
        assert!(state.due_answer(later + SAME_KEY_WINDOW).is_some());
        assert_shows(&screen(&state, 5), "  pending││");
        state.confirm_answer("1-1");
        assert_shows(&screen(&state, 5), &format!("  {shown}││"));
    }
}

#[test]
fn should_mark_the_name_of_a_user_that_the_service_did_not_verify() {
    let mut prompt = push();
    prompt.entry.user_is_verified = false;
    let (state, _) = state_with(vec![prompt]);
    let lines = screen(&state, 5);
    assert_shows(&lines, "│?agent  Bash  pont  0a1b ");
    assert_shows(&lines, "user ?agent   host claude-code");
}

#[test]
fn should_show_the_start_of_a_long_session_id_in_the_row_and_the_whole_id_below() {
    let mut prompt = push();
    prompt.entry.session = "0a1b2c3d-0000-4000-8000-000000000001".to_owned();
    let (state, _) = state_with(vec![prompt]);
    let lines = screen(&state, 5);
    assert_shows(&lines, "│agent  Bash  pont  0a1b2c3d ");
    assert_shows(&lines, "session 0a1b2c3d-0000-4000-8000-000000000001");
}

#[test]
fn should_mark_a_verdict_with_its_own_calm_text_and_colors_in_the_list_and_the_pane() {
    let marks = [
        (Verdict::Capped, " safe ", (Color::Black, Color::Green), 19),
        (
            Verdict::Suspicious,
            " suspicious ",
            (Color::Black, Color::Yellow),
            25,
        ),
        (
            Verdict::Dangerous,
            " dangerous ",
            (Color::White, Color::Red),
            24,
        ),
    ];
    for (verdict, text, colors, first_width) in marks {
        let mut prompt = push();
        prompt.entry.judge = Some(Judgment {
            state: JudgeState::Judged(GivenVerdict {
                verdict,
                reason: String::new(),
                summary: String::new(),
            }),
            at: 0,
        });
        prompt.entry.title = Some(
            "Push the commit of the release branch to the master branch of origin with tags"
                .repeat(2),
        );
        let (state, _) = state_with(vec![prompt]);
        assert_eq!(colors_of(&state, text), [colors, colors], "{text}");
        assert_eq!(
            marks_with_modifier(&state, text, Modifier::REVERSED),
            0,
            "{text}"
        );
        assert_eq!(
            marks_with_modifier(&state, text, Modifier::BOLD),
            0,
            "{text}"
        );
        let narrow = drawn_at_width(&state, 5, first_width).0;
        assert_shows(&narrow, "PERMISSION");
        assert_shows(&narrow, text);
        let narrower = drawn_at_width(&state, 5, first_width - 1).0.join("\n");
        assert!(narrower.contains("PERMISSION"), "{narrower}");
        assert!(
            !narrower
                .lines()
                .any(|line| line.contains(text.trim()) && !line.contains("judge: ")),
            "{narrower}"
        );
    }
    let (state, _) = state_with(vec![push()]);
    for (_, text, _, _) in marks {
        assert_eq!(colors_of(&state, text), [], "{text}");
    }
}
