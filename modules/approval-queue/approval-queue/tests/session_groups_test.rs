mod list_screen;
mod queue_folder_setup;

use std::{
    fs, process,
    time::{Duration, Instant, UNIX_EPOCH},
};

use approval_queue::{
    alerts::Alerts,
    command_center_page::CommandCenterPage,
    list_clock::ListClock,
    list_pass::list_pass,
    list_state::ListState,
    queue_folder::{MAX_SESSIONS_OF_USER, QueueFolder},
    session_state::{ListedSession, SessionReport},
};
use queue_folder_setup::queue;
use ratatui::{Terminal, backend::TestBackend};
use serde_json::json;
use tempfile::TempDir;

fn report(server: u32, state: &str, period: u32, now: u64) -> SessionReport {
    SessionReport::parse(
        &json!({
            "version": 1, "kind": "session", "host": "opencode", "user": "tester",
            "session": format!("ses_root-a-{server:032x}"), "folder": "/project",
            "pid": process::id(), "state": state, "sent_at": now * 1000,
            "activity_id": format!("{period:032x}")
        })
        .to_string(),
    )
    .unwrap()
}

fn only_row(queue: &QueueFolder) -> ListedSession {
    let rows = queue.sessions().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    rows.into_iter().next().unwrap()
}

#[test]
fn should_show_one_row_per_root_and_keep_separate_files_until_each_server_leaves() {
    let (runtime, queue) = queue();
    let mut first = report(1, "idle", 1, 1);
    let mut second = report(2, "idle", 2, 2);
    for i in 0..6 {
        for line in [&mut first, &mut second] {
            line.session = format!("ses_root-{i}-{}", line.activity_id.as_ref().unwrap());
            queue.report_session(line, 2, false).unwrap();
        }
    }
    for i in 0..4 {
        let mut line = report(3, "idle", 3, 3);
        line.host = "claude-code".to_owned();
        line.session = format!("session-{i}");
        line.activity_id = None;
        queue.report_session(&line, 3, false).unwrap();
    }
    let files = || {
        fs::read_dir(runtime.path().join("approval-queue/sessions"))
            .unwrap()
            .count()
    };
    assert_eq!(files(), 16);
    assert_eq!(queue.sessions().unwrap().len(), 10);
    for i in 0..6 {
        let mut line = report(1, "ended", 4, 4);
        line.session = format!("ses_root-{i}-{:032x}", 1);
        queue.report_session(&line, 4, false).unwrap();
    }
    assert_eq!(queue.sessions().unwrap().len(), 10);
    assert_eq!(files(), 10);
}

#[test]
fn should_charge_each_live_server_to_the_quota_and_prune_only_dead_records() {
    let (_runtime, queue) = queue();
    for server in 1..=u32::try_from(MAX_SESSIONS_OF_USER).unwrap() {
        queue
            .report_session(&report(server, "idle", 1, 1), 1, true)
            .unwrap();
    }
    assert!(
        queue
            .report_session(&report(0, "active", 2, 2), 2, true)
            .is_err()
    );
    let mut gone = report(1, "active", 3, 3);
    gone.pid = u32::MAX;
    queue.report_session(&gone, 3, true).unwrap();
    assert_eq!(only_row(&queue).state.activity.name(), "idle");
    queue
        .report_session(&report(0, "active", 2, 4), 4, true)
        .unwrap();
    assert_eq!(only_row(&queue).state.activity.name(), "active");
}

