use std::{
    sync::{Arc, mpsc},
    thread,
    time::{Duration, SystemTime},
};

use command_center_api::{Command, Decision, Outcome, SubmitError, Window};

use super::{Mailbox, WindowClient, commands};
use crate::{
    answer::Answer,
    entry::Entry,
    judge_lines::{GivenVerdict, Verdict},
    judge_state::{JudgeState, Judgment},
    queue_folder::QueueFolder,
};

const WAIT: Duration = Duration::from_secs(3);

#[test]
fn should_refuse_a_gesture_if_an_unread_change_reverts_before_submission() {
    let (runtime, queue, mailbox, window) = setup();
    let waiting = queue.add(&Entry::default()).unwrap();
    let mut feed = super::Feed::default();
    let mut publish = || {
        let update = feed.refresh(&queue, SystemTime::now(), false);
        mailbox.lock().publish(update);
    };
    publish();
    let initial = window.receive(WAIT).unwrap().snapshot.unwrap();
    let old = Command::Decide {
        target: initial.prompts[0].target.clone(),
        decision: Decision::ApproveOnce,
        message: None,
    };
    let path = runtime
        .path()
        .join("approval-queue/judgments")
        .join(waiting.id());
    std::fs::write(&path, "broken").unwrap();
    publish();
    std::fs::remove_file(path).unwrap();
    publish();
    let sequence = window.submit(old.clone()).unwrap();
    let recovered = window.receive(WAIT).unwrap();
    assert!(recovered.changed_prompts.contains(waiting.id()));
    let prompt = recovered.snapshot.unwrap().prompts.remove(0);
    assert_eq!(prompt.details, initial.prompts[0].details);
    let again = window.submit(old).unwrap();
    let fresh = window
        .submit(Command::Decide {
            target: prompt.target,
            decision: Decision::Decline,
            message: None,
        })
        .unwrap();
    thread::scope(|scope| {
        scope.spawn(|| mailbox.run(&queue));
        let results = window.close(WAIT);
        assert_eq!(results[0].sequence, sequence);
        assert!(matches!(results[0].outcome, Outcome::Refused(_)));
        assert_eq!(results[1].sequence, again);
        assert!(matches!(results[1].outcome, Outcome::Refused(_)));
        assert_eq!(results[2].sequence, fresh);
        assert_eq!(results[2].outcome, Outcome::Recorded);
    });
    assert_eq!(
        queue.answer_for(waiting.id()).unwrap(),
        Some(Answer::Deny { message: None })
    );
}

#[test]
fn should_refuse_each_queued_gesture_if_a_change_reverts_before_the_worker_takes_them() {
    let (runtime, queue, mailbox, window) = setup();
    let waiting = queue.add(&Entry::default()).unwrap();
    let mut feed = super::Feed::default();
    let mut publish = || {
        let update = feed.refresh(&queue, SystemTime::now(), false);
        mailbox.lock().publish(update);
    };
    publish();
    let initial = window.receive(WAIT).unwrap().snapshot.unwrap();
    let queued = [Decision::ApproveOnce, Decision::Decline].map(|decision| {
        window
            .submit(Command::Decide {
                target: initial.prompts[0].target.clone(),
                decision,
                message: None,
            })
            .unwrap()
    });
    let path = runtime
        .path()
        .join("approval-queue/judgments")
        .join(waiting.id());
    std::fs::write(&path, "broken").unwrap();
    publish();
    std::fs::remove_file(path).unwrap();
    publish();
    thread::scope(|scope| {
        scope.spawn(|| mailbox.run(&queue));
        let results = window.close(WAIT);
        assert_eq!(results.len(), queued.len());
        for (result, sequence) in results.iter().zip(queued) {
            assert_eq!(result.sequence, sequence);
            assert_eq!(result.outcome, Outcome::Refused("Prompt changed".into()));
        }
    });
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), None);
}

#[test]
fn should_deliver_a_departure_verdict_after_the_retained_read_recovers() {
    let (runtime, queue, _mailbox, _window) = setup();
    let mut waiting = queue.add(&Entry::default()).unwrap();
    let id = waiting.id().to_owned();
    let mut feed = super::Feed::default();
    let now = SystemTime::now();
    feed.refresh(&queue, now, false);
    let declined = Judgment {
        state: JudgeState::DeclinedByJudge(GivenVerdict {
            verdict: Verdict::Dangerous,
            reason: "Risk".into(),
            summary: String::new(),
        }),
        at: 1,
    };
    queue.set_judgment(&id, &declined).unwrap();
    waiting.keep_judgment();
    drop(waiting);
    let judgments = runtime.path().join("approval-queue/judgments");
    let paused = judgments.with_file_name("paused");
    std::fs::rename(&judgments, &paused).unwrap();
    let left = feed.refresh(&queue, now, false);
    assert_eq!(left.snapshot.unwrap().prompts, []);
    std::fs::rename(paused, judgments).unwrap();
    let restored = feed.refresh(&queue, now, false);
    assert_eq!(restored.departures.get(&id), Some(&declined));
    assert!(
        !feed
            .refresh(&queue, now, false)
            .departures
            .contains_key(&id)
    );
}

fn setup() -> (tempfile::TempDir, QueueFolder, Arc<Mailbox>, Window) {
    let runtime = tempfile::tempdir().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime.path());
    queue.create().unwrap();
    let mailbox = Arc::new(Mailbox::default());
    let window = WindowClient::new(Arc::clone(&mailbox), queue.open_list().unwrap());
    (runtime, queue, mailbox, Box::new(window))
}

