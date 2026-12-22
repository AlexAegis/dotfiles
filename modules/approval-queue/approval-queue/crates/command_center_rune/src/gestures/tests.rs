use super::*;
use crate::{
    Client,
    scenes::{NOW, SCENES, sample},
};
use command_center_api::{CommandResult, Outcome, ReadStatus, Snapshot, SubmitError};

mod feedback;

impl Board {
    fn key(&mut self, input: Input, repeat: bool, text: &str, commits: u64) -> Effect {
        self.key_down(input, None, repeat, text, commits)
    }

    fn release(&mut self, key: AnswerKey, commits: u64) -> Effect {
        self.key_up(KeyId::Logical(key), Some(key), commits)
    }
}

fn update(snapshot: Snapshot) -> Update {
    Update {
        snapshot: Some(snapshot),
        ..Update::default()
    }
}

fn result(sequence: u64, outcome: Outcome) -> Update {
    Update {
        results: vec![CommandResult { sequence, outcome }],
        ..Update::default()
    }
}

fn scene(name: &str) -> Board {
    let mut client = Client::default();
    let initialize = SCENES.iter().find(|(key, _)| *key == name).unwrap().1;
    initialize(&mut client);
    client.board.poll(0.1, 1, NOW, None);
    client.board
}

fn press(board: &mut Board, key: AnswerKey) {
    let press = board.key(Input::Answer(key), false, "", 2);
    assert!(matches!(press, Effect::None));
}

fn refuse(board: &mut Board, key: AnswerKey) {
    press(board, key);
    assert!(board.gestures.held.is_none());
    assert!(matches!(board.release(key, 2), Effect::None));
}

fn send(board: &mut Board, key: AnswerKey) -> commands::Submission {
    press(board, key);
    let Effect::Submit(submission) = board.release(key, 3) else {
        panic!("no command: {:?}", board.gestures.status)
    };
    submission
}

#[test]
fn should_wait_for_a_frame_showing_an_open_approval_even_with_a_result() {
    for result in [None, Some(Update::default())] {
        let mut board = scene("dangerous");
        board.poll(7.6, 2, NOW + 7600, None);
        press(&mut board, AnswerKey::Approve);
        assert!(board.gestures.held.is_none());
        assert!(board.poll(8.3, 3, NOW + 8300, result));
        assert!(board.newest().unwrap().can_approve());
        assert!(!board.drawn().unwrap().can_approve());
        assert!(matches!(board.release(AnswerKey::Approve, 4), Effect::None));
        refuse(&mut board, AnswerKey::Approve);
        board.poll(8.3, 4, NOW + 8300, None);
        refuse(&mut board, AnswerKey::Approve);
        board.poll(8.4, 5, NOW + 8400, None);
        let command = send(&mut board, AnswerKey::Approve).command;
        assert!(matches!(
            command,
            Command::Decide {
                decision: Decision::ApproveOnce,
                ..
            }
        ));
    }
}

#[test]
fn should_keep_a_decline_across_the_approval_deadline() {
    let mut board = scene("dangerous");
    board.poll(7.6, 2, NOW + 7600, None);
    press(&mut board, AnswerKey::Decline);
    board.poll(8.3, 3, NOW + 8300, None);
    let Effect::Submit(answer) = board.release(AnswerKey::Decline, 3) else {
        panic!()
    };
    assert!(matches!(
        answer.command,
        Command::Decide {
            decision: Decision::Decline,
            ..
        }
    ));
}

#[test]
fn should_cancel_a_press_when_the_issue_or_read_status_changes() {
    for change in ["reissue", "degraded", "reverted", "interrupted"] {
        let mut board = scene("safe");
        let mut snapshot = board.newest().unwrap().snapshot.as_ref().clone();
        let prompt = &mut snapshot.prompts[0];
        let mut update = Update::default();
        match change {
            "reissue" => prompt.target = sample().prompts[0].target.clone(),
            "degraded" => prompt.details.read_status = ReadStatus::Degraded,
            "reverted" => {
                update.changed_prompts.insert(prompt.target.id().into());
            }
            _ => update.interrupted = true,
        }
        press(&mut board, AnswerKey::Approve);
        update.snapshot = Some(snapshot);
        board.poll(0.3, 3, NOW, Some(update));
        assert!(board.gestures.held.is_none());
        assert!(matches!(board.release(AnswerKey::Approve, 4), Effect::None));
        assert_eq!(board.gestures.status.as_deref(), Some(QUEUE_CHANGED));
        board.poll(0.4, 4, NOW, None);
        send(&mut board, AnswerKey::Approve);
    }
}

