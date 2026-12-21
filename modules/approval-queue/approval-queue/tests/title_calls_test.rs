mod judge_service_setup;

use std::{fs, thread, time::Duration};

use approval_queue::outcome::Outcome;
use judge_service_setup::{LINE_WAIT, Queue, permission, request};

const FIRST_TITLE: &str = r#"{"title":"A","risk":"dangerous"}"#;
const SECOND_TITLE: &str = r#"{"title":"B","risk":"unknown"}"#;

fn first_title(queue: &Queue) -> (Option<String>, bool) {
    let listed = queue.waiting();
    let entry = &listed[0].entry;
    (entry.title.clone(), entry.title_pending)
}

fn wait_for_title(queue: &Queue, expected: &str) {
    queue.wait_until(|queue| {
        let listed = queue.waiting();
        let prompt = listed
            .first()
            .unwrap_or_else(|| panic!("Prompt left the queue before title {expected} appeared"));
        prompt.entry.title.as_deref() == Some(expected)
    });
}

#[test]
fn should_show_each_title_of_an_older_hook_before_the_next_update() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &request("Bash", "auto", false), LINE_WAIT);
        queue.wait_for_entries(1);
        hook.send(FIRST_TITLE);
        wait_for_title(&queue, "A");
        hook.send(SECOND_TITLE);
        wait_for_title(&queue, "B");
        hook.close();
        assert_eq!(hook.outcome(), Outcome::ClientLeft);
    });
}

#[test]
fn should_take_the_title_of_a_later_line_of_an_older_hook_with_its_risk() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve_with_limits(
            scope,
            &request("Bash", "auto", false),
            LINE_WAIT,
            |_| {},
            Duration::from_millis(5),
            Duration::from_millis(400),
        );
        let listed = queue.wait_for_entries(1);
        let prompt = listed.first().expect("Prompt did not enter the queue");
        assert_eq!(prompt.entry.title, None);
        hook.send(&format!("{FIRST_TITLE}\n{SECOND_TITLE}"));
        wait_for_title(&queue, "B");
        assert_eq!(hook.outcome(), Outcome::Expired);
    });
}

#[test]
fn should_mark_the_title_call_pending_until_its_title_or_its_failure_arrives() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &permission(), LINE_WAIT);
        queue.wait_for_entries(1);
        assert_eq!(first_title(&queue), (None, false));
        hook.send(r#"{"title_call":"pending"}"#);
        queue.wait_until(|queue| first_title(queue).1);
        hook.send(r#"{"title_call":"failed"}"#);
        queue.wait_until(|queue| !first_title(queue).1);
        hook.send(r#"{"title_call":"pending"}"#);
        queue.wait_until(|queue| first_title(queue).1);
        hook.send(r#"{"title":"Push one commit"}"#);
        queue.wait_until(|queue| first_title(queue) == (Some("Push one commit".to_owned()), false));
        hook.send(r#"{"title_call":"pending"}"#);
        queue.wait_until(|queue| first_title(queue).1);
        let id = queue.waiting()[0].id.clone();
        let mark = queue
            .runtime_folder
            .path()
            .join("approval-queue/title-calls")
            .join(&id);
        assert!(mark.exists());
        hook.close();
        assert_eq!(hook.outcome(), Outcome::ClientLeft);
        assert!(!mark.exists());
    });
}

#[test]
fn should_end_the_title_call_when_the_queue_cannot_store_its_title() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &permission(), LINE_WAIT);
        queue.wait_for_entries(1);
        hook.send(r#"{"title_call":"pending"}"#);
        queue.wait_until(|queue| first_title(queue).1);
        fs::remove_dir(queue.runtime_folder.path().join("approval-queue/titles")).unwrap();
        hook.send(r#"{"title":"Push one commit"}"#);
        queue.wait_until(|queue| !first_title(queue).1);
        assert_eq!(first_title(&queue), (None, false));
        hook.close();
        assert_eq!(hook.outcome(), Outcome::ClientLeft);
    });
}

#[test]
fn should_keep_the_title_of_a_line_that_ends_no_title_call() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &permission(), LINE_WAIT);
        queue.wait_for_entries(1);
        hook.send(r#"{"title":"First"}"#);
        queue.wait_until(|queue| first_title(queue).0.as_deref() == Some("First"));
        hook.send(r#"{"title_call":"wanted"}"#);
        hook.send(r#"{"title_call":"pending","title":"x"}"#);
        thread::sleep(Duration::from_millis(100));
        assert_eq!(first_title(&queue), (Some("First".to_owned()), false));
        hook.close();
        assert_eq!(hook.outcome(), Outcome::ClientLeft);
    });
}
