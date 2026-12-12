use std::time::Duration;

use crate::{
    job_page::GitHubPageUrl,
    systemd_units::{FIREWALL_SERVICE_UNIT, SUPERVISOR_SERVICE_UNIT, VM_UNIT_PATTERN},
};

pub const SHOW_LOGS_LABEL: &str = "Show the log";
pub const CHILD_TIMEOUT: Duration = Duration::from_secs(10);
const IMAGE_REFRESH_SERVICE_UNIT: &str = "aegis-runner-image-refresh.service";

/// A program that the tray starts as a user unit of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildCommand {
    ShowLogs,
    OpenPage(GitHubPageUrl),
}

impl ChildCommand {
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::ShowLogs => SHOW_LOGS_LABEL,
            Self::OpenPage(_) => "Open the job page",
        }
    }
}

/// The argument list of a child, without a shell, and its time limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub argv: Vec<String>,
    pub timeout: Duration,
}

#[must_use]
pub fn child_spec(command: &ChildCommand) -> CommandSpec {
    let argv = match command {
        ChildCommand::ShowLogs => vec![
            "systemd-run".to_owned(),
            "--user".to_owned(),
            "--collect".to_owned(),
            "--quiet".to_owned(),
            "--description=Log of the Aegis runner".to_owned(),
            "ghostty".to_owned(),
            "--title=aegis-runner-log".to_owned(),
            "-e".to_owned(),
            "journalctl".to_owned(),
            "--follow".to_owned(),
            "--since=-1h".to_owned(),
            format!("--unit={SUPERVISOR_SERVICE_UNIT}"),
            format!("--unit={VM_UNIT_PATTERN}"),
            format!("--unit={FIREWALL_SERVICE_UNIT}"),
            format!("--unit={IMAGE_REFRESH_SERVICE_UNIT}"),
        ],
        ChildCommand::OpenPage(url) => vec![
            "systemd-run".to_owned(),
            "--user".to_owned(),
            "--property=ExitType=cgroup".to_owned(),
            "--collect".to_owned(),
            "--quiet".to_owned(),
            "xdg-open".to_owned(),
            url.as_str().to_owned(),
        ],
    };
    CommandSpec {
        argv,
        timeout: CHILD_TIMEOUT,
    }
}
