mod list_screen;

use std::{slice, time::UNIX_EPOCH};

use approval_queue::{key::Key, queue_units::START_COMMAND};
use list_screen::{
    assert_shows, buffer_of, drawn, drawn_at_size, drawn_at_width, lines_of, listed, long_command,
    push, question_prompt, screen, screen_as_the_list_draws_it, state_with, text_of_the_pane,
};
use serde_json::json;

#[test]
fn should_show_the_selected_prompt_in_full() {
    let (state, _) = state_with(vec![push()]);
    let lines = screen(&state, 5);
    for part in [
        " PERMISSION: Bash ",
        "user agent   host claude-code   mode auto",
        "session 0a1b",
        "folder /home/agent/git/pont",
        "reason: Push to master",
        "││Bash git push origin 1a2b:master ",
        "command: git push origin 1a2b:master",
        "timeout: 5000",
        " m  Message",
        "│ Approve │ │ Decline │",
        "j/k select   PgUp/PgDn scroll   s/S mute pings 10 min/1 hour   u unmute   q quit",
    ] {
        assert_shows(&lines, part);
    }
}

#[test]
fn should_show_how_to_start_the_queue_while_it_is_stopped() {
    let (mut state, _) = state_with(Vec::new());
    state.show_queue_stopped(true);
    for (width, height) in [(110, 24), (80, 8), (40, 16)] {
        let lines = drawn_at_size(&state, width, height);
        assert_shows(&lines, "└ queue stopped ");
        let words = lines
            .iter()
            .map(|line| text_of_the_pane(slice::from_ref(line)))
            .collect::<Vec<_>>()
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            words.contains(START_COMMAND),
            "{width}x{height}:\n{}",
            lines.join("\n")
        );
    }
    let lines = screen(&state, 5);
    assert!(text_of_the_pane(&lines).contains("The command above starts the queue."));
    assert!(!lines.iter().any(|line| line.contains("││No prompt waits")));
    state.show_queue_stopped(false);
    let lines = screen(&state, 5);
    assert!(!lines.iter().any(|line| line.contains("stopped")));
    assert_shows(&lines, "││No prompt waits");
}

#[test]
fn should_show_the_message_while_the_owner_types_it() {
    let (mut state, later) = state_with(vec![push()]);
    state.press(Key::Character('m'), later);
    for character in "Use a branch".chars() {
        state.press(Key::Character(character), later);
    }
    let lines = screen(&state, 5);
    assert_shows(&lines, "│Message: Use a branch_");
    assert_shows(
        &lines,
        "Enter or Esc keeps the message for the answer to this prompt",
    );
    state.press(Key::Enter, later);
    let lines = screen(&state, 5);
    assert_shows(&lines, "│Message: Use a branch ");
    assert_shows(&lines, "j/k select");
}

#[test]
fn should_show_each_character_of_a_long_kept_message() {
    let (mut state, later) = state_with(vec![push()]);
    state.press(Key::Character('m'), later);
    let long: String = "START"
        .chars()
        .chain((0..490).map(|index| if index % 7 == 0 { ' ' } else { 'x' }))
        .chain("END".chars())
        .collect();
    state.paste(&long, later);
    state.press(Key::Enter, later);
    for (width, height) in [(80, 30), (120, 24)] {
        let lines = drawn_at_size(&state, width, height);
        let pane: String = text_of_the_pane(&lines).split_whitespace().collect();
        let message: String = long.split_whitespace().collect();
        assert!(pane.contains(&format!("Message:{message}")), "{width}");
        assert_shows(&lines, "│ Approve │");
    }
}

#[test]
fn should_count_the_lines_of_a_message_that_a_small_pane_does_not_show() {
    let (mut state, later) = state_with(vec![push()]);
    state.press(Key::Character('m'), later);
    state.paste(&format!("START {}END", "word ".repeat(98)), later);
    let typed = drawn_at_size(&state, 80, 10);
    assert_shows(&typed, "END_");
    assert_shows(&typed, " message: 6 more lines, in a larger window ");
    state.press(Key::Enter, later);
    let kept = drawn_at_size(&state, 80, 10);
    assert_shows(&kept, "│Message: START");
    assert_shows(&kept, " message: 6 more lines, in a larger window ");
    assert_shows(&kept, " a  Approve");
    let whole = drawn_at_size(&state, 80, 40);
    assert!(!whole.iter().any(|line| line.contains("more lines, in a")));
}