#[test]
fn should_group_only_period_reports_of_the_same_root_user_and_verification_status() {
    let (_runtime, queue) = queue();
    let add = |line: &SessionReport, verified| {
        queue.report_session(line, 1, verified).unwrap();
    };
    let idle = |server| report(server, "idle", 1, 1);
    add(&idle(1), true);
    add(&idle(2), true);
    add(&idle(3), false);
    let mut another = idle(4);
    another.user = "other".to_owned();
    add(&another, false);
    let mut legacy = idle(5);
    legacy.activity_id = None;
    add(&legacy, true);
    let mut other_host = idle(6);
    other_host.host = "other".to_owned();
    add(&other_host, true);
    for id in [
        "ses_root-a".to_owned(),
        format!("ses_root-a-{}", "A".repeat(32)),
        format!("ses_root-a-{}", "a".repeat(31)),
        format!("ses_root-a-{}", "a".repeat(33)),
        format!("ses_root-a-{}", "g".repeat(32)),
        format!("ses_root-b-{}", "a".repeat(32)),
    ] {
        let mut line = idle(7);
        line.session = id;
        add(&line, true);
    }
    assert_eq!(queue.sessions().unwrap().len(), 11);
}

#[test]
fn should_take_the_latest_report_of_the_winning_state_with_its_waits_and_timer() {
    let (_runtime, queue) = queue();
    for (server, state, time, folder) in [
        (1, "waiting", 30, "/first"),
        (2, "waiting", 20, "/second"),
        (3, "idle", 40, "/third"),
        (5, "open", 50, "/newest"),
    ] {
        let mut line = report(server, state, 1, time);
        line.folder = folder.to_owned();
        line.waits_for = vec![folder.to_owned()];
        queue.report_session(&line, time, true).unwrap();
    }
    let waiting = only_row(&queue).state;
    assert_eq!(waiting.activity.name(), "waiting");
    assert_eq!(waiting.folder, "/first");
    assert_eq!(waiting.waits_for, ["/first"]);
    assert_eq!(waiting.since, 30);
    queue
        .report_session(&report(4, "active", 1, 10), 10, true)
        .unwrap();
    let active = only_row(&queue).state;
    assert_eq!(active.activity.name(), "active");
    assert_eq!(active.since, 10);
    assert_eq!(active.waits_for, Vec::<String>::new());
}

#[test]
fn should_break_ties_by_storage_id_even_for_conflicting_idle_reports() {
    for (state, expected) in [("waiting", "waiting"), ("idle", "open")] {
        for order in [[1, 2], [2, 1]] {
            let (_runtime, queue) = queue();
            for server in order {
                let mut line = report(server, state, 1, 30);
                line.folder = if server == 1 { "/z" } else { "/a" }.to_owned();
                line.waits_for = vec![line.folder.clone()];
                queue.report_session(&line, 30, true).unwrap();
            }
            let row = only_row(&queue).state;
            assert_eq!(row.activity.name(), expected);
            assert_eq!(row.folder, "/a");
            if expected == "waiting" {
                assert_eq!(row.waits_for, ["/a"]);
            } else {
                assert_eq!(row.waits_for, Vec::<String>::new());
            }
        }
    }
}

#[test]
fn should_show_open_last_with_a_neutral_lamp_and_no_idle_timer() {
    let (_runtime, queue) = queue();
    for line in [report(1, "open", 1, 1), report(2, "idle", 1, 2)] {
        queue.report_session(&line, 2, true).unwrap();
    }
    let open = only_row(&queue);
    assert_eq!(open.state.activity.name(), "open");
    let mut active = report(3, "active", 1, 3);
    active.session = "another".to_owned();
    queue.report_session(&active, 3, true).unwrap();
    let mut state = ListState::default();
    state.show_sessions(queue.sessions().unwrap());
    let lines = list_screen::screen(&state, 0);
    let active = lines
        .iter()
        .position(|line| line.contains(" active "))
        .unwrap();
    assert!(lines[active + 1].contains("[  ] project  open  tester  ses_root"));
}

struct Watch {
    runtime: TempDir,
    alerts: Alerts,
    start: Instant,
}

impl Watch {
    fn new() -> Self {
        let (runtime, queue) = queue();
        Self {
            alerts: Alerts::new(queue, runtime.path().join("settings")),
            runtime,
            start: Instant::now(),
        }
    }

    fn send(&self, server: u32, state: &str, period: u32, now: u64) {
        self.alerts
            .queue()
            .report_session(&report(server, state, period, now), now, true)
            .unwrap();
    }

