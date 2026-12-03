mod judge_service_setup;

use std::{fs, thread, time::Duration};

use approval_queue::outcome::Outcome;
use judge_service_setup::{LINE_WAIT, Queue, permission};

fn first_title(queue: &Queue) -> (Option<String>, bool) {
    let listed = queue.waiting();
    let entry = &listed[0].entry;
    (entry.title.clone(), entry.title_pending)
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
