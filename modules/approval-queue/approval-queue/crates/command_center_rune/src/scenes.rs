use crate::Client;
use command_center_api::{
    Actions, EntryKind, Field, FieldValue, Prompt, PromptDetails, ReadStatus, Snapshot, Target,
    Update,
    notification::{ActiveNotification, ListedNotification, NotificationContent},
    question::{Choice, Question},
    review::{DeclineDeadline, GivenVerdict, JudgeState, Judgment, Verdict},
    session::{Activity, ListedSession, SessionState},
};

pub(super) const NOW: u64 = 1_800_000_000_000;
type Scene = (&'static str, fn(&mut Client));

pub(super) const SCENES: &[Scene] = &[
    ("empty", |c| show(c, Snapshot::default())),
    ("stopped", |c| {
        show(
            c,
            Snapshot {
                stopped: true,
                ..Snapshot::default()
            },
        );
    }),
    ("stale", |c| {
        show(
            c,
            Snapshot {
                stale: true,
                errors: vec!["Queue worker disconnected".into()],
                ..sample()
            },
        );
    }),
    ("error", |c| {
        show(
            c,
            Snapshot {
                errors: vec![
                    "Cannot read session reports".into(),
                    "Unreadable judgment: 17".into(),
                ],
                ..sample()
            },
        );
    }),
    ("review", |c| show(c, sample())),
    ("safe", |c| show(c, judged(Verdict::Safe))),
    ("capped", |c| show(c, judged(Verdict::Capped))),
    ("suspicious", |c| show(c, judged(Verdict::Suspicious))),
    ("dangerous", |c| show(c, judged(Verdict::Dangerous))),
    ("approved", |c| {
        show(c, decided(Verdict::Safe, JudgeState::ApprovedByJudge));
    }),
    ("declined", |c| {
        show(c, decided(Verdict::Dangerous, JudgeState::DeclinedByJudge));
    }),
    ("manual", |c| {
        let mut snapshot = judged(Verdict::Dangerous);
        snapshot.prompts[0].details.actions.deadline = None;
        show(c, snapshot);
    }),
    ("question", |c| select(c, "prompt/2")),
    ("edit", |c| select(c, "prompt/3")),
    ("notification", |c| select(c, "notice/build")),
    ("long-title", |c| {
        let mut snapshot = sample();
        snapshot.prompts[0].details.title = Some("Compare the staging and production builds before publishing the latest documentation for all supported platforms and package managers".into());
        show(c, snapshot);
    }),
    ("narrow", |c| show(c, sample())),
];

fn show(client: &mut Client, snapshot: Snapshot) {
    client.board.poll(
        0.0,
        0,
        NOW,
        Some(Update {
            snapshot: Some(snapshot),
            ..Update::default()
        }),
    );
}

fn select(client: &mut Client, key: &str) {
    show(client, sample());
    client.board.select(key.into(), 0);
}

const CLOSED: Actions = Actions {
    approve_from: None,
    decline: false,
    deadline: None,
};

fn decided(verdict: Verdict, decision: fn(GivenVerdict) -> JudgeState) -> Snapshot {
    let mut snapshot = judged(verdict);
    let d = &mut snapshot.prompts[0].details;
    if let Some(Judgment {
        state: JudgeState::Judged(given),
        ..
    }) = d.judge.take()
    {
        d.judge = Some(Judgment {
            state: decision(given),
            at: NOW,
        });
    }
    d.actions = CLOSED;
    snapshot
}

fn judged(verdict: Verdict) -> Snapshot {
    let mut snapshot = sample();
    let d = &mut snapshot.prompts[0].details;
    let (command, summary, reason) = match verdict {
        Verdict::Safe | Verdict::Capped => (
            "cargo fmt --all --check",
            "Check formatting",
            "Reads the workspace without editing files.",
        ),
        Verdict::Suspicious => (
            "cargo update",
            "Update locked dependencies",
            "The update affects all workspace dependencies.",
        ),
        Verdict::Dangerous => (
            "git push --force origin main",
            "Replace the remote branch",
            "Commits published by others could be lost.",
        ),
    };
    d.fields[0].value = FieldValue::Command(command.into());
    d.title = Some(summary.into());
    d.summary = command.into();
    d.judge = Some(Judgment {
        state: JudgeState::Judged(GivenVerdict {
            verdict,
            reason: reason.into(),
            summary: summary.into(),
        }),
        at: NOW
            - if verdict == Verdict::Suspicious {
                62_000
            } else {
                2000
            },
    });
    d.actions = Actions {
        approve_from: Some(if verdict == Verdict::Dangerous {
            NOW + 8000
        } else {
            0
        }),
        decline: true,
        deadline: None,
    };
    if matches!(verdict, Verdict::Dangerous | Verdict::Suspicious) {
        d.actions.deadline = Some(DeclineDeadline {
            fill_from: NOW - 2000,
            at: NOW
                + if verdict == Verdict::Dangerous {
                    10_500
                } else {
                    3000
                },
        });
    }
    snapshot
}

fn prompt(id: u64, title: &str, tool: &str, summary: &str) -> Prompt {
    let received_millis = NOW - 180_000 + id * 40_000;
    Prompt {
        target: Target::new(id.to_string(), id.to_le_bytes().to_vec()),
        details: PromptDetails {
            received: received_millis / 1000,
            received_millis,
            kind: EntryKind::Permission,
            user: "developer".into(),
            user_is_verified: true,
            host: "workstation".into(),
            session: "build-docs".into(),
            folder: "/project/manual".into(),
            mode: "default".into(),
            tool: tool.into(),
            title: Some(title.into()),
            title_pending: false,
            summary: summary.into(),
            fields: Vec::new(),
            questions: None,
            reason: None,
            list_only: false,
            judge: None,
            read_status: ReadStatus::Published,
            actions: Actions {
                approve_from: Some(0),
                decline: true,
                deadline: None,
            },
        },
    }
}

pub(super) fn sample() -> Snapshot {
    let mut command = prompt(
        1,
        "Run the workspace tests",
        "Shell",
        "cargo test --locked --workspace",
    );
    command.details.fields.push(Field {
        name: "Command".into(),
        value: FieldValue::Command(command.details.summary.clone()),
    });
    command.details.judge = Some(Judgment {
        state: JudgeState::InReview {
            judging: true,
            messages: 3,
        },
        at: NOW - 2000,
    });
    command.details.actions = CLOSED;
    let mut question = prompt(
        2,
        "Select a documentation format",
        "AskUserQuestion",
        "Which formats should the build produce?",
    );
    question.details.kind = EntryKind::Question;
    question.details.questions = Some(vec![Question {
        question: "Which formats should the build produce?".into(),
        header: "Formats".into(),
        multi_select: true,
        options: [
            ("HTML", "Publish to the web"),
            ("PDF", "Prepare a printable copy"),
        ]
        .into_iter()
        .map(|(label, description)| Choice {
            label: label.into(),
            description: description.into(),
        })
        .collect(),
    }]);
    let mut edit = prompt(3, "Update the sample settings", "Edit", "settings.toml");
    edit.details.fields.push(Field {
        name: "settings.toml".into(),
        value: FieldValue::Edit {
            before: "[network]\nretries = 1\ntimeout = 5".into(),
            after: "[network]\nretries = 3\ntimeout = 5".into(),
        },
    });
    let notification = ListedNotification {
        key: "build".into(),
        id: "build".into(),
        notification: ActiveNotification {
            user: "developer".into(),
            user_is_verified: true,
            incident_sent_at: NOW - 5000,
            created_at: NOW / 1000 - 5,
            created_at_millis: NOW - 5000,
            content: NotificationContent {
                host: "workstation".into(),
                title: "Preview ready".into(),
                body: Some("The manual is ready for review.".into()),
                session: Some("build-docs".into()),
                folder: Some("/project/manual".into()),
            },
        },
    };
    let sessions = [
        ("build-docs", Activity::Active),
        ("check-links", Activity::Waiting),
        ("export", Activity::Idle),
    ]
    .into_iter()
    .map(|(id, activity)| ListedSession {
        session: id.into(),
        state: SessionState {
            user: "developer".into(),
            user_is_verified: true,
            host: "workstation".into(),
            folder: "/project/manual".into(),
            pid: 100,
            activity,
            activity_id: None,
            since: NOW / 1000 - 125,
            waits_for: if activity == Activity::Waiting {
                vec!["Check documentation links".into()]
            } else {
                vec![]
            },
            sent_at: NOW / 1000,
        },
    })
    .collect();
    Snapshot {
        prompts: vec![command, question, edit],
        notifications: vec![notification],
        sessions,
        ..Snapshot::default()
    }
}
