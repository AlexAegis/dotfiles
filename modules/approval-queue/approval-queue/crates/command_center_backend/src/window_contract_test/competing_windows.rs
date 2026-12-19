use std::{
    env,
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::Barrier,
    thread,
};

use super::{Answer, CommandCenter, Decision, Outcome, WAIT, decision, entry, queue, result};

fn won(outcome: &Outcome) -> bool {
    match outcome {
        Outcome::Recorded => true,
        Outcome::Refused(_) => false,
        Outcome::Indeterminate => panic!("missing decision result"),
    }
}

fn expected(approved: bool) -> Answer {
    let message = Some("test".to_owned());
    if approved {
        Answer::Allow {
            answers: None,
            message,
        }
    } else {
        Answer::Deny { message }
    }
}

#[test]
fn should_record_one_of_two_simultaneous_window_decisions() {
    let (_runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let center = CommandCenter::new(queue.clone());
    let start = Barrier::new(2);
    let compete = |choice| {
        let window = center.open_window().unwrap();
        let command = decision(&window, choice);
        start.wait();
        won(&result(&window, command))
    };
    let (approved, denied) = thread::scope(|scope| {
        let other = scope.spawn(|| compete(Decision::Decline));
        (compete(Decision::ApproveOnce), other.join().unwrap())
    });
    assert_ne!(approved, denied);
    assert_eq!(
        queue.answer_for(waiting.id()).unwrap(),
        Some(expected(approved))
    );
}

#[test]
fn should_record_one_of_two_window_decisions_across_processes() {
    const CHILD: &str = "TEST_OTHER_WINDOW";
    if env::var_os(CHILD).is_some() {
        let center = CommandCenter::from_environment().unwrap();
        let window = center.open_window().unwrap();
        let command = decision(&window, Decision::Decline);
        println!("ready");
        let mut start = String::new();
        std::io::stdin().read_line(&mut start).unwrap();
        assert_eq!(start, "start\n");
        if won(&result(&window, command)) {
            println!("denied");
        }
        return;
    }
    let (runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let window = CommandCenter::new(queue.clone()).open_window().unwrap();
    let approve = decision(&window, Decision::ApproveOnce);
    let mut child = Command::new(env::current_exe().unwrap())
        .args([
            "should_record_one_of_two_window_decisions_across_processes",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("XDG_RUNTIME_DIR", runtime.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map(Result::unwrap);
    assert!(output.any(|line| line.ends_with("ready")));
    child.stdin.take().unwrap().write_all(b"start\n").unwrap();
    let approved = won(&result(&window, approve));
    let denied = output.any(|line| line.ends_with("denied"));
    assert!(child.wait().unwrap().success());
    assert_ne!(approved, denied);
    assert_eq!(
        queue.answer_for(waiting.id()).unwrap(),
        Some(expected(approved))
    );
    assert!(queue.has_open_list().unwrap());
    window.close(WAIT);
    assert!(!queue.has_open_list().unwrap());
}
