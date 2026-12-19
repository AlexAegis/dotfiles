mod list_screen;
mod queue_folder_setup;
#[path = "list_pass/refresh_errors.rs"]
mod refresh_errors;

use std::{
    cell::Cell,
    collections::BTreeSet,
    fs,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use approval_queue::{
    button_effects::{MOVING_BORDER_STEP_MILLIS, ring_of},
    buttons::AnswerButton,
    command_center_page::CommandCenterPage,
    float_in_sound::FloatInSound,
    float_ins::{FLOAT_IN_LANDING_MILLIS, FLOAT_IN_SLIDE_MILLIS, MAX_FLOAT_INS},
    judge_deadlines::millis_of,
    judge_lines::{GivenVerdict, Verdict},
    judge_state::{JudgeState, Judgment},
    key::Key,
    list_clock::{ANIMATION_FRAME, ListClock, MOVING_BORDER_FRAME},
    list_pass::list_pass,
    list_state::{ListState, SAME_KEY_WINDOW},
    queue_folder::QueueFolder,
    verdict_badge::Badge,
};
use list_screen::{assert_shows, lines_of};
use queue_folder_setup::{entry, queue};
use ratatui::{Terminal, backend::TestBackend, layout::Rect};

const CLOCK_STEP: Duration = Duration::from_millis(100);

struct MovingClock {
    start: Instant,
    now: Cell<Instant>,
    wall: Cell<SystemTime>,
}

impl MovingClock {
    fn new() -> Self {
        let start = Instant::now();
        let ring = ring_of(Rect::new(0, 0, 11, 3)).len() as u64;
        let border_round = MOVING_BORDER_STEP_MILLIS * ring;
        let real = millis_of(SystemTime::now());
        Self {
            start,
            now: Cell::new(start),
            wall: Cell::new(UNIX_EPOCH + Duration::from_millis(real - real % border_round)),
        }
    }

    fn tick(&self) -> Instant {
        let now = self.now.get();
        self.now.set(now + CLOCK_STEP);
        now
    }

    fn after(&self, milliseconds: u64) -> Instant {
        self.start + Duration::from_millis(milliseconds)
    }
}

struct ListLoop {
    terminal: Terminal<TestBackend>,
    state: ListState,
    list_clock: ListClock,
    feed: approval_queue::Feed,
    moving_clock: MovingClock,
}

impl ListLoop {
    fn new() -> Self {
        Self {
            terminal: Terminal::new(TestBackend::new(80, 24)).unwrap(),
            state: ListState::default(),
            list_clock: ListClock::default(),
            feed: approval_queue::Feed::default(),
            moving_clock: MovingClock::new(),
        }
    }

    fn pass(&mut self, queue: &QueueFolder) -> Duration {
        let moving_clock = &self.moving_clock;
        list_pass(
            &mut self.terminal,
            CommandCenterPage::Queue,
            self.list_clock
                .is_read_due(moving_clock.now.get())
                .then(|| self.feed.refresh(queue, moving_clock.wall.get(), false)),
            &mut self.state,
            &mut self.list_clock,
            || moving_clock.tick(),
            || moving_clock.wall.get(),
        )
        .unwrap()
    }

    fn lines(&self) -> Vec<String> {
        lines_of(self.terminal.backend().buffer())
    }
}

#[test]
fn should_note_the_read_of_the_folder_with_the_time_after_the_read() {
    let (_runtime_folder, queue) = queue();
    let mut list = ListLoop::new();
    assert_eq!(list.pass(&queue), Duration::from_millis(150));
    assert!(!list.list_clock.is_read_due(list.moving_clock.after(349)));
    assert!(list.list_clock.is_read_due(list.moving_clock.after(350)));
}

#[test]
fn should_draw_the_tab_bar_in_the_first_row_and_the_queue_page_below_it() {
    let (_runtime_folder, queue) = queue();
    let mut list = ListLoop::new();
    list.pass(&queue);
    let lines = list.lines();
    assert_eq!(lines[0], " Queue");
    assert!(
        lines[1].starts_with("┌ approval-queue: 0 waiting "),
        "{lines:?}"
    );
}

#[test]
fn should_read_the_folder_only_when_250_ms_passed_since_the_last_read() {
    let (_runtime_folder, queue) = queue();
    let _first = queue.add(&entry("Bash")).unwrap();
    let mut list = ListLoop::new();
    list.pass(&queue);
    let _second = queue.add(&entry("Bash")).unwrap();
    list.pass(&queue);
    assert_eq!(list.state.entries().len(), 1);
    list.pass(&queue);
    assert_eq!(list.state.entries().len(), 2);
}

#[test]
fn should_let_the_focus_keys_act_on_the_buttons_that_the_pass_drew() {
    let (_runtime_folder, queue) = queue();
    let _waiting = queue.add(&entry("Bash")).unwrap();
    let mut list = ListLoop::new();
    list.pass(&queue);
    assert_shows(&list.lines(), " Approve │ │ Decline │");
    let now = list.moving_clock.now.get();
    assert_eq!(list.state.focused_button(), Some(AnswerButton::Approve));
    list.state.press(Key::Right, now);
    assert_eq!(list.state.focused_button(), Some(AnswerButton::Decline));
    list.terminal.backend_mut().resize(80, 16);
    list.pass(&queue);
    assert!(!list.lines().iter().any(|line| line.contains("│ Approve │")));
    assert_eq!(list.state.focused_button(), None);
    list.state.press(Key::Tab, now);
    assert_eq!(list.state.notice(), Some("Key Tab has no function"));
}

#[test]
fn should_draw_the_pressed_look_until_the_answer_fires_and_wait_no_longer_than_its_due_time() {
    let (_runtime_folder, queue) = queue();
    let _waiting = queue.add(&entry("Bash")).unwrap();
    let mut list = ListLoop::new();
    list.pass(&queue);
    let at_once = list.moving_clock.after(1);
    list.moving_clock.now.set(at_once);
    assert_eq!(list.state.press(Key::Character('a'), at_once), None);
    assert_eq!(list.pass(&queue), ANIMATION_FRAME);
    assert_shows(&list.lines(), "  Approve│");
    list.moving_clock.now.set(list.moving_clock.after(480));
    assert_eq!(list.pass(&queue), Duration::from_millis(21));
    assert_shows(&list.lines(), "  Approve│");
    assert!(list.state.due_answer(at_once + SAME_KEY_WINDOW).is_some());
    list.moving_clock.now.set(list.moving_clock.after(1_101));
    assert_eq!(list.pass(&queue), MOVING_BORDER_FRAME);
    assert_shows(&list.lines(), " Approve │");
}

#[test]
fn should_float_in_a_verdict_that_a_pass_reads_and_draw_every_frame_while_it_moves() {
    let (_runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let review = JudgeState::InReview {
        judging: false,
        messages: 0,
    };
    queue
        .set_judgment(
            waiting.id(),
            &Judgment {
                state: review,
                at: 0,
            },
        )
        .unwrap();
    let mut list = ListLoop::new();
    assert_eq!(list.pass(&queue), MOVING_BORDER_FRAME);
    let verdict = JudgeState::Judged(GivenVerdict {
        verdict: Verdict::Capped,
        reason: String::new(),
        summary: String::new(),
    });
    let at = millis_of(list.moving_clock.wall.get());
    queue
        .set_judgment(waiting.id(), &Judgment { state: verdict, at })
        .unwrap();
    list.moving_clock.now.set(list.moving_clock.after(1000));
    assert_eq!(list.pass(&queue), ANIMATION_FRAME);
    let shown = list.state.effects().float_ins().shown(1_000).count();
    assert_eq!(shown, 1);
}

#[test]
fn should_read_the_judgment_of_a_draft_whose_entry_left_and_show_that_the_judge_declined() {
    let (_runtime_folder, queue) = queue();
    let mut waiting = queue.add(&entry("Bash")).unwrap();
    let mut list = ListLoop::new();
    list.pass(&queue);
    let now = list.moving_clock.now.get();
    for key in ['m', 'w', 'a', 'i', 't'] {
        list.state.press(Key::Character(key), now);
    }
    let declined = Judgment {
        state: JudgeState::DeclinedByJudge(GivenVerdict {
            verdict: Verdict::Dangerous,
            reason: "Not its folder".to_owned(),
            summary: String::new(),
        }),
        at: 1_795_000_012_500,
    };
    queue.set_judgment(waiting.id(), &declined).unwrap();
    waiting.keep_judgment();
    drop(waiting);
    list.moving_clock.now.set(list.moving_clock.after(1000));
    list.pass(&queue);
    assert_eq!(list.state.entries().len(), 0);
    assert_eq!(list.state.message(), Some("wait"));
    assert_shows(
        &list.lines(),
        "The judge declined the prompt. Esc closes the message.",
    );
}

fn given_dangerous() -> GivenVerdict {
    GivenVerdict {
        verdict: Verdict::Dangerous,
        reason: "Not its folder".to_owned(),
        summary: String::new(),
    }
}

#[test]
fn should_float_in_the_decline_of_the_judge_that_a_pass_reads_for_a_prompt_that_left() {
    let (_runtime_folder, queue) = queue();
    let mut waiting = queue.add(&entry("Bash")).unwrap();
    let dangerous = Judgment {
        state: JudgeState::Judged(given_dangerous()),
        at: 0,
    };
    queue.set_judgment(waiting.id(), &dangerous).unwrap();
    let mut list = ListLoop::new();
    list.pass(&queue);
    let declined = Judgment {
        state: JudgeState::DeclinedByJudge(given_dangerous()),
        at: 12_500,
    };
    queue.set_judgment(waiting.id(), &declined).unwrap();
    waiting.keep_judgment();
    drop(waiting);
    list.moving_clock.now.set(list.moving_clock.after(1000));
    assert_eq!(list.pass(&queue), ANIMATION_FRAME);
    assert_eq!(list.state.entries().len(), 0);
    let events: Vec<Badge> = list
        .state
        .effects()
        .float_ins()
        .shown(1_000)
        .map(|item| item.event)
        .collect();
    assert_eq!(events, [Badge::DeclinedByJudge]);
    list.moving_clock
        .now
        .set(list.moving_clock.after(1000 + FLOAT_IN_SLIDE_MILLIS));
    list.pass(&queue);
    assert_shows(&list.lines(), "<!> DECLINED <!>");
    let sounds = list.state.take_sounds();
    assert_eq!(
        sounds
            .iter()
            .map(|request| request.sound)
            .collect::<Vec<_>>(),
        [FloatInSound::Thud]
    );
}

fn approved_entry(queue: &QueueFolder) -> approval_queue::queue_folder::WaitingEntry {
    let mut waiting = queue.add(&entry("Bash")).unwrap();
    let approved = Judgment {
        state: JudgeState::ApprovedByJudge(GivenVerdict {
            verdict: Verdict::Safe,
            reason: String::new(),
            summary: String::new(),
        }),
        at: 1_000,
    };
    queue.set_judgment(waiting.id(), &approved).unwrap();
    waiting.keep_judgment();
    waiting
}

#[test]
fn should_show_every_approval_in_a_burst_larger_than_the_stack() {
    let (_runtime, queue) = queue();
    let mut list = ListLoop::new();
    list.pass(&queue);
    let expected: BTreeSet<_> = (0..=MAX_FLOAT_INS)
        .map(|_| approved_entry(&queue).id().to_owned())
        .collect();
    let mut shown = BTreeSet::new();
    for at in (1_000..=12_000).step_by(500) {
        list.moving_clock.now.set(list.moving_clock.after(at));
        list.pass(&queue);
        let events: Vec<_> = list.state.effects().float_ins().shown(at).collect();
        assert!(events.len() <= MAX_FLOAT_INS);
        for item in events {
            if at >= item.shown_at_millis + FLOAT_IN_SLIDE_MILLIS {
                shown.insert(item.entry_id.clone());
            }
        }
    }
    assert_eq!(shown, expected);
}

#[test]
fn should_show_an_approval_once_even_when_the_entry_leaves_between_reads() {
    for seen_live in [true, false] {
        let (runtime, queue) = queue();
        let mut list = ListLoop::new();
        list.pass(&queue);
        let waiting = approved_entry(&queue);
        if seen_live {
            list.moving_clock.now.set(list.moving_clock.after(1_000));
            list.pass(&queue);
        }
        let path = runtime
            .path()
            .join("approval-queue/judgments")
            .join(waiting.id());
        drop(waiting);
        let content = fs::read(&path).unwrap();
        if seen_live {
            fs::write(&path, "unreadable").unwrap();
        }
        for at in [2_000, 3_000] {
            if at == 3_000 {
                fs::write(&path, &content).unwrap();
            }
            list.moving_clock.now.set(list.moving_clock.after(at));
            list.pass(&queue);
        }
        let events: Vec<_> = list
            .state
            .effects()
            .float_ins()
            .shown(3_000)
            .map(|item| (item.event, item.updated_at_millis))
            .collect();
        let expected_time = if seen_live { 1_000 } else { 2_000 };
        assert_eq!(events, [(Badge::ApprovedByJudge, expected_time)]);
        assert_shows(&list.lines(), "APPROVED by the judge");
    }
}

#[test]
fn should_end_the_motion_of_a_float_in_on_the_monotonic_clock_after_the_wall_clock_steps_back() {
    let (_runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let review = JudgeState::InReview {
        judging: false,
        messages: 0,
    };
    queue
        .set_judgment(
            waiting.id(),
            &Judgment {
                state: review,
                at: 0,
            },
        )
        .unwrap();
    let mut list = ListLoop::new();
    list.pass(&queue);
    let verdict = Judgment {
        state: JudgeState::Judged(GivenVerdict {
            verdict: Verdict::Capped,
            reason: String::new(),
            summary: String::new(),
        }),
        at: 0,
    };
    queue.set_judgment(waiting.id(), &verdict).unwrap();
    list.moving_clock.now.set(list.moving_clock.after(1000));
    assert_eq!(list.pass(&queue), ANIMATION_FRAME);
    let wall = list.moving_clock.wall.get();
    list.moving_clock.wall.set(wall - Duration::from_secs(3600));
    let landed = 1000 + FLOAT_IN_SLIDE_MILLIS + FLOAT_IN_LANDING_MILLIS;
    list.moving_clock.now.set(list.moving_clock.after(landed));
    assert_eq!(list.pass(&queue), MOVING_BORDER_FRAME);
}
