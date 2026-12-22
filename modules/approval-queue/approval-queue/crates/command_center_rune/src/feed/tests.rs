use super::*;
use crate::test_window::{Controls, LIMIT, paused};
use command_center_api::{
    Snapshot,
    review::{JudgeState, Judgment},
};

fn result(sequence: u64, outcome: Outcome) -> CommandResult {
    CommandResult { sequence, outcome }
}

fn observe_reports(window: Window, wake: Waker) -> (Feed, Receiver<String>) {
    let (reports, lines) = mpsc::channel();
    let feed = Feed::start(window, wake, move |line| {
        reports.send(line.to_owned()).unwrap();
    })
    .unwrap();
    (feed, lines)
}

fn assert_no_reports(lines: &Receiver<String>) {
    assert_eq!(
        lines.recv_timeout(LIMIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
}

#[test]
fn should_wake_after_publishing_an_update_and_skip_timeouts() {
    let (window, controls) = paused(Vec::new());
    let reader = Arc::new(std::sync::OnceLock::<Inbox>::new());
    let inbox = reader.clone();
    let (send, wakes) = mpsc::channel();
    let wake = Arc::new(move || {
        send.send(inbox.get().unwrap().take()).unwrap();
    });
    let (feed, lines) = observe_reports(window, wake);
    assert!(reader.set(feed.inbox.clone()).is_ok());
    controls.waits.recv_timeout(LIMIT).unwrap();
    controls.release.send(None).unwrap();
    controls.waits.recv_timeout(LIMIT).unwrap();
    assert!(matches!(wakes.try_recv(), Err(TryRecvError::Empty)));
    controls
        .release
        .send(Some(Update {
            notices: vec!["ready".into()],
            ..Update::default()
        }))
        .unwrap();
    controls.waits.recv_timeout(LIMIT).unwrap();
    assert_eq!(wakes.try_recv().unwrap().unwrap().notices, ["ready"]);
    assert!(feed.take().is_none());
    let (done, finished) = mpsc::channel();
    feed.close(Vec::new(), move || done.send(()).unwrap());
    controls.release.send(None).unwrap();
    finished.recv_timeout(LIMIT).unwrap();
    assert_no_reports(&lines);
    assert!(wakes.try_iter().next().is_none());
}

#[test]
fn should_report_unanswered_commands_even_after_the_feed_exits() {
    let (sender, receiver) = mpsc::channel();
    drop(receiver);
    check_failed_close(sender, || {});
}

#[test]
fn should_report_unanswered_commands_if_the_reader_abandons_a_queued_close() {
    let (sender, receiver) = mpsc::channel();
    check_failed_close(sender, || {
        drop(receiver.try_recv().unwrap());
    });
}

fn feed_without_reader(sender: Sender<Close>) -> (Feed, Receiver<String>) {
    let (window, controls) = paused(Vec::new());
    let (mut feed, lines) = observe_reports(window, Arc::new(|| {}));
    controls.waits.recv_timeout(LIMIT).unwrap();
    feed.close = sender;
    controls.release.send(None).unwrap();
    controls.timeouts.recv_timeout(LIMIT).unwrap();
    (feed, lines)
}

#[test]
fn should_finish_on_the_caller_after_reader_exit_without_pending_commands() {
    let (feed, lines) = feed_without_reader(mpsc::channel().0);
    let (done, finished) = mpsc::channel();
    feed.close(Vec::new(), move || {
        done.send(thread::current().id()).unwrap();
    });
    assert_eq!(
        finished.recv_timeout(LIMIT).unwrap(),
        thread::current().id()
    );
    assert_eq!(finished.try_recv(), Err(TryRecvError::Disconnected));
    assert_no_reports(&lines);
}

#[test]
fn should_finish_if_the_fallback_worker_never_starts() {
    let (sender, receiver) = mpsc::channel();
    let (feed, lines) = feed_without_reader(sender);
    let (done, finished) = mpsc::channel();
    feed.close(vec![1], move || done.send(()).unwrap());
    let mut request = receiver.try_recv().unwrap();
    let worker = request.fallback_worker().unwrap();
    assert_eq!(finished.try_recv(), Err(TryRecvError::Empty));
    drop(worker);
    assert_eq!(finished.try_recv(), Ok(()));
    assert_eq!(finished.try_recv(), Err(TryRecvError::Disconnected));
    assert_no_reports(&lines);
}

fn check_failed_close(sender: Sender<Close>, abandon: impl FnOnce()) {
    let (window, controls) = paused(Vec::new());
    let (send, events) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let caller = thread::current().id();
    let done = send.clone();
    let mut feed = Feed::start(window, Arc::new(|| {}), move |message| {
        assert_ne!(thread::current().id(), caller);
        send.send(message.to_owned()).unwrap();
        if message == "late" {
            resume.recv_timeout(LIMIT).unwrap();
        }
    })
    .unwrap();
    controls.waits.recv_timeout(LIMIT).unwrap();
    controls
        .release
        .send(Some(Update {
            results: vec![
                result(1, Outcome::Recorded),
                result(2, Outcome::Refused("late".into())),
            ],
            ..Update::default()
        }))
        .unwrap();
    controls.waits.recv_timeout(LIMIT).unwrap();
    feed.close = sender;
    controls.release.send(None).unwrap();
    controls.timeouts.recv_timeout(LIMIT).unwrap();
    feed.close(vec![1, 2, 3, 4], move || {
        done.send("finished".into()).unwrap();
    });
    abandon();
    assert_eq!(events.recv_timeout(LIMIT).unwrap(), "late");
    assert_eq!(events.try_recv(), Err(TryRecvError::Empty));
    release.send(()).unwrap();
    for expected in [
        "Command outcome unknown",
        "Command outcome unknown",
        "finished",
    ] {
        assert_eq!(events.recv_timeout(LIMIT).unwrap(), expected);
    }
    assert_eq!(
        events.recv_timeout(LIMIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
}

#[test]
fn should_skip_unrelated_results_when_closing_without_pending_commands() {
    let (window, controls) = paused(vec![result(2, Outcome::Refused("late".into()))]);
    let (done, finished) = mpsc::channel();
    let (feed, lines) = observe_reports(window, Arc::new(|| {}));
    controls.waits.recv_timeout(LIMIT).unwrap();
    feed.close(Vec::new(), move || done.send(()).unwrap());
    controls
        .release
        .send(Some(Update {
            results: vec![result(1, Outcome::Refused("early".into()))],
            ..Update::default()
        }))
        .unwrap();
    finished.recv_timeout(LIMIT).unwrap();
    assert_no_reports(&lines);
    assert_eq!(controls.timeouts.try_recv().unwrap(), CLOSE_WAIT);
}

#[test]
fn should_report_only_pending_failures_before_finishing_cleanup() {
    let (
        window,
        Controls {
            waits,
            release,
            timeouts,
            ..
        },
    ) = paused(vec![
        result(34, Outcome::Refused("late".into())),
        result(35, Outcome::Refused("unrelated at close".into())),
    ]);
    let (send, events) = mpsc::channel();
    let done = send.clone();
    let feed = Feed::start(window, Arc::new(|| {}), move |message| {
        send.send(message.to_owned()).unwrap();
    })
    .unwrap();
    assert_eq!(
        waits.recv_timeout(LIMIT).unwrap(),
        Duration::from_millis(250)
    );
    feed.close((4..=34).chain([36]).collect(), move || {
        done.send("finished".into()).unwrap();
    });
    release
        .send(Some(Update {
            results: (1..=33)
                .map(|id| {
                    result(
                        id,
                        match id {
                            5 => Outcome::Recorded,
                            6 => Outcome::Indeterminate,
                            _ => Outcome::Refused(id.to_string()),
                        },
                    )
                })
                .collect(),
            ..Update::default()
        }))
        .unwrap();
    assert_eq!(
        timeouts.recv_timeout(LIMIT).unwrap(),
        Duration::from_secs(2)
    );
    let mut expected = vec!["4".to_owned(), "Command outcome unknown".to_owned()];
    expected.extend((7..=33).map(|id| id.to_string()));
    expected.extend(["late", "Command outcome unknown", "finished"].map(String::from));
    for line in expected {
        assert_eq!(events.recv_timeout(LIMIT).unwrap(), line);
    }
    assert_eq!(
        events.recv_timeout(LIMIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    assert_eq!(waits.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}

#[test]
fn should_keep_all_unread_results_from_before_the_close_request() {
    let (window, controls) = paused(Vec::new());
    let (done, finished) = mpsc::channel();
    let (feed, lines) = observe_reports(window, Arc::new(|| {}));
    controls.waits.recv_timeout(LIMIT).unwrap();
    controls
        .release
        .send(Some(Update {
            results: (1..=32)
                .map(|id| result(id, Outcome::Refused(id.to_string())))
                .collect(),
            ..Update::default()
        }))
        .unwrap();
    controls.waits.recv_timeout(LIMIT).unwrap();
    feed.close((1..=32).collect(), move || done.send(()).unwrap());
    controls.release.send(None).unwrap();
    finished.recv_timeout(LIMIT).unwrap();
    assert_eq!(
        lines.try_iter().collect::<Vec<_>>(),
        (1..=32).map(|id| id.to_string()).collect::<Vec<_>>()
    );
}

#[test]
fn should_coalesce_snapshots_without_losing_events() {
    let inbox = Inbox::default();
    for n in 1..=3 {
        inbox.push(Update {
            snapshot: Some(Snapshot {
                errors: vec![n.to_string()],
                ..Snapshot::default()
            }),
            notices: vec![n.to_string()],
            interrupted: n == 1,
            results: vec![result(n, Outcome::Recorded)],
            changed_prompts: [n.to_string()].into(),
            departures: [(
                n.to_string(),
                Judgment {
                    state: JudgeState::NotJudged,
                    at: n,
                },
            )]
            .into(),
        });
    }
    inbox.push(Update::default());
    let update = inbox.take().unwrap();
    assert!(update.interrupted);
    assert_eq!(update.snapshot.unwrap().errors, ["3"]);
    assert_eq!(update.notices, ["1", "2", "3"]);
    assert_eq!(
        update
            .results
            .iter()
            .map(|r| r.sequence)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert_eq!(update.changed_prompts.len(), 3);
    assert_eq!(
        update.departures.values().map(|j| j.at).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert!(inbox.take().is_none());
}
