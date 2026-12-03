mod list_state_setup;

use std::time::Instant;

use approval_queue::{action::Action, key::Key};
use list_state_setup::{milliseconds, state_with};

#[test]
fn should_quit_on_q_after_the_typed_text_stopped() {
    let start = Instant::now();
    let mut state = state_with(&["1-1"], start);
    assert_eq!(state.press(Key::Character('x'), start), None);
    assert_eq!(
        state.press(Key::Character('q'), start + milliseconds(999)),
        None
    );
    assert_eq!(
        state.notice(),
        Some("Too early. Press the key after 1 second without a key.")
    );
    assert_eq!(
        state.press(Key::Character('q'), start + milliseconds(1998)),
        None
    );
    assert_eq!(
        state.press(Key::Character('q'), start + milliseconds(2998)),
        Some(Action::Quit)
    );
}