#[test]
fn should_leave_4_lines_for_the_prompt_with_a_long_kept_message_with_and_without_buttons() {
    let (mut state, later) = state_with(vec![push()]);
    state.press(Key::Character('m'), later);
    state.paste(&format!("START {}END", "word ".repeat(98)), later);
    state.press(Key::Enter, later);
    for (height, shows_buttons) in [(18, true), (17, false)] {
        let (buffer, drawn_pane) = buffer_of(&state, 80, height, UNIX_EPOCH);
        let lines = lines_of(&buffer);
        assert_eq!(drawn_pane.shows_buttons, shows_buttons, "{height}");
        for line in [
            "│user agent   host claude-code   mode auto",
            "│session 0a1b",
            "│folder /home/agent/git/pont",
            "│reason: Push to master",
            "│Message: START word",
        ] {
            assert_shows(&lines, line);
        }
        let keys = if shows_buttons {
            "│ Approve │"
        } else {
            " a  Approve"
        };
        assert_shows(&lines, keys);
    }
}

#[test]
fn should_show_each_wide_character_of_a_message() {
    let (mut state, later) = state_with(vec![push()]);
    state.press(Key::Character('m'), later);
    state.paste(&format!("{}END", "中".repeat(100)), later);
    state.press(Key::Enter, later);
    let lines = drawn_at_width(&state, 5, 80).0;
    let shown = lines.join("").matches('中').count();
    assert_eq!(shown, 100);
    assert_shows(&lines, "END");
}

#[test]
fn should_show_the_kept_message_only_with_its_prompt() {
    let other = listed("2-1", "agent", "Bash", &json!({ "command": "ls" }), None);
    let (mut state, later) = state_with(vec![push(), other]);
    state.press(Key::Character('m'), later);
    state.press(Key::Character('x'), later);
    state.press(Key::Enter, later);
    assert_shows(&screen(&state, 5), "Message: x");
    state.press(Key::Down, later);
    let lines = screen(&state, 5);
    assert!(!lines.iter().any(|line| line.contains("Message:")));
}

#[test]
fn should_show_the_later_lines_of_the_selected_prompt_after_a_scroll() {
    let (mut state, later) = state_with(vec![long_command()]);
    let top = screen_as_the_list_draws_it(&mut state);
    assert_shows(&top, "│  line 1 ");
    assert!(!top.iter().any(|line| line.contains("line 25")));
    state.press(Key::PageDown, later);
    state.press(Key::PageDown, later);
    let scrolled = screen_as_the_list_draws_it(&mut state);
    assert_shows(&scrolled, "│  line 25");
    assert!(!scrolled.iter().any(|line| line.contains("│  line 1 ")));
}

#[test]
fn should_count_the_lines_above_and_below_the_pane_of_the_selected_prompt() {
    let (mut state, later) = state_with(vec![long_command()]);
    assert_eq!(drawn(&state, 5).1.scroll_limit, 32);
    let top = screen_as_the_list_draws_it(&mut state);
    assert_shows(&top, " lines below: 32, PgDn ");
    assert!(!top.iter().any(|line| line.contains("lines above")));
    state.press(Key::PageDown, later);
    state.press(Key::PageDown, later);
    let middle = screen_as_the_list_draws_it(&mut state);
    assert_shows(&middle, " lines above: 20, PgUp ");
    assert_shows(&middle, " lines below: 12, PgDn ");
    state.press(Key::PageDown, later);
    state.press(Key::PageDown, later);
    let end = screen_as_the_list_draws_it(&mut state);
    assert_shows(&end, " lines above: 32, PgUp ");
    assert_shows(&end, "│  line 40");
    assert!(!end.iter().any(|line| line.contains("lines below")));
}

#[test]
fn should_count_the_lines_that_one_long_line_takes_in_the_pane() {
    let wide = listed(
        "1-1",
        "agent",
        "Bash",
        &json!({ "command": format!("{}end", "word ".repeat(600)) }),
        None,
    );
    let (mut state, later) = state_with(vec![wide]);
    let top = screen_as_the_list_draws_it(&mut state);
    assert_shows(&top, " lines below: ");
    assert!(!top.iter().any(|line| line.contains("end")));
    for _ in 0..10 {
        state.press(Key::PageDown, later);
        screen_as_the_list_draws_it(&mut state);
    }
    let end = screen_as_the_list_draws_it(&mut state);
    assert_shows(&end, "word end");
    assert!(!end.iter().any(|line| line.contains("lines below")));
}

