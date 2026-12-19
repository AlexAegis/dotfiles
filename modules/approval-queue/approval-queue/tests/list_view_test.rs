mod list_screen;

use std::time::{Duration, Instant, UNIX_EPOCH};

use approval_queue::{
    command_center_page::CommandCenterPage,
    command_center_view,
    key::Key,
    list_state::ListState,
    list_view,
    listed_entry::ListedEntry,
    session_state::{Activity, ListedSession, SessionState},
};
use list_screen::{
    RECEIVED, assert_shows, drawn_at_width, lines_of, listed, push, screen, state_with,
};
use ratatui::{Terminal, backend::TestBackend};
use serde_json::json;

#[test]
fn should_draw_at_each_small_size_without_a_panic() {
    let entries: Vec<ListedEntry> = (1..=9)
        .map(|number| {
            listed(
                &format!("1-{number}"),
                "agent",
                "Bash",
                &json!({ "command": "ls" }),
                None,
            )
        })
        .collect();
    for (count, has_message) in [(0, false), (1, false), (9, false), (9, true)] {
        let (mut state, later) = state_with(entries[..count].to_vec());
        for _ in 0..count {
            state.press(Key::Down, later);
        }
        if has_message {
            state.press(Key::Character('m'), later + Duration::from_secs(2));
            state.paste(&"long ".repeat(100), later + Duration::from_secs(2));
        }
        for width in 1..=110 {
            for height in 1..=12 {
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal
                    .draw(|frame| {
                        let window = frame.area();
                        list_view::draw(frame, window, &state, UNIX_EPOCH, 0);
                    })
                    .unwrap();
            }
        }
    }
}

#[test]
fn should_keep_the_selected_entry_in_view_and_count_the_entries_out_of_view() {
    let entries: Vec<ListedEntry> = (1..=9)
        .map(|number| {
            listed(
                &format!("1-{number}"),
                "agent",
                "Bash",
                &json!({ "command": format!("echo {number}") }),
                None,
            )
        })
        .collect();
    let (mut state, later) = state_with(entries);
    let top = screen(&state, 5);
    assert_shows(&top, "│Bash echo 1 ");
    assert_shows(&top, "│Bash echo 5 ");
    assert_shows(&top, " below: 4 ");
    assert!(!top.iter().any(|line| line.contains("above: ")));
    for _ in 0..8 {
        state.press(Key::Down, later);
    }
    let end = screen(&state, 5);
    assert!(end.iter().any(|line| line.starts_with("│Bash echo 5 ")));
    assert!(end.iter().any(|line| line.starts_with("│Bash echo 9 ")));
    assert_shows(&end, " above: 4 ");
    assert!(!end.iter().any(|line| line.contains("│Bash echo 4 ")));
    assert!(!end.iter().any(|line| line.contains("below: ")));
}

#[test]
fn should_put_the_list_above_the_selected_prompt_in_a_narrow_terminal() {
    let (state, _) = state_with(vec![push()]);
    let lines = drawn_at_width(&state, 5, 99).0;
    let list = lines
        .iter()
        .position(|line| line.starts_with("│PERMISSION"))
        .unwrap();
    let pane = lines
        .iter()
        .position(|line| line.starts_with("│user agent"))
        .unwrap();
    assert!(list < pane);
    let wide = drawn_at_width(&state, 5, 100).0;
    assert_shows(&wide, "││user agent");
}

#[test]
fn should_show_that_no_prompt_waits() {
    let (state, _) = state_with(Vec::new());
    let lines = screen(&state, 5);
    assert_shows(&lines, " approval-queue: 0 waiting ");
    assert_shows(&lines, "│No prompt waits");
    assert_shows(&lines, "││No prompt waits");
}

#[test]
fn should_hide_the_mute_while_the_queue_is_stopped() {
    let (mut state, _) = state_with(vec![push()]);
    state.show_mute(Some(UNIX_EPOCH + Duration::from_secs(RECEIVED + 5 + 3600)));
    state.show_queue_stopped(true);
    let lines = drawn_at_width(&state, 5, 100).0;
    assert_shows(&lines, "└ queue stopped ─");
    assert!(!lines.iter().any(|line| line.contains("muted")));
}

#[test]
fn should_keep_the_waiting_prompts_in_the_list_while_the_queue_is_stopped() {
    let (mut state, _) = state_with(vec![push()]);
    state.show_queue_stopped(true);
    let lines = screen(&state, 5);
    assert_shows(&lines, "└ queue stopped ");
    assert_shows(&lines, " approval-queue: 1 waiting ");
    assert_shows(&lines, "│PERMISSION");
}

#[test]
fn should_show_the_notice_above_the_keys() {
    let start = Instant::now();
    let mut state = ListState::default();
    state.refresh(list_screen::prompts(vec![push()]), start);
    state.press(Key::Character('q'), start);
    let lines = screen(&state, 5);
    assert_eq!(
        lines[22],
        "Too early. Press the key after 1 second without a key."
    );
    assert!(lines[23].starts_with("j/k select"));
}

