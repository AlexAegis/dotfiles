use std::time::Duration;

use github_runner::{
    config::RepoKey,
    job_page::actions_url,
    tray::launch::{ChildCommand, child_spec},
};

#[test]
fn should_start_the_log_terminal_as_a_user_unit() {
    let spec = child_spec(&ChildCommand::ShowLogs);
    assert_eq!(
        spec.argv,
        [
            "systemd-run",
            "--user",
            "--collect",
            "--quiet",
            "--description=Log of the Aegis runner",
            "ghostty",
            "--title=aegis-runner-log",
            "-e",
            "journalctl",
            "--follow",
            "--since=-1h",
            "--unit=aegis-runner.service",
            "--unit=aegis-runner-vm@*.service",
            "--unit=aegis-runner-firewall.service",
            "--unit=aegis-runner-image-refresh.service",
        ]
    );
    assert_eq!(spec.timeout, Duration::from_secs(10));
}

#[test]
fn should_open_the_page_in_a_unit_that_outlives_xdg_open() {
    let url = actions_url(&RepoKey::parse("example-owner/example-repo").unwrap());
    let spec = child_spec(&ChildCommand::OpenPage(url));
    assert_eq!(
        spec.argv,
        [
            "systemd-run",
            "--user",
            "--property=ExitType=cgroup",
            "--collect",
            "--quiet",
            "xdg-open",
            "https://github.com/example-owner/example-repo/actions",
        ]
    );
    assert_eq!(spec.timeout, Duration::from_secs(10));
}