#[test]
fn should_show_a_prompt_that_fits_its_pane_without_line_counts() {
    let (mut state, later) = state_with(vec![push()]);
    assert_eq!(drawn(&state, 5).1.scroll_limit, 0);
    state.press(Key::PageDown, later);
    let lines = screen_as_the_list_draws_it(&mut state);
    assert_shows(&lines, "user agent");
    assert!(!lines.iter().any(|line| line.contains("lines ")));
}

#[test]
fn should_show_the_last_lines_of_a_prompt_for_a_scroll_past_its_end() {
    let (mut state, later) = state_with(vec![long_command()]);
    state.limit_scroll(100);
    for _ in 0..5 {
        state.press(Key::PageDown, later);
    }
    let lines = screen(&state, 5);
    assert_shows(&lines, " lines above: 32, PgUp ");
    assert_shows(&lines, "│  line 40");
}

#[test]
fn should_show_each_key_in_a_terminal_of_80_columns() {
    let (state, _) = state_with(vec![push()]);
    let lines = drawn_at_width(&state, 5, 80).0;
    for key in [
        "│ Approve │",
        "│ Decline │",
        " m  Message",
        "j/k select",
        "PgUp/PgDn scroll",
        "s/S mute pings 10 min/1 hour",
        "u unmute",
        "q quit",
    ] {
        assert_shows(&lines, key);
    }
}

#[test]
fn should_show_the_current_question_with_its_options_by_number() {
    let (state, _) = state_with(vec![question_prompt()]);
    let lines = drawn_at_width(&state, 5, 80).0;
    for part in [
        "│Question 1 of 2: Library",
        "│Which library\\u{1b}?",
        "│  1  ( ) date-fns: small",
        "│  2  ( ) luxon ",
        "│  t  an own answer as text",
        " 1-9  Mark    t  Own answer    Enter  Next    d  Decline    m  Message",
    ] {
        assert_shows(&lines, part);
    }
    assert!(!lines.iter().any(|line| line.contains("questions:")));
    assert!(!lines.iter().any(|line| line.contains("Answers so far")));
    assert!(!lines.iter().any(|line| line.contains("Approve")));
}

#[test]
fn should_show_the_picked_options_and_the_answers_so_far_of_a_question() {
    let (mut state, later) = state_with(vec![question_prompt()]);
    state.press(Key::Character('2'), later);
    assert_shows(&drawn_at_width(&state, 5, 80).0, "│  2  (x) luxon");
    state.press(Key::Enter, later);
    state.press(Key::Character('2'), later);
    let (lines, drawn_pane) = drawn_at_width(&state, 5, 80);
    for part in [
        "│Question 2 of 2: Features",
        "│  1  [ ] zones",
        "│  2  [x] locales",
        " 1-9  Mark    t  Own answer    Enter  Send    d  Decline    m  Message",
    ] {
        assert_shows(&lines, part);
    }
    state.show_drawn_pane(drawn_pane, later);
    state.press(Key::PageDown, later);
    let lines = drawn_at_width(&state, 5, 80).0;
    assert_shows(&lines, "│Answers so far, Esc goes back:");
    assert_shows(&lines, "│  Which library\\u{1b}?: luxon");
}

#[test]
fn should_show_the_own_answer_to_a_question_while_the_owner_types_it() {
    let (mut state, later) = state_with(vec![question_prompt()]);
    state.press(Key::Character('t'), later);
    state.press(Key::Character('x'), later);
    let lines = drawn_at_width(&state, 5, 80).0;
    assert_eq!(lines[22], "Own answer: x_");
    assert_eq!(
        lines[23],
        "Enter keeps the own answer   Esc closes the text"
    );
    state.press(Key::Enter, later);
    assert_shows(&drawn_at_width(&state, 5, 80).0, "│  t  own answer: x");
}

#[test]
fn should_show_a_question_prompt_that_the_list_cannot_answer_as_its_input() {
    let odd = listed(
        "1-1",
        "agent",
        "AskUserQuestion",
        &json!({ "questions": [] }),
        None,
    );
    let (state, _) = state_with(vec![odd]);
    let lines = drawn_at_width(&state, 5, 80).0;
    assert_shows(&lines, "│questions: []");
    assert_shows(&lines, "│ Approve │ │ Decline │");
}