#[test]
fn should_show_the_message_of_a_prompt_that_left_in_the_footer_and_in_no_pane() {
    let other = listed("2-1", "agent", "Bash", &json!({ "command": "ls" }), None);
    for left in [Vec::new(), vec![other]] {
        let (mut state, later) = state_with(vec![push()]);
        state.press(Key::Character('m'), later);
        state.press(Key::Character('x'), later);
        state.refresh(list_screen::prompts(left), later);
        let lines = screen(&state, 5);
        assert_eq!(lines[22], "Message: x_");
        assert_eq!(
            lines[23],
            "The prompt left the queue. Esc closes the message."
        );
        assert!(!lines[..22].iter().any(|line| line.contains("Message:")));
    }
}

#[test]
fn should_show_below_the_list_how_long_the_pings_are_muted() {
    let (mut state, _) = state_with(vec![push()]);
    state.show_mute(Some(UNIX_EPOCH + Duration::from_secs(RECEIVED + 5 + 541)));
    assert_shows(&screen(&state, 5), "└ pings muted for 10 min ");
    assert_shows(&screen(&state, 5 + 481), "└ pings muted for 1 min ");
    assert!(
        !screen(&state, 5 + 542)
            .iter()
            .any(|line| line.contains("muted"))
    );
}

fn session(id: &str, activity: Activity, since: u64, waits_for: &[&str]) -> ListedSession {
    ListedSession {
        session: id.to_owned(),
        state: SessionState {
            user: "agent".to_owned(),
            user_is_verified: false,
            host: "claude-code".to_owned(),
            folder: "/home/agent/git/pont".to_owned(),
            pid: 1,
            activity,
            activity_id: None,
            since,
            waits_for: waits_for.iter().map(|wait| (*wait).to_owned()).collect(),
            sent_at: 0,
        },
    }
}

#[test]
fn should_show_no_sessions_part_without_a_session() {
    let (state, _) = state_with(vec![push()]);
    assert!(
        !screen(&state, 0)
            .iter()
            .any(|line| line.contains("sessions:"))
    );
}

#[test]
fn should_show_each_session_with_its_lamp_and_the_idle_ones_first() {
    let (mut state, _) = state_with(vec![push()]);
    state.show_sessions(vec![
        session("aaaaaaaa-1", Activity::Active, RECEIVED - 5, &[]),
        session(
            "bbbbbbbb-2",
            Activity::Waiting,
            RECEIVED - 720,
            &["cargo test", "CI run"],
        ),
        session("cccccccc-3", Activity::Waiting, RECEIVED - 30, &["sleep"]),
        session("dddddddd-4", Activity::Idle, RECEIVED - 90, &[]),
    ]);
    let lines = screen(&state, 0);
    let part: Vec<&str> = lines
        .iter()
        .skip_while(|line| !line.contains(" sessions: 4 "))
        .skip(1)
        .take(4)
        .map(|line| line.split('│').nth(1).unwrap().trim_end())
        .collect();
    assert_eq!(
        part,
        [
            "[##] pont  idle 1m  ?agent  dddddddd",
            "[# ] pont  waits 12m: cargo test (+1)  ?ag",
            "[# ] pont  waits 30s: sleep  ?agent  ccccc",
            "[##] pont  active 5s  ?agent  aaaaaaaa",
        ]
    );
}

#[test]
fn should_keep_the_prompt_and_show_the_sessions_in_a_narrow_terminal() {
    let (mut state, _) = state_with(vec![push()]);
    state.show_sessions(vec![
        session("aaaaaaaa-1", Activity::Active, RECEIVED, &[]),
        session("bbbbbbbb-2", Activity::Waiting, RECEIVED - 300, &[]),
        session("cccccccc-3", Activity::Waiting, RECEIVED, &["a\nb"]),
        session("dddddddd-4", Activity::Idle, RECEIVED, &[]),
    ]);
    let lines = drawn_at_width(&state, 0, 80).0;
    assert_shows(&lines, "│Bash git push origin 1a2b:master ");
    assert_shows(&lines, "│agent  Bash  pont  0a1b ");
    for part in [
        "[##] pont  idle 0s  ?agent  dddddddd",
        "[# ] pont  waits 5m  ?agent  bbbbbbbb",
        "[# ] pont  waits 0s: a\\nb  ?agent  cccccccc",
        "[##] pont  active 0s  ?agent  aaaaaaaa",
    ] {
        assert_shows(&lines, part);
    }
}

#[test]
fn should_show_as_many_sessions_as_fit_and_count_the_rest() {
    let (mut state, _) = state_with(vec![push()]);
    state.show_sessions(
        (0..10)
            .map(|number| session(&format!("{number:02}"), Activity::Active, RECEIVED, &[]))
            .collect(),
    );
    for (width, height, shown) in [(120, 19, 6), (120, 30, 10), (80, 33, 10)] {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| {
                command_center_view::draw(frame, CommandCenterPage::Queue, &state, UNIX_EPOCH, 0);
            })
            .unwrap();
        let lines = lines_of(terminal.backend().buffer());
        let header = lines
            .iter()
            .position(|line| line.contains(" sessions: 10 "))
            .unwrap();
        assert_shows(&lines, "PERMISSION");
        for line in &lines[header + 1..=header + shown] {
            assert!(line.contains("[##]"), "{line}");
        }
        let (border, _) = lines[header + shown + 1].split_once('┘').unwrap();
        if shown == 6 {
            assert!(border.contains(" below: 4 "), "{border}");
        } else {
            assert!(!border.contains(" below: "), "{border}");
        }
    }
}
