mod key_events;
mod list_screen;

use std::time::{Duration, Instant, UNIX_EPOCH};

use approval_queue::{
    command_center_page::CommandCenterPage,
    list_clock::ListClock,
    list_pass::list_pass,
    list_state::{KEY_RELEASE_GRACE, ListState},
    notification::{
        ActiveNotification, ListedNotification, NotificationContent, NotificationReport,
    },
    queue_folder::QueueFolder,
    terminal_event::take_event,
};
use key_events::{after, press, release};
use list_screen::{RECEIVED, assert_shows, buffer_of, colors_of, drawn_at_width, lines_of, screen};
use ratatui::{Terminal, backend::TestBackend, style::Color};
use serde_json::json;
use tempfile::TempDir;

fn notification(id: &str, created_at: u64) -> ListedNotification {
    ListedNotification {
        key: format!("own.{id}"),
        id: id.to_owned(),
        notification: ActiveNotification {
            user: "alex".to_owned(),
            user_is_verified: true,
            created_at,
            created_at_millis: created_at * 1000,
            incident_sent_at: created_at * 1000,
            content: NotificationContent {
                host: "antigravity".to_owned(),
                title: format!("Antigravity needs approval {id}"),
                body: Some("Run cargo test".to_owned()),
                session: Some("0a1b2c3d-1234".to_owned()),
                folder: Some("/home/agent/git/dotfiles".to_owned()),
            },
        },
    }
}

#[test]
fn should_size_narrow_list_height_for_notifications_with_zero_prompts() {
    let notifs = vec![
        notification("n1", RECEIVED),
        notification("n2", RECEIVED + 1),
        notification("n3", RECEIVED + 2),
    ];
    let mut state = ListState::default();
    state.refresh_queue(Vec::new(), notifs, Instant::now());
    let (buffer, _) = buffer_of(
        &state,
        70,
        32,
        UNIX_EPOCH + Duration::from_secs(RECEIVED + 5),
    );
    let lines = lines_of(&buffer);
    assert_shows(&lines, " approval-queue: 3 waiting ");
    assert_shows(&lines, "Antigravity needs approval n1");
    assert_shows(&lines, "Antigravity needs approval n2");
    assert_shows(&lines, "Antigravity needs approval n3");
}

#[test]
fn should_respect_notification_kind_width_and_show_dismissed_status() {
    let mut state = ListState::default();
    state.expect_key_releases();
    let start = Instant::now();
    state.refresh_queue(Vec::new(), vec![notification("n1", RECEIVED)], start);
    assert_eq!(
        colors_of(&state, "NOTIFICATION"),
        [(Color::Cyan, Color::Reset), (Color::Cyan, Color::Reset)]
    );

    let narrow = drawn_at_width(&state, 5, 16).0;
    assert_shows(&narrow, "│NOTIFICATION  │");
    let wide = drawn_at_width(&state, 5, 17).0;
    assert_shows(&wide, "│NOTIFICATION 5s│");

    take_event(&mut state, release('x'), after(start, 10));
    let later = after(start, 1500);
    state.note_keys_queued_since(later);
    take_event(&mut state, press('d'), later);
    take_event(&mut state, release('d'), after(later, 10));
    assert!(
        state
            .due_answer(after(later, 10) + KEY_RELEASE_GRACE)
            .is_some()
    );
    assert_shows(&screen(&state, 5), "  dismissed││");
}

#[test]
fn should_disable_dismissal_until_a_fresh_snapshot_arrives() {
    let mut state = ListState::default();
    let start = Instant::now();
    for (stale, face) in [(true, Color::Gray), (false, Color::Cyan)] {
        state.apply_snapshot(
            command_center_api::Snapshot {
                notifications: vec![notification("n1", RECEIVED)],
                stale,
                ..Default::default()
            },
            start,
        );
        let colors = colors_of(&state, "Dismiss");
        assert_eq!(colors.len(), 1);
        assert_eq!(colors[0].1, face);
        if stale {
            let later = after(start, 1_500);
            state.note_keys_queued_since(later);
            assert!(take_event(&mut state, press('d'), later).is_none());
            assert!(state.due_answer(after(later, 1_000)).is_none());
        }
    }
}

