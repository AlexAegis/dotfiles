mod key_events;
mod list_screen;
mod window_setup;

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use approval_queue::{
    action::Action,
    buttons::{AnswerButton, PaneButton},
    key::Key,
    list_state::{KEY_RELEASE_GRACE, ListState, SAME_KEY_WINDOW},
    notification::{
        ActiveNotification, ListedNotification, NotificationContent, NotificationReport,
    },
    queue_folder::QueueFolder,
    terminal_event::take_event,
};
use key_events::{after, enter, press, release};
use list_screen::{RECEIVED, listed, push, shown_at_size};
use ratatui::crossterm::event::{Event, KeyEventKind};
use serde_json::json;
use tempfile::TempDir;

fn notification(
    key: &str,
    id: &str,
    created_at_millis: u64,
    incident_sent_at: u64,
) -> ListedNotification {
    ListedNotification {
        key: key.to_owned(),
        id: id.to_owned(),
        notification: ActiveNotification {
            user: "alex".to_owned(),
            user_is_verified: true,
            created_at: created_at_millis / 1000,
            created_at_millis,
            incident_sent_at,
            content: NotificationContent {
                host: "antigravity".to_owned(),
                title: format!("Notice {id}"),
                body: Some("Open Antigravity to continue".to_owned()),
                session: Some("conv-1".to_owned()),
                folder: Some("/home/agent/git/dotfiles".to_owned()),
            },
        },
    }
}

fn state_with_releases(
    entries: Vec<approval_queue::listed_entry::ListedEntry>,
    notifications: Vec<ListedNotification>,
) -> (ListState, Instant) {
    let start = Instant::now();
    let mut state = ListState::default();
    state.expect_key_releases();
    state.refresh_queue(list_screen::prompts(entries), notifications, start);
    shown_at_size(&mut state, 110, 24);
    take_event(&mut state, release('x'), after(start, 10));
    let later = after(start, 2000);
    state.note_keys_queued_since(later);
    (state, later)
}

#[test]
fn should_merge_mixed_order_with_nanosecond_and_synthetic_prompt_ids() {
    let nano_prompt = listed(
        "1795000000900000000-1",
        "alex",
        "Bash",
        &json!({ "command": "ls" }),
        None,
    );
    let earlier_notif = notification("own.n1", "n1", RECEIVED * 1000 + 100, RECEIVED * 1000 + 100);
    let mut state = ListState::default();
    state.refresh_queue(
        list_screen::prompts(vec![nano_prompt]),
        vec![earlier_notif],
        Instant::now(),
    );
    assert_eq!(state.selected_index(), Some(0));
    assert_eq!(state.selected_notification().unwrap().id, "n1");
    assert_eq!(state.selected(), None);

    let mut synthetic = push();
    synthetic.entry.received = RECEIVED + 10;
    let older_notif = notification("own.n2", "n2", (RECEIVED + 5) * 1000, (RECEIVED + 5) * 1000);
    let (mut state, later) = state_with_releases(vec![synthetic], vec![older_notif]);
    assert_eq!(state.selected_index(), Some(0));
    assert_eq!(state.selected_notification().unwrap().id, "n2");
    assert_eq!(state.focused_button(), None);
    assert_eq!(state.focused_pane_button(), Some(PaneButton::Dismiss));

    state.press(Key::Character('j'), later);
    assert_eq!(state.selected_index(), Some(1));
    assert_eq!(state.selected().unwrap().target.id(), "1-1");
    assert_eq!(state.selected_notification(), None);
    assert_eq!(state.focused_button(), Some(AnswerButton::Approve));
    assert_eq!(state.focused_pane_button(), Some(PaneButton::Approve));

    state.press(Key::Character('k'), after(later, 10));
    assert_eq!(state.selected_index(), Some(0));
    assert_eq!(state.focused_button(), None);
    assert_eq!(state.focused_pane_button(), Some(PaneButton::Dismiss));
}