    fn refresh(&mut self, now: u64) -> (usize, Option<usize>) {
        let time = Duration::from_secs(now);
        let result = self
            .alerts
            .refresh(self.start + time, UNIX_EPOCH + time, true)
            .unwrap();
        (result.view.idle_sessions, result.pinged)
    }
}

#[test]
fn should_keep_the_group_timer_and_ping_across_membership_changes_before_and_after_a_ping() {
    let mut watch = Watch::new();
    watch.send(1, "idle", 1, 10);
    assert_eq!(watch.refresh(11), (0, None));
    watch.send(2, "idle", 2, 50);
    assert_eq!(watch.refresh(60), (0, None));
    watch.send(1, "ended", 3, 61);
    assert_eq!(watch.refresh(70), (1, Some(1)));
    watch.send(1, "idle", 4, 80);
    assert_eq!(watch.refresh(150), (1, None));
    watch.send(1, "ended", 5, 151);
    assert_eq!(watch.refresh(200), (1, None));
}

#[test]
fn should_keep_the_displayed_idle_start_when_the_original_server_leaves() {
    let (_runtime, queue) = queue();
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut state = ListState::default();
    let mut clock = ListClock::default();
    let mut feed = approval_queue::Feed::default();
    let start = Instant::now();
    for (server, activity, period, now) in
        [(1, "idle", 1, 10), (2, "idle", 2, 50), (1, "ended", 3, 70)]
    {
        queue
            .report_session(&report(server, activity, period, now), now, true)
            .unwrap();
        let time = Duration::from_secs(now);
        list_pass(
            &mut terminal,
            CommandCenterPage::Queue,
            Some(feed.refresh(&queue, UNIX_EPOCH + time, false)),
            &mut state,
            &mut clock,
            || start + time,
            || UNIX_EPOCH + time,
        )
        .unwrap();
        assert_eq!(state.sessions().len(), 1);
        assert_eq!(state.sessions()[0].state.since, 10);
    }
    list_screen::assert_shows(
        &list_screen::lines_of(terminal.backend().buffer()),
        "idle 1m",
    );
}

#[test]
fn should_use_the_stored_timer_for_an_ungrouped_id_that_matches_a_root() {
    let mut watch = Watch::new();
    watch.send(1, "idle", 1, 10);
    let queue = watch.alerts.queue().clone();
    let store = |now| {
        let mut line = report(2, "idle", 1, now);
        line.session = "ses_root-a".to_owned();
        queue.report_session(&line, now, true).unwrap()
    };
    let first = store(10);
    assert_eq!(watch.refresh(11), (0, None));
    queue.forget_session("ses_root-a", first.as_ref());
    let second = store(50);
    assert_eq!(watch.refresh(70), (1, Some(1)));
    assert_eq!(watch.refresh(110), (2, Some(1)));
    queue.forget_session("ses_root-a", second.as_ref());
    store(120);
    assert_eq!(watch.refresh(130), (1, None));
    assert_eq!(watch.refresh(180), (2, None));
}

#[test]
fn should_ping_again_for_a_changed_period_even_if_no_scan_saw_the_turn() {
    let mut watch = Watch::new();
    watch.send(1, "idle", 1, 10);
    watch.send(2, "idle", 2, 20);
    assert_eq!(watch.refresh(79), (0, None));
    assert_eq!(watch.refresh(80), (1, Some(1)));
    watch.send(1, "idle", 3, 100);
    watch.send(2, "idle", 2, 110);
    assert_eq!(watch.refresh(159), (0, None));
    assert_eq!(watch.refresh(160), (1, Some(1)));
    watch.send(1, "ended", 4, 170);
    assert_eq!(watch.refresh(230), (1, None));
}

