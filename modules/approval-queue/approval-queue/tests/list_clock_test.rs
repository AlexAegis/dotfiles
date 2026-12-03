use std::time::{Duration, Instant};

use approval_queue::list_clock::{
    ANIMATION_FRAME, FOLDER_READ_INTERVAL, ListClock, MOVING_BORDER_FRAME,
};

fn milliseconds(count: u64) -> Duration {
    Duration::from_millis(count)
}

#[test]
fn should_read_the_folder_at_the_first_pass_and_then_every_250_ms() {
    let start = Instant::now();
    let mut clock = ListClock::default();
    assert!(clock.is_read_due(start));
    clock.note_read(start);
    for (after, is_due) in [
        (0, false),
        (30, false),
        (249, false),
        (250, true),
        (400, true),
    ] {
        assert_eq!(
            clock.is_read_due(start + milliseconds(after)),
            is_due,
            "{after}"
        );
    }
    clock.note_read(start + milliseconds(260));
    assert!(!clock.is_read_due(start + milliseconds(509)));
    assert!(clock.is_read_due(start + milliseconds(510)));
}

#[test]
fn should_wait_a_whole_interval_after_a_read_noted_at_its_end() {
    let start = Instant::now();
    let mut clock = ListClock::default();
    assert!(clock.is_read_due(start));
    let end_of_the_read = start + milliseconds(300);
    clock.note_read(end_of_the_read);
    assert_eq!(clock.wait(end_of_the_read, None), milliseconds(250));
    assert!(!clock.is_read_due(start + milliseconds(549)));
    assert!(clock.is_read_due(start + milliseconds(550)));
}

#[test]
fn should_wait_until_the_next_read_while_nothing_moves() {
    let start = Instant::now();
    let mut clock = ListClock::default();
    assert_eq!(clock.wait(start, None), Duration::ZERO);
    clock.note_read(start);
    assert_eq!(clock.wait(start, None), FOLDER_READ_INTERVAL);
    assert_eq!(
        clock.wait(start + milliseconds(100), None),
        milliseconds(150)
    );
    assert_eq!(clock.wait(start + milliseconds(300), None), Duration::ZERO);
}

#[test]
fn should_wait_one_frame_of_30_ms_while_the_pressed_look_runs() {
    let start = Instant::now();
    let mut clock = ListClock::default();
    clock.note_read(start);
    assert_eq!(ANIMATION_FRAME, milliseconds(30));
    assert_eq!(clock.wait(start, Some(ANIMATION_FRAME)), ANIMATION_FRAME);
    assert_eq!(
        clock.wait(start + milliseconds(230), Some(ANIMATION_FRAME)),
        milliseconds(20)
    );
    assert_eq!(
        clock.wait(start + milliseconds(250), Some(ANIMATION_FRAME)),
        Duration::ZERO
    );
}

#[test]
fn should_wait_one_step_of_80_ms_while_only_the_border_of_a_focused_button_moves() {
    let start = Instant::now();
    let mut clock = ListClock::default();
    clock.note_read(start);
    assert_eq!(MOVING_BORDER_FRAME, milliseconds(80));
    assert_eq!(
        clock.wait(start, Some(MOVING_BORDER_FRAME)),
        MOVING_BORDER_FRAME
    );
    assert_eq!(
        clock.wait(start + milliseconds(200), Some(MOVING_BORDER_FRAME)),
        milliseconds(50)
    );
}

#[test]
fn should_read_the_folder_every_250_ms_at_frames_of_30_ms() {
    let start = Instant::now();
    let mut clock = ListClock::default();
    let mut now = start;
    let mut reads = Vec::new();
    while now < start + milliseconds(1000) {
        if clock.is_read_due(now) {
            clock.note_read(now);
            reads.push(now.duration_since(start).as_millis());
        }
        now += clock.wait(now, Some(ANIMATION_FRAME));
    }
    assert_eq!(reads, [0, 250, 500, 750]);
}
