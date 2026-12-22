use command_center_api::{
    Command, CommandHandle, CommandResult, SubmitError, Subscription, Update, Window,
    review::{GivenVerdict, JudgeState, Judgment, Verdict, millis_of},
};
use command_center_backend::{
    CommandCenter,
    answer::{Answer, Answers},
    entry::Entry,
    notification::NotificationReport,
    queue_folder::QueueFolder,
    request::AnswerFormat,
};
use command_center_rune::{Client, headless};
use rune::{Key, KeyEvent, Mods, QuitCleanupStatus, QuitReason, QuitResponse, Runtime};
use serde_json::json;
use std::{
    fs,
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant, SystemTime},
};
use tempfile::TempDir;

#[path = "rune_queue_test/recovery.rs"]
mod recovery;

const WAIT: Duration = Duration::from_secs(5);
const FRAME: f64 = 1.0 / 60.0;

fn queue() -> (TempDir, QueueFolder) {
    let runtime = TempDir::new().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime.path());
    queue.create().unwrap();
    (runtime, queue)
}

fn entry(tool: &str) -> Entry {
    Entry {
        host: "claude-code".into(),
        tool: tool.into(),
        ..Entry::default()
    }
}

struct TestWindow {
    window: Window,
    first: Mutex<Option<Update>>,
    paused: mpsc::Sender<()>,
    resume: Mutex<Option<mpsc::Receiver<()>>>,
    delivered: mpsc::Sender<CommandResult>,
    previous: Mutex<Vec<CommandResult>>,
}

impl Subscription for TestWindow {
    fn receive(&self, timeout: Duration) -> Option<Update> {
        for result in self.previous.lock().unwrap().drain(..) {
            let _ = self.delivered.send(result);
        }
        let mut update = if let Some(first) = self.first.lock().unwrap().take() {
            first
        } else {
            if let Some(resume) = self.resume.lock().unwrap().take() {
                self.paused.send(()).ok()?;
                resume.recv_timeout(WAIT).ok()?;
            }
            self.window.receive(timeout)?
        };
        if let Some(snapshot) = &mut update.snapshot {
            // The system socket reports the host queue's state, independent of this folder.
            snapshot.stopped = false;
        }
        self.previous.lock().unwrap().clone_from(&update.results);
        Some(update)
    }

    fn commands(&self) -> CommandHandle {
        self.window.commands()
    }

    fn submit(&self, command: Command) -> Result<u64, SubmitError> {
        self.window.submit(command)
    }

    fn close(self: Box<Self>, timeout: Duration) -> Vec<CommandResult> {
        self.window.close(timeout)
    }
}

fn until(rt: &mut Runtime<Client>, event: &str, ready: impl Fn(&Runtime<Client>) -> bool) {
    let deadline = Instant::now() + WAIT;
    while !ready(rt) {
        assert!(Instant::now() < deadline, "Timed out: {event}");
        thread::yield_now();
        if rt.quit_cleanup_status() == QuitCleanupStatus::Waiting {
            rt.poll_headless_quit_cleanup();
        } else {
            rt.frame(FRAME);
        }
    }
}

fn paused(queue: &QueueFolder) -> (Runtime<Client>, mpsc::Sender<()>) {
    paused_with_results(queue, mpsc::channel().0)
}

fn paused_with_results(
    queue: &QueueFolder,
    delivered: mpsc::Sender<CommandResult>,
) -> (Runtime<Client>, mpsc::Sender<()>) {
    let window = CommandCenter::new(queue.clone()).open_window().unwrap();
    let first = window.receive(WAIT).unwrap();
    let (paused, ready) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let mut rt = headless(Box::new(TestWindow {
        window,
        first: Mutex::new(Some(first)),
        paused,
        resume: Mutex::new(Some(resume)),
        delivered,
        previous: Mutex::default(),
    }));
    until(&mut rt, "first drawn snapshot", |rt| {
        rt.state.board.drawn().is_some()
    });
    ready.recv_timeout(WAIT).unwrap();
    assert!(queue.has_open_list().unwrap());
    (rt, release)
}

fn connected(queue: &QueueFolder) -> Runtime<Client> {
    let (rt, release) = paused(queue);
    release.send(()).unwrap();
    rt
}

