mod list_screen;

use std::{
    fmt::Write,
    time::{Instant, UNIX_EPOCH},
};

use approval_queue::list_state::ListState;
use list_screen::{assert_shows, buffer_of, lines_of, listed};
use serde_json::json;

const DRAWS: u32 = 20;

#[test]
fn should_draw_a_large_entry_and_report_the_time_of_one_draw() {
    let content = (0..20_000).fold(String::new(), |mut content, number| {
        let _ = writeln!(content, "line {number} of the file with some text in it");
        content
    });
    let large = listed(
        "1-1",
        "agent",
        "Write",
        &json!({ "file_path": "/home/agent/x.txt", "content": content }),
        None,
    );
    let mut state = ListState::default();
    state.refresh(list_screen::prompts(vec![large]), Instant::now());
    let first = buffer_of(&state, 160, 50, UNIX_EPOCH).0;
    assert_shows(&lines_of(&first), "line 0 of the file with some text in it");
    let start = Instant::now();
    for _ in 0..DRAWS {
        let _ = buffer_of(&state, 160, 50, UNIX_EPOCH);
    }
    println!(
        "content bytes {}, one draw: {:?}",
        content.len(),
        start.elapsed() / DRAWS
    );
}
