use std::{env, fs, process::Command};

use super::{ListLoop, assert_shows, entry, queue};

#[test]
fn should_take_the_first_snapshot_as_baseline_after_an_empty_poll() {
    use super::{CommandCenterPage, GivenVerdict, JudgeState, Judgment, Verdict, list_pass};
    use std::time::SystemTime;
    let (_runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    queue
        .set_judgment(
            waiting.id(),
            &Judgment {
                state: JudgeState::Judged(GivenVerdict {
                    verdict: Verdict::Dangerous,
                    reason: String::new(),
                    summary: String::new(),
                }),
                at: 1,
            },
        )
        .unwrap();
    let mut list = ListLoop::new();
    list_pass(
        &mut list.terminal,
        CommandCenterPage::Queue,
        None,
        &mut list.state,
        &mut list.list_clock,
        || list.moving_clock.tick(),
        SystemTime::now,
    )
    .unwrap();
    for millis in [500, 1000, 1500] {
        list.moving_clock.now.set(list.moving_clock.after(millis));
        list.pass(&queue);
        assert_eq!(list.state.effects().float_ins().shown(millis).count(), 0);
        assert_eq!(list.state.take_sounds(), []);
    }
}

#[test]
fn should_show_refresh_errors_only_in_the_footer_until_recovery() {
    const CHILD: &str = "TEST_QUEUE_REFRESH_ERRORS";
    if env::var_os(CHILD).is_none() {
        let output = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "refresh_errors::should_show_refresh_errors_only_in_the_footer_until_recovery",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("refresh recovered"));
        assert!(stderr.is_empty(), "{stderr}");
        return;
    }

    for (name, message) in [
        ("judgments", "Cannot read judge approvals"),
        ("titles", "Queue cleanup failed"),
    ] {
        let (runtime, queue) = queue();
        let _waiting = queue.add(&entry("Bash")).unwrap();
        let folder = runtime.path().join("approval-queue").join(name);
        let mut list = ListLoop::new();
        fs::remove_dir(&folder).unwrap();
        for at in [0, 500] {
            list.moving_clock.now.set(list.moving_clock.after(at));
            list.pass(&queue);
            let lines = list.lines();
            assert_shows(&lines, "1 waiting");
            let (body, footer) = lines.split_at(lines.len() - 2);
            assert_shows(footer, message);
            assert!(!body.iter().any(|line| line.contains(message)));
        }
        fs::create_dir(&folder).unwrap();
        list.moving_clock.now.set(list.moving_clock.after(1_000));
        list.pass(&queue);
        assert_eq!(list.state.notice(), None);
        assert!(!list.lines().iter().any(|line| line.contains(message)));
    }
    println!("refresh recovered");
}