fn close(rt: &mut Runtime<Client>) {
    assert_eq!(rt.request_quit(QuitReason::User), QuitResponse::Quit);
    until(rt, "cleanup", |rt| {
        rt.quit_cleanup_status() != QuitCleanupStatus::Waiting
    });
    assert_eq!(rt.quit_cleanup_status(), QuitCleanupStatus::Completed);
    assert!(rt.window_closed());
}

fn shows(rt: &Runtime<Client>, text: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| e.text.as_deref().is_some_and(|s| s.contains(text)))
}

fn tap(rt: &mut Runtime<Client>, key: Key) {
    let event = KeyEvent {
        key,
        mods: Mods::NONE,
    };
    rt.key(event.clone());
    rt.frame(FRAME);
    rt.key_up(event);
    rt.frame(FRAME);
}

fn click(rt: &mut Runtime<Client>, key: &str) {
    let (x, y) = rt.find(key).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(FRAME);
}

fn write(rt: &mut Runtime<Client>, field: &str, text: &str) {
    click(rt, field);
    rt.paste(text);
    rt.frame(FRAME);
    tap(rt, Key::Enter);
    assert!(shows(rt, text));
}

#[test]
fn should_record_a_decline_with_a_message() {
    let (_runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let mut rt = connected(&queue);
    write(&mut rt, "Message", "Use the other folder");
    tap(&mut rt, Key::Text("d".into()));
    close(&mut rt);
    assert_eq!(
        queue.answer_for(waiting.id()).unwrap(),
        Some(Answer::Deny {
            message: Some("Use the other folder".into())
        })
    );
    assert!(!queue.has_open_list().unwrap());
}

#[test]
fn should_finish_a_pending_approval_after_close_even_if_logout_ends_the_wait() {
    for logout in [false, true] {
        let (_runtime, queue) = queue();
        let waiting = queue.add(&entry("Bash")).unwrap();
        let (mut rt, release) = paused(&queue);
        click(&mut rt, "Approve once");
        assert!(shows(&rt, "Sending..."));
        assert_eq!(rt.request_quit(QuitReason::User), QuitResponse::Quit);
        assert_eq!(rt.quit_cleanup_status(), QuitCleanupStatus::Waiting);
        if logout {
            assert_eq!(rt.request_quit(QuitReason::SessionEnd), QuitResponse::Quit);
            assert_eq!(rt.quit_cleanup_status(), QuitCleanupStatus::SessionEnd);
            assert!(rt.window_closed());
        }
        release.send(()).unwrap();
        if !logout {
            until(&mut rt, "approval cleanup", Runtime::window_closed);
            assert_eq!(rt.quit_cleanup_status(), QuitCleanupStatus::Completed);
        }
        let deadline = Instant::now() + WAIT;
        while queue.has_open_list().unwrap() {
            assert!(Instant::now() < deadline, "Lease still open");
            thread::yield_now();
        }
        assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(Answer::ALLOW));
    }
}

fn verdict() -> Judgment {
    Judgment {
        at: millis_of(SystemTime::now()),
        state: JudgeState::Judged(GivenVerdict {
            verdict: Verdict::Safe,
            reason: "Reviewed".into(),
            summary: String::new(),
        }),
    }
}

#[test]
fn should_refuse_a_decision_when_the_verdict_changed_before_delivery() {
    let (_runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let (mut rt, release) = paused(&queue);
    queue.set_judgment(waiting.id(), &verdict()).unwrap();
    tap(&mut rt, Key::Text("a".into()));
    assert!(shows(&rt, "Sending..."));
    release.send(()).unwrap();
    until(&mut rt, "refusal", |rt| shows(rt, "Prompt changed"));
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), None);
    until(&mut rt, "new verdict", |rt| {
        rt.state.board.drawn().unwrap().snapshot.prompts[0]
            .details
            .judge
            .is_some()
    });
    click(&mut rt, "Approve once");
    close(&mut rt);
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(Answer::ALLOW));
}