#[test]
fn should_show_dismiss_button_when_pane_fits_and_legend_when_narrow() {
    let mut state = ListState::default();
    state.refresh_queue(
        Vec::new(),
        vec![notification("n1", RECEIVED)],
        Instant::now(),
    );
    let now = UNIX_EPOCH + Duration::from_secs(RECEIVED + 5);

    let (wide_buf, wide_pane) = buffer_of(&state, 110, 24, now);
    assert!(wide_pane.shows_buttons);
    let wide_lines = lines_of(&wide_buf);
    assert_shows(&wide_lines, "NOTIFICATION: antigravity");
    assert_shows(&wide_lines, "Dismiss");
    assert_shows(&wide_lines, "Run cargo test");

    let mut updated = notification("n1", RECEIVED);
    updated.notification.content.title = "Updated notification title".to_owned();
    updated.notification.content.body = Some("Updated body content".to_owned());
    state.refresh_queue(Vec::new(), vec![updated], Instant::now());
    let (updated_buf, _) = buffer_of(&state, 110, 24, now);
    let updated_lines = lines_of(&updated_buf);
    assert_shows(&updated_lines, "Updated notification title");
    assert_shows(&updated_lines, "Updated body content");

    let (short_buf, short_pane) = buffer_of(&state, 110, 10, now);
    assert!(!short_pane.shows_buttons);
    let short_lines = lines_of(&short_buf);
    assert_shows(&short_lines, " d  Dismiss");

    let (narrow_buf, narrow_pane) = buffer_of(&state, 12, 24, now);
    assert!(!narrow_pane.shows_buttons);
    let narrow_lines = lines_of(&narrow_buf);
    assert_shows(&narrow_lines, " d ");
}

#[test]
fn should_preserve_fake_clock_ttl_notifications_in_list_pass_until_expiry() {
    let dir = TempDir::new().unwrap();
    let queue = QueueFolder::in_runtime_folder(dir.path());
    queue.create().unwrap();
    let report = NotificationReport::parse(
        &json!({
            "version": 1,
            "kind": "notification",
            "state": "active",
            "id": "ttl1",
            "host": "cron",
            "user": "alex",
            "ttl_secs": 30,
            "sent_at": 1_000_000,
            "title": "Backup finished",
        })
        .to_string(),
    )
    .unwrap();
    queue.report_notification(&report, 1_000_000, true).unwrap();

    let mut terminal = Terminal::new(TestBackend::new(110, 24)).unwrap();
    let mut state = ListState::default();
    let start = Instant::now();
    let mut clock = ListClock::default();
    let mut feed = approval_queue::Feed::default();

    list_pass(
        &mut terminal,
        CommandCenterPage::Queue,
        Some(feed.refresh(&queue, UNIX_EPOCH + Duration::from_secs(1025), false)),
        &mut state,
        &mut clock,
        || start,
        || UNIX_EPOCH + Duration::from_secs(1025),
    )
    .unwrap();
    assert_eq!(state.item_count(), 1);
    assert_eq!(state.notifications()[0].id, "ttl1");

    let later = start + Duration::from_secs(1);
    list_pass(
        &mut terminal,
        CommandCenterPage::Queue,
        Some(feed.refresh(&queue, UNIX_EPOCH + Duration::from_secs(1030), false)),
        &mut state,
        &mut clock,
        || later,
        || UNIX_EPOCH + Duration::from_secs(1030),
    )
    .unwrap();
    assert_eq!(state.item_count(), 0);
    assert!(
        !dir.path()
            .join("approval-queue/notifications/own.ttl1.json")
            .exists()
    );
}