#[test]
fn should_ignore_repeats_and_cancel_for_another_key_or_focus_loss() {
    for other in [
        None,
        Some(Input::Escape),
        Some(Input::Other),
        Some(Input::Answer(AnswerKey::Decline)),
        Some(Input::Answer(AnswerKey::Enter)),
    ] {
        let mut board = scene("safe");
        press(&mut board, AnswerKey::Approve);
        board.key(Input::Answer(AnswerKey::Approve), true, "", 2);
        assert!(board.gestures.held.is_some());
        if let Some(input) = other {
            assert!(!matches!(board.key(input, false, "", 2), Effect::Submit(_)));
            if let Input::Answer(key) = input {
                assert!(matches!(board.release(key, 2), Effect::None));
            }
        } else {
            board.gestures.focus(false, board.clock);
        }
        assert!(board.gestures.held.is_none());
        let release = board.release(AnswerKey::Approve, 2);
        if other.is_some() {
            assert!(matches!(release, Effect::None));
        } else {
            assert!(matches!(release, Effect::Pass));
        }
        send(&mut board, AnswerKey::Approve);
    }
}

#[test]
fn should_cancel_approval_on_a_repeat_of_a_different_key() {
    let mut board = scene("safe");
    press(&mut board, AnswerKey::Decline);
    board.key(Input::Escape, false, "", 2);
    press(&mut board, AnswerKey::Approve);
    assert!(board.gestures.held.is_some());
    board.key(Input::Answer(AnswerKey::Decline), true, "", 2);
    assert!(board.gestures.held.is_none());
    for key in [AnswerKey::Approve, AnswerKey::Decline] {
        assert!(matches!(board.release(key, 2), Effect::None));
    }
    send(&mut board, AnswerKey::Approve);
}

#[test]
fn should_restart_quiet_time_on_release_even_if_closed_or_closing_a_draft() {
    for name in ["safe", "review", "question", "manual"] {
        let mut board = scene(name);
        let draft = matches!(name, "question" | "manual");
        let key = if draft {
            let edit = if name == "manual" {
                Input::Message
            } else {
                Input::Type
            };
            assert!(matches!(board.key(edit, false, "", 1), Effect::Edit(_)));
            AnswerKey::Enter
        } else {
            AnswerKey::Approve
        };
        press(&mut board, key);
        assert!(board.draft.is_none());
        let (release, quit) = if draft { (0.5, 1.2) } else { (1.0, 1.6) };
        board.poll(release, 3, NOW - 5000, None);
        assert_eq!(
            matches!(board.release(key, 3), Effect::Submit(_)),
            name == "safe"
        );
        board.poll(quit, 4, NOW + 5000, None);
        assert!(matches!(board.key(Input::Quit, false, "", 4), Effect::None));
        board.poll(quit + 1.1, 5, NOW, None);
        assert!(matches!(board.key(Input::Quit, false, "", 5), Effect::Quit));
    }
}

#[test]
fn should_count_repeated_closed_keys_but_ignore_review_progress() {
    for (time, quits) in [(1.6, false), (1.701, true)] {
        let mut board = scene("review");
        press(&mut board, AnswerKey::Approve);
        board.poll(0.7, 2, NOW, None);
        board.key(Input::Answer(AnswerKey::Approve), true, "", 2);
        assert!(board.gestures.held.is_none());
        let mut snapshot = board.newest().unwrap().snapshot.as_ref().clone();
        let judge = snapshot.prompts[0].details.judge.as_mut().unwrap();
        judge.at += 1;
        judge.state = JudgeState::InReview {
            judging: true,
            messages: 13,
        };
        board.poll(time, 3, NOW, Some(update(snapshot)));
        assert_eq!(
            matches!(board.key(Input::Quit, false, "", 3), Effect::Quit),
            quits
        );
        assert!(matches!(board.release(AnswerKey::Approve, 3), Effect::None));
    }
}

#[test]
fn should_restart_quiet_time_on_selection_verdict_and_action_changes() {
    for input in [Input::Mute(SHORT_MUTE), Input::Quit] {
        for change in ["selection", "verdict", "approval"] {
            let mut board = scene("dangerous");
            let mut snapshot = board.newest().unwrap().snapshot.as_ref().clone();
            match change {
                "selection" => {
                    snapshot.prompts.remove(0);
                }
                "verdict" => snapshot.prompts[0].details.judge = None,
                _ => snapshot.prompts[0].details.actions.approve_from = Some(0),
            }
            board.poll(5.0, 2, NOW, Some(update(snapshot)));
            assert!(matches!(board.key(input, false, "", 2), Effect::None));
            board.poll(6.01, 3, NOW, None);
            assert!(matches!(
                board.key(input, false, "", 3),
                Effect::Submit(_) | Effect::Quit
            ));
        }
    }
}

#[test]
fn should_restart_quiet_time_when_judging_changes_or_a_decision_reopens() {
    for input in [
        Input::Mute(SHORT_MUTE),
        Input::Mute(LONG_MUTE),
        Input::Unmute,
        Input::Quit,
    ] {
        for judging in [true, false] {
            for (time, quiet) in [(2.999, false), (3.0, true)] {
                let mut board = scene(if judging { "review" } else { "safe" });
                let change = if judging {
                    let mut snapshot = board.newest().unwrap().snapshot.as_ref().clone();
                    snapshot.prompts[0].details.judge.as_mut().unwrap().state =
                        JudgeState::InReview {
                            judging: false,
                            messages: 3,
                        };
                    update(snapshot)
                } else {
                    let submission = send(&mut board, AnswerKey::Decline);
                    board.gestures.submitted(submission.pending, Ok(1));
                    result(1, Outcome::Refused("Try again".into()))
                };
                board.poll(2.0, 2, NOW, Some(change));
                board.poll(time, 3, NOW, None);
                assert_eq!(
                    matches!(
                        board.key(input, false, "", 3),
                        Effect::Submit(_) | Effect::Quit
                    ),
                    quiet
                );
            }
        }
    }
}