fn approval() -> Judgment {
    Judgment {
        state: JudgeState::ApprovedByJudge(GivenVerdict {
            verdict: Verdict::Safe,
            reason: String::new(),
            summary: String::new(),
        }),
        at: 1,
    }
}

#[test]
fn should_deliver_unread_notices_after_removing_their_judgments() {
    let (_runtime, queue, mailbox, window) = setup();
    let mut feed = super::Feed::default();
    let mut expected = Vec::new();
    let mut publish = || {
        let update = feed.refresh(&queue, SystemTime::now(), false);
        mailbox.lock().publish(update);
    };
    for _ in 0..64 {
        let waiting = queue.add(&Entry::default()).unwrap();
        queue.set_judgment(waiting.id(), &approval()).unwrap();
        expected.push(waiting.id().to_owned());
        publish();
    }
    publish();
    let update = window.receive(WAIT).unwrap();
    assert_eq!(update.snapshot.unwrap().prompts, []);
    assert_eq!(update.notices, expected);
    publish();
    assert!(window.receive(Duration::ZERO).is_none());
}

#[test]
fn should_reconnect_without_replaying_commands_or_notices_after_a_worker_failure() {
    for link_first in [false, true] {
        let (_runtime, queue, mailbox, window) = setup();
        let waiting = queue.add(&Entry::default()).unwrap();
        let live = queue.add(&Entry::default()).unwrap();
        queue.set_judgment(live.id(), &approval()).unwrap();
        let mut expected = vec![live.id().to_owned()];
        for _ in 0..7 {
            let mut retained = queue.add(&Entry::default()).unwrap();
            queue.set_judgment(retained.id(), &approval()).unwrap();
            expected.push(retained.id().to_owned());
            retained.keep_judgment();
        }
        expected[1..].sort();
        let (entered, running) = mpsc::channel();
        let (fail, resume) = mpsc::channel();
        thread::scope(|scope| {
            let queue = &queue;
            let worker = scope.spawn(move || {
                let mut calls = Vec::new();
                mailbox.run_with(queue, |command| {
                    calls.push(command.clone());
                    if calls.len() == 1 {
                        if link_first {
                            commands::execute(queue, command, SystemTime::now)?;
                        }
                        entered.send(()).unwrap();
                        resume.recv_timeout(WAIT).unwrap();
                        panic!("worker interrupted");
                    }
                    commands::execute(queue, command, SystemTime::now)
                });
                calls
            });
            let initial = window.receive(WAIT).unwrap();
            assert_eq!(initial.notices, expected);
            let command = Command::Decide {
                target: initial
                    .snapshot
                    .unwrap()
                    .prompts
                    .into_iter()
                    .find(|p| p.target.id() == waiting.id())
                    .unwrap()
                    .target,
                decision: Decision::ApproveOnce,
                message: None,
            };
            let first = window.submit(command.clone()).unwrap();
            running.recv_timeout(WAIT).unwrap();
            let second = window.submit(Command::Mute(WAIT)).unwrap();
            fail.send(()).unwrap();
            let update = window.receive(WAIT).unwrap();
            assert!(update.interrupted);
            assert_eq!(update.notices, Vec::<String>::new());
            assert_eq!(update.results.len(), 2);
            for (result, expected) in update.results.iter().zip([first, second]) {
                assert_eq!(result.sequence, expected);
                assert_eq!(result.outcome, Outcome::Indeterminate);
            }
            assert!(queue.has_open_list().unwrap());
            assert_eq!(
                queue.answer_for(waiting.id()).unwrap(),
                link_first.then_some(Answer::ALLOW)
            );
            let mut snapshot = update.snapshot.unwrap();
            if snapshot.stale {
                assert_eq!(
                    window.submit(Command::Unmute),
                    Err(SubmitError::Unavailable)
                );
                let restored = window.receive(WAIT).unwrap();
                assert_eq!(restored.notices, Vec::<String>::new());
                snapshot = restored.snapshot.unwrap();
            }
            assert!(!snapshot.stale);
            for id in [waiting.id(), live.id()] {
                assert!(snapshot.prompts.iter().any(|p| p.target.id() == id));
            }
            assert_eq!(window.submit(Command::Unmute), Ok(second + 1));
            let results = window.close(WAIT);
            assert_eq!(results.len(), 1);
            assert_eq!(results[0].outcome, Outcome::Recorded);
            assert_eq!(worker.join().unwrap(), [command, Command::Unmute]);
            assert!(!queue.has_open_list().unwrap());
        });
    }
}

#[test]
fn should_bound_close_and_discard_queued_work_after_losing_contact() {
    let (_runtime, queue, mailbox, window) = setup();
    let (entered, running) = mpsc::channel();
    let (finish, resume) = mpsc::channel();
    thread::scope(|scope| {
        let queue = &queue;
        let worker = scope.spawn(move || {
            let mut calls = 0;
            mailbox.run_with(queue, |_| {
                calls += 1;
                entered.send(()).unwrap();
                resume.recv_timeout(WAIT).unwrap();
                Ok(())
            });
            calls
        });
        window.receive(WAIT).unwrap();
        let first = window.submit(Command::Unmute).unwrap();
        running.recv_timeout(WAIT).unwrap();
        let second = window.submit(Command::Mute(WAIT)).unwrap();
        let results = window.close(Duration::ZERO);
        assert_eq!(results.len(), 2);
        for (result, sequence) in results.iter().zip([first, second]) {
            assert_eq!(result.sequence, sequence);
            assert_eq!(result.outcome, Outcome::Indeterminate);
        }
        assert!(!queue.has_open_list().unwrap());
        finish.send(()).unwrap();
        assert_eq!(worker.join().unwrap(), 1);
    });
}
