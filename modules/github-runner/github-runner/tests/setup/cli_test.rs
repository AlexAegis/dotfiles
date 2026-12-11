use std::process::{Command, Output};

fn run_setup(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_aegis-runner"))
        .arg("setup")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn should_exit_2_with_the_usage_for_unknown_or_conflicting_flags() {
    let cases: [&[&str]; 4] = [
        &["--bogus"],
        &["--status", "--reconfigure"],
        &["--step"],
        &["--reconfigure", "--non-interactive"],
    ];
    for args in cases {
        let output = run_setup(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("usage: aegis-runner setup"),
            "{args:?}"
        );
    }
}

#[test]
fn should_refuse_every_mode_without_root() {
    if rustix::process::geteuid().is_root() {
        eprintln!("skip: the test runs as root");
        return;
    }
    for args in [&["--status"][..], &[], &["--non-interactive"]] {
        let output = run_setup(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("run as root"),
            "{args:?}"
        );
    }
}