#[test]
fn should_dismiss_with_d_or_focused_enter_and_keep_item_visible_until_refresh() {
    for key in [press('d'), enter(KeyEventKind::Press)] {
        let notif = notification("own.n1", "n1", RECEIVED * 1000, 5000);
        let (mut state, later) = state_with_releases(Vec::new(), vec![notif.clone()]);
        assert_eq!(take_event(&mut state, key.clone(), later), None);
        assert_eq!(state.pressed_button(), None);
        assert_eq!(state.pressed_pane_button(), Some(PaneButton::Dismiss));
        assert!(state.animates());

        let rel = match key {
            Event::Key(ev) if matches!(ev.code, ratatui::crossterm::event::KeyCode::Enter) => {
                enter(KeyEventKind::Release)
            }
            _ => release('d'),
        };
        take_event(&mut state, rel, after(later, 20));
        let action = state.due_answer(after(later, 20) + KEY_RELEASE_GRACE);
        assert_eq!(
            action,
            Some(Action::DismissNotification {
                key: "own.n1".to_owned(),
                incident_sent_at: 5000,
            })
        );
        assert!(state.is_dismissed("own.n1"));
        assert_eq!(state.item_count(), 1);
        assert!(state.animates());

        state.refresh_queue(Vec::new(), Vec::new(), after(later, 100));
        assert_eq!(state.item_count(), 0);
        assert!(!state.is_dismissed("own.n1"));
    }
}

