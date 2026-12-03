mod list_screen;

use approval_queue::{
    answer::MAX_MESSAGE_CHARS, key::Key, list_state::ListState, listed_entry::ListedEntry,
};
use list_screen::{drawn_at_size, push, question_prompt, state_with};

const LAST_MESSAGE_LINE: &str =
    "│word word word word word word word word word word word ENDS                   │";

fn with_kept_message(entry: ListedEntry) -> ListState {
    let (mut state, later) = state_with(vec![entry]);
    let message = format!("START {}ENDS", "word ".repeat(98));
    assert_eq!(message.chars().count(), MAX_MESSAGE_CHARS);
    state.press(Key::Character('m'), later);
    state.paste(&message, later);
    state.press(Key::Enter, later);
    assert_eq!(state.kept_message(), Some(message.as_str()));
    state
}

#[test]
fn should_draw_the_buttons_on_the_last_three_lines_of_the_pane_below_a_kept_message() {
    let state = with_kept_message(push());
    let full_line =
        "│word word word word word word word word word word word word word word word    │";
    assert_eq!(
        drawn_at_size(&state, 80, 30)[16..],
        [
            "│                                                                              │",
            "│Message: START word word word word word word word word word word word word    │",
            full_line,
            full_line,
            full_line,
            full_line,
            full_line,
            LAST_MESSAGE_LINE,
            "│                                                       ┏━━━──────┐ ┌─────────┐│",
            "│ m  Message                                            │ Approve │ │ Decline ││",
            "│                                                       └─────────┘ └─────────┘│",
            "└──────────────────────────────────────────────────────────────────────────────┘",
            "",
            "j/k select   PgUp/PgDn scroll   s/S mute pings 10 min/1 hour   u unmute   q quit",
        ]
    );
}

#[test]
fn should_draw_the_keys_on_the_last_line_of_a_small_pane_below_a_kept_message() {
    let state = with_kept_message(push());
    assert_eq!(
        drawn_at_size(&state, 80, 17)[9..15],
        [
            "│folder /home/agent/git/pont                                                   │",
            "│reason: Push to master                                                        │",
            "│Message: START word word word word word word word word word word word word    │",
            "│word word word word word word word word word word word word word word word    │",
            "│ a  Approve    d  Decline    m  Message                                       │",
            "└ lines below: 5, PgDn ───────────── message: 5 more lines, in a larger window ┘",
        ]
    );
}

#[test]
fn should_draw_the_keys_of_a_question_on_the_last_line_of_the_pane_below_a_kept_message() {
    let state = with_kept_message(question_prompt());
    let lines = drawn_at_size(&state, 80, 30);
    assert_eq!(
        lines[17..=19],
        [
            "│  2  ( ) luxon                                                                │",
            "│  t  an own answer as text                                                    │",
            "│Message: START word word word word word word word word word word word word    │",
        ]
    );
    assert_eq!(
        lines[25..28],
        [
            LAST_MESSAGE_LINE,
            "│ 1-9  Mark    t  Own answer    Enter  Next    d  Decline    m  Message        │",
            "└──────────────────────────────────────────────────────────────────────────────┘",
        ]
    );
}

#[test]
fn should_keep_the_keys_on_the_only_line_of_a_pane_of_one_line() {
    let state = with_kept_message(push());
    assert_eq!(
        drawn_at_size(&state, 80, 8)[3..6],
        [
            "┌ PERMISSION: Bash ────────────────────────────────────────────────────────────┐",
            "│ a  Approve    d  Decline    m  Message                                       │",
            "└ lines below: 9, PgDn ───────────── message: 7 more lines, in a larger window ┘",
        ]
    );
}