#[test]
fn should_suspend_the_tray_and_pings_while_a_window_only_reports_open() {
    let mut watch = Watch::new();
    watch.send(1, "idle", 1, 10);
    watch.send(2, "open", 2, 10);
    assert_eq!(watch.refresh(100), (0, None));
    watch.send(2, "ended", 3, 110);
    assert_eq!(watch.refresh(110), (1, Some(1)));
    watch.send(2, "open", 4, 120);
    assert_eq!(watch.refresh(200), (0, None));
    watch.send(2, "ended", 5, 210);
    assert_eq!(watch.refresh(220), (1, None));
}

#[test]
fn should_show_the_latest_folder_but_suspend_idle_when_folders_disagree() {
    for (older, expected) in [("idle", (1, Some(1))), ("open", (0, None))] {
        let mut watch = Watch::new();
        watch.send(1, older, 1, 10);
        let mut moved = report(2, "idle", 2, 20);
        moved.folder = "/moved".to_owned();
        let queue = watch.alerts.queue();
        queue.report_session(&moved, 20, true).unwrap();
        let row = only_row(queue);
        assert_eq!(row.state.folder, "/moved");
        assert_eq!(row.state.activity.name(), "open");
        assert_eq!(row.state.waits_for, Vec::<String>::new());
        assert_eq!(watch.refresh(90), (0, None));
        watch.send(2, "idle", 2, 100);
        assert_eq!(watch.refresh(100), expected);
    }
}

#[test]
fn should_keep_unreadable_periods_and_detect_changes_to_readable_ones_during_suspension() {
    let mut watch = Watch::new();
    watch.send(1, "idle", 1, 10);
    watch.send(2, "idle", 2, 20);
    assert_eq!(watch.refresh(80), (1, Some(1)));
    let folder = watch.runtime.path();
    let path = folder.join(format!(
        "approval-queue/sessions/ses_root-a-{:032x}.json",
        2
    ));
    let backup = folder.join("saved");
    fs::rename(&path, &backup).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(watch.refresh(90), (0, None));
    fs::remove_dir(&path).unwrap();
    fs::rename(&backup, &path).unwrap();
    assert_eq!(watch.refresh(91), (1, None));
    fs::rename(&path, &backup).unwrap();
    fs::create_dir(&path).unwrap();
    watch.send(1, "idle", 3, 100);
    assert_eq!(watch.refresh(170), (0, None));
    watch.send(1, "ended", 4, 180);
    assert_eq!(watch.refresh(180), (0, None));
    fs::remove_dir(&path).unwrap();
    fs::rename(&backup, &path).unwrap();
    assert_eq!(watch.refresh(200), (1, Some(1)));
}

#[test]
fn should_end_the_period_on_known_work_or_loss_of_every_contributor() {
    let mut watch = Watch::new();
    watch.send(1, "idle", 1, 10);
    assert_eq!(watch.refresh(70), (1, Some(1)));
    watch.send(1, "ended", 2, 80);
    watch.send(2, "idle", 1, 80);
    assert_eq!(watch.refresh(140), (1, Some(1)));
    for (i, state) in [(1, "waiting"), (2, "active")] {
        let now = 150 + 60 * i;
        watch.send(3, state, 3, now);
        assert_eq!(watch.refresh(now), (0, None));
        watch.send(3, "ended", 4, now + 1);
        assert_eq!(watch.refresh(now + 1), (1, Some(1)));
    }
}

#[test]
fn should_keep_the_wait_for_a_pending_ping_when_the_representative_changes() {
    let mut watch = Watch::new();
    watch.send(1, "idle", 1, 10);
    watch.send(2, "idle", 2, 10);
    let prompt = watch
        .alerts
        .queue()
        .add(&queue_folder_setup::entry("Bash"))
        .unwrap();
    assert_eq!(watch.refresh(65), (0, Some(1)));
    drop(prompt);
    assert_eq!(watch.refresh(70), (1, None));
    watch.send(2, "ended", 3, 80);
    assert_eq!(watch.refresh(100), (1, None));
    assert_eq!(watch.refresh(190), (1, Some(1)));
}