#[test]
fn should_refuse_queued_key_after_notification_leaves_or_incident_changes() {
    let notif = notification("own.n1", "n1", (RECEIVED - 5) * 1000, 1000);
    let (mut state, later) = state_with_releases(vec![push()], vec![notif.clone()]);
    state.note_keys_queued_since(later);
    state.refresh_queue(
        list_screen::prompts(vec![push()]),
        Vec::new(),
        after(later, 10),
    );
    assert_eq!(take_event(&mut state, press('a'), after(later, 20)), None);
    assert_eq!(state.notice(), Some("Queue changed: press again"));
    assert_eq!(state.answer_of("1-1"), None);

    let (mut state, later) = state_with_releases(Vec::new(), vec![notif.clone()]);
    take_event(&mut state, press('d'), later);
    take_event(&mut state, release('d'), after(later, 10));
    let replaced = notification("own.n1", "n1", RECEIVED * 1000, 2000);
    state.refresh_queue(Vec::new(), vec![replaced.clone()], after(later, 20));
    assert_eq!(state.due_answer(after(later, 10) + KEY_RELEASE_GRACE), None);
    assert_eq!(
        state.notice(),
        Some("No dismissal: a newer notification replaced it")
    );

    let (mut state, later) = state_with_releases(Vec::new(), vec![notif.clone()]);
    take_event(&mut state, press('d'), later);
    take_event(&mut state, release('d'), after(later, 10));
    assert!(
        state
            .due_answer(after(later, 10) + KEY_RELEASE_GRACE)
            .is_some()
    );
    assert!(state.is_dismissed("own.n1"));
    state.note_keys_queued_since(after(later, 80));
    take_event(&mut state, press('d'), after(later, 90));
    assert_eq!(
        state.notice(),
        Some("The notification is already dismissed")
    );
    take_event(&mut state, release('d'), after(later, 95));
    state.note_keys_queued_since(after(later, 100));
    state.refresh_queue(Vec::new(), vec![replaced], after(later, 110));
    assert!(!state.is_dismissed("own.n1"));
    assert_eq!(take_event(&mut state, press('d'), after(later, 120)), None);
    assert_eq!(state.notice(), Some("Queue changed: press again"));

    let mut tall = notif;
    tall.notification.content.body = Some(
        (1..=40)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let mut tall_replaced = tall.clone();
    tall_replaced.notification.incident_sent_at = 2000;
    let (mut state, later) = state_with_releases(Vec::new(), vec![tall]);
    state.press(Key::PageDown, later);
    assert!(state.scroll() > 0);
    state.press(Key::Tab, after(later, 10));
    assert_eq!(state.focused_pane_button(), None);
    state.refresh_queue(Vec::new(), vec![tall_replaced], after(later, 2000));
    assert_eq!(state.scroll(), 0);
    assert_eq!(state.focused_pane_button(), Some(PaneButton::Dismiss));
    assert_eq!(state.press(Key::Character('q'), after(later, 2500)), None);
    assert_eq!(
        state.notice(),
        Some("Too early. Press the key after 1 second without a key.")
    );
}

#[test]
fn should_cancel_held_dismissal_on_second_key_or_focus_loss_and_refuse_when_left() {
    let notif = notification("own.n1", "n1", RECEIVED * 1000, 5000);
    let (mut state, later) = state_with_releases(Vec::new(), vec![notif.clone()]);
    take_event(&mut state, press('d'), later);
    take_event(&mut state, press('j'), after(later, 10));
    assert_eq!(state.notice(), Some("Dismissal cancelled"));
    assert_eq!(state.due_answer(after(later, 10) + SAME_KEY_WINDOW), None);

    let (mut state, later) = state_with_releases(Vec::new(), vec![notif.clone()]);
    take_event(&mut state, press('d'), later);
    take_event(&mut state, Event::FocusLost, after(later, 10));
    assert_eq!(state.notice(), Some("Dismissal cancelled"));

    let (mut state, later) = state_with_releases(Vec::new(), vec![notif.clone()]);
    take_event(&mut state, press('d'), later);
    take_event(&mut state, release('d'), after(later, 10));
    state.refresh_queue(Vec::new(), Vec::new(), after(later, 20));
    assert_eq!(state.due_answer(after(later, 10) + KEY_RELEASE_GRACE), None);
    assert_eq!(
        state.notice(),
        Some("No dismissal: the notification left the queue")
    );

    let mut no_releases = ListState::default();
    let start = Instant::now();
    no_releases.refresh_queue(Vec::new(), vec![notif], start);
    no_releases.expect_key_releases();
    take_event(&mut no_releases, press('d'), after(start, 2000));
    take_event(&mut no_releases, Event::FocusLost, after(start, 2010));
    take_event(&mut no_releases, press('d'), after(start, 2100));
    assert_eq!(
        no_releases.notice(),
        Some("No dismissal: the same key came again within 0.7 seconds")
    );
}

#[test]
fn should_handle_focus_toggle_resize_unused_keys_and_cas_rollback() {
    let notif = notification("own.n1", "n1", RECEIVED * 1000, 1_000_000);
    let (mut state, later) = state_with_releases(Vec::new(), vec![notif.clone()]);
    assert!(state.frame_interval().is_some());
    state.press(Key::Tab, later);
    assert_eq!(state.focused_pane_button(), None);
    assert_eq!(state.frame_interval(), None);
    state.press(Key::BackTab, after(later, 10));
    assert_eq!(state.focused_pane_button(), Some(PaneButton::Dismiss));

    shown_at_size(&mut state, 12, 12);
    assert_eq!(state.focused_pane_button(), None);
    shown_at_size(&mut state, 110, 24);

    for (key, expected) in [
        (
            Key::Character('a'),
            "A notification cannot be approved. Press d to dismiss.",
        ),
        (Key::Character('m'), "A notification takes no message"),
        (Key::Left, "Key Left has no function"),
        (Key::Right, "Key Right has no function"),
    ] {
        state.press(key, after(later, 20));
        assert_eq!(state.notice(), Some(expected));
    }
    state.paste("hello", after(later, 30));
    assert_eq!(
        state.notice(),
        Some("Pasted text is no answer. A notification takes no message.")
    );

    let dir = TempDir::new().unwrap();
    let queue = QueueFolder::in_runtime_folder(dir.path());
    queue.create().unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let newer = NotificationReport::parse(
        &json!({
            "version": 1,
            "kind": "notification",
            "state": "active",
            "id": "n1",
            "host": "antigravity",
            "user": "alex",
            "ttl_secs": 60,
            "sent_at": now * 1000,
            "title": "Newer incident",
        })
        .to_string(),
    )
    .unwrap();
    queue.report_notification(&newer, now * 1000, true).unwrap();

    let (mut state, later) = state_with_releases(Vec::new(), vec![notif]);
    take_event(&mut state, press('d'), later);
    take_event(&mut state, release('d'), after(later, 10));
    let action = state
        .due_answer(after(later, 10) + KEY_RELEASE_GRACE)
        .unwrap();
    assert!(state.is_dismissed("own.n1"));
    assert!(!window_setup::deliver(action, &queue, &mut state));
    assert!(!state.is_dismissed("own.n1"));
    assert_eq!(
        state.notice(),
        Some("No dismissal: a newer notification replaced it")
    );
    assert_eq!(queue.notifications(now).unwrap().len(), 1);
}