#[test]
fn should_keep_choices_and_text_through_a_verdict_but_clear_both_on_a_form_change() {
    for change in ["verdict", "order", "remove", "question"] {
        let (runtime, queue) = queue();
        let mut prompt = entry("AskUserQuestion");
        prompt.answer_format = AnswerFormat::Arrays;
        prompt.input.insert(
            "questions".into(),
            json!([{
                "question":"Format?", "multiSelect":true,
                "options":[{"label":"A, B"},{"label":"C"},{"label":"D"}]
            }]),
        );
        let waiting = queue.add(&prompt).unwrap();
        let mut rt = connected(&queue);
        let old = rt.state.board.drawn().unwrap().snapshot.prompts[0]
            .target
            .clone();
        tap(&mut rt, Key::Text("2".into()));
        click(&mut rt, "option/0");
        write(&mut rt, "Type answer", "other, too");
        assert!(shows(&rt, "Selected"));
        if change == "verdict" {
            queue.set_judgment(waiting.id(), &verdict()).unwrap();
        } else {
            let question = &mut prompt.input["questions"][0];
            let options = question["options"].as_array_mut().unwrap();
            match change {
                "order" => options.swap(0, 1),
                "remove" => {
                    options.remove(2);
                }
                _ => question["question"] = json!("Another format?"),
            }
            let file = runtime
                .path()
                .join("approval-queue/entries")
                .join(format!("{}.json", waiting.id()));
            fs::write(file, serde_json::to_vec(&prompt).unwrap()).unwrap();
        }
        until(&mut rt, change, |rt| {
            let page = rt.state.board.drawn().unwrap();
            !page.snapshot.stale
                && page
                    .snapshot
                    .prompts
                    .first()
                    .is_some_and(|p| p.target != old)
        });
        let preserved = change == "verdict";
        assert_eq!(shows(&rt, "Selected"), preserved, "{change}");
        assert_eq!(shows(&rt, "other, too"), preserved, "{change}");
        click(&mut rt, "Send answers");
        if !preserved {
            assert!(shows(&rt, "Choose an option or type an answer"));
        }
        close(&mut rt);
        let answer = queue.answer_for(waiting.id()).unwrap();
        if preserved {
            let Some(Answer::Allow {
                answers: Some(Answers::Arrays(parts)),
                ..
            }) = answer
            else {
                panic!("Missing form answer")
            };
            assert_eq!(parts["Format?"], ["A, B", "C", "other, too"]);
        } else {
            assert_eq!(answer, None, "{change}");
        }
    }
}

#[test]
fn should_mute_unmute_and_dismiss_the_drawn_incident() {
    let (_runtime, queue) = queue();
    let now = millis_of(SystemTime::now());
    let report = NotificationReport::parse(
        &json!({
            "version":1, "kind":"notification", "state":"active", "id":"build",
            "host":"antigravity", "user":"tester", "sent_at":now, "title":"Build complete"
        })
        .to_string(),
    )
    .unwrap();
    queue.report_notification(&report, now, true).unwrap();
    let mut rt = connected(&queue);
    assert!(shows(&rt, "Build complete"));
    click(&mut rt, "Mute 10 min");
    until(&mut rt, "mute", |rt| {
        rt.state.board.drawn().unwrap().mute_minutes_left() == Some(10)
    });
    assert!(queue.pings_muted_until().is_some());
    click(&mut rt, "Unmute");
    until(&mut rt, "unmute", |rt| {
        rt.state
            .board
            .drawn()
            .unwrap()
            .mute_minutes_left()
            .is_none()
    });
    assert_eq!(queue.pings_muted_until(), None);
    click(&mut rt, "Dismiss");
    until(&mut rt, "dismissal", |rt| {
        rt.state
            .board
            .drawn()
            .unwrap()
            .snapshot
            .notifications
            .is_empty()
    });
    close(&mut rt);
    assert_eq!(queue.notifications(now / 1000).unwrap(), []);
}

#[test]
fn should_keep_separate_leases_and_record_only_the_first_answer() {
    let (_runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let (mut second, release) = paused(&queue);
    let first_queue = queue.clone();
    thread::spawn(move || {
        let mut first = connected(&first_queue);
        click(&mut first, "Approve once");
        close(&mut first);
    })
    .join()
    .unwrap();
    assert!(queue.has_open_list().unwrap());
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(Answer::ALLOW));
    click(&mut second, "Decline");
    assert!(shows(&second, "Sending..."));
    release.send(()).unwrap();
    until(&mut second, "competing answer refused", |rt| {
        shows(rt, "Prompt has its answer")
    });
    close(&mut second);
    assert!(!queue.has_open_list().unwrap());
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(Answer::ALLOW));
}