#[test]
fn should_bind_dismissals_to_one_incident_and_reopen_after_failure() {
    for outcome in [Outcome::Refused("changed".into()), Outcome::Indeterminate] {
        let mut board = scene("notification");
        let mut snapshot = board.newest().unwrap().snapshot.as_ref().clone();
        let incident = NOW + 1;
        snapshot.notifications[0].notification.incident_sent_at = incident;
        press(&mut board, AnswerKey::Decline);
        board.poll(2.0, 2, NOW, Some(update(snapshot)));
        assert!(matches!(board.release(AnswerKey::Decline, 2), Effect::None));
        refuse(&mut board, AnswerKey::Decline);
        assert_eq!(board.gestures.status.as_deref(), Some(QUEUE_CHANGED));
        board.poll(2.1, 3, NOW, None);
        let submission = send(&mut board, AnswerKey::Decline);
        assert_eq!(
            submission.command,
            Command::Dismiss {
                key: "build".into(),
                incident_sent_at: incident
            }
        );
        board.gestures.submitted(submission.pending, Ok(4));
        refuse(&mut board, AnswerKey::Enter);
        board.poll(2.2, 4, NOW, Some(result(4, outcome)));
        refuse(&mut board, AnswerKey::Enter);
        board.poll(2.3, 5, NOW, None);
        send(&mut board, AnswerKey::Enter);
    }
}

#[test]
fn should_close_after_unavailability_until_a_fresh_snapshot_and_never_repeat_an_answer() {
    let mut board = scene("safe");
    let snapshot = board.newest().unwrap().snapshot.as_ref().clone();
    let first = send(&mut board, AnswerKey::Approve);
    board
        .gestures
        .submitted(first.pending, Err(SubmitError::Full));
    assert_eq!(board.gestures.status.as_deref(), Some("Command queue full"));
    let second = send(&mut board, AnswerKey::Decline);
    board
        .gestures
        .submitted(second.pending, Err(SubmitError::Unavailable));
    refuse(&mut board, AnswerKey::Approve);
    assert_eq!(board.gestures.status.as_deref(), Some(UNAVAILABLE));
    board.poll(0.1, 3, NOW, Some(update(snapshot.clone())));
    refuse(&mut board, AnswerKey::Approve);
    board.poll(1.1, 4, NOW, None);
    let third = send(&mut board, AnswerKey::Approve);
    board.gestures.submitted(third.pending, Ok(1));
    board.poll(
        1.2,
        5,
        NOW,
        Some(update(Snapshot {
            stale: true,
            ..snapshot.clone()
        })),
    );
    assert_eq!(board.gestures.pending(), [1]);
    refuse(&mut board, AnswerKey::Decline);
    board.poll(
        1.3,
        6,
        NOW,
        Some(Update {
            snapshot: Some(snapshot),
            ..result(1, Outcome::Recorded)
        }),
    );
    board.poll(1.4, 7, NOW, None);
    assert_eq!(board.gestures.pending(), Vec::<u64>::new());
    refuse(&mut board, AnswerKey::Decline);
    assert_eq!(
        board.gestures.status.as_deref(),
        Some("The prompt has its answer")
    );
}

#[test]
fn should_bound_in_flight_commands_and_preserve_pending_sequences_at_quit() {
    let mut board = scene("safe");
    for sequence in 1..=32 {
        let Effect::Submit(submission) = board.submit(Command::Unmute) else {
            panic!()
        };
        board.gestures.submitted(submission.pending, Ok(sequence));
    }
    assert!(matches!(board.submit(Command::Unmute), Effect::None));
    assert_eq!(board.gestures.status.as_deref(), Some("Command queue full"));
    let pending = board.gestures.pending();
    assert_eq!(pending, (1..=32).collect::<Vec<_>>());
    board.gestures.close();
    let late = result(1, Outcome::Refused("late".into()));
    assert!(!board.poll(0.3, 2, NOW, Some(late)));
    assert_eq!(board.gestures.pending(), pending);
    for name in ["safe", "notification"] {
        let mut board = scene(name);
        board.gestures.close();
        for action in [
            Control::Approve,
            Control::Decline,
            Control::Dismiss,
            Control::Mute(SHORT_MUTE),
            Control::Unmute,
        ] {
            assert!(matches!(
                board.activate(action, true, true, 3),
                Effect::None
            ));
        }
        refuse(&mut board, AnswerKey::Enter);
        assert!(matches!(
            board.submit(Command::Mute(LONG_MUTE)),
            Effect::None
        ));
    }
}
