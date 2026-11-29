mod list_screen;
mod queue_folder_setup;

use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use approval_queue::{
    buttons::AnswerButton,
    judge_lines::{GivenVerdict, Verdict},
    judge_state::{JudgeState, Judgment},
    key::Key,
    list_clock::{ANIMATION_FRAME, ListClock},
    list_pass::list_pass,
    list_state::ListState,
    queue_folder::QueueFolder,
};
use list_screen::{assert_shows, lines_of};
use queue_folder_setup::{entry, queue};
use ratatui::{Terminal, backend::TestBackend};

const CLOCK_STEP: Duration = Duration::from_millis(100);

struct MovingClock {
    start: Instant,
    now: Cell<Instant>,
}

impl MovingClock {
    fn new() -> Self {
        let start = Instant::now();
        Self {
            start,
            now: Cell::new(start),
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
    moving_clock: MovingClock,
}

impl ListLoop {
    fn new() -> Self {
        Self {
            terminal: Terminal::new(TestBackend::new(80, 24)).unwrap(),
            state: ListState::default(),
            list_clock: ListClock::default(),
            moving_clock: MovingClock::new(),
        }
    }

    fn pass(&mut self, queue: &QueueFolder) -> Duration {
        let moving_clock = &self.moving_clock;
        list_pass(
            &mut self.terminal,
            queue,
            &mut self.state,
            &mut self.list_clock,
            || moving_clock.tick(),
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
    assert_shows(&list.lines(), "│ Approve │ │ Decline │");
    let now = list.moving_clock.now.get();
    list.state.press(Key::Tab, now);
    assert_eq!(list.state.focused_button(), Some(AnswerButton::Approve));
    list.terminal.backend_mut().resize(80, 16);
    list.pass(&queue);
    assert!(!list.lines().iter().any(|line| line.contains("│ Approve │")));
    assert_eq!(list.state.focused_button(), None);
    list.state.press(Key::Tab, now);
    assert_eq!(list.state.notice(), Some("Key Tab has no function"));
}

#[test]
fn should_draw_the_pressed_look_and_wait_one_frame_while_it_runs() {
    let (_runtime_folder, queue) = queue();
    let _waiting = queue.add(&entry("Bash")).unwrap();
    let mut list = ListLoop::new();
    list.pass(&queue);
    let after_quiet_time = list.moving_clock.after(1000);
    list.moving_clock.now.set(after_quiet_time);
    assert!(
        list.state
            .press(Key::Character('a'), after_quiet_time)
            .is_some()
    );
    assert_eq!(list.pass(&queue), ANIMATION_FRAME);
    assert_shows(&list.lines(), "│  Approve│");
    list.moving_clock.now.set(list.moving_clock.after(1400));
    assert_eq!(list.pass(&queue), Duration::from_millis(150));
    assert_shows(&list.lines(), "│ Approve │");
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
