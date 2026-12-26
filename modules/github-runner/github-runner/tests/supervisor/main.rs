#[path = "../common/mock_supervisor.rs"]
mod mock_supervisor;

mod drain_signal;
mod exit_refresh;
mod exit_refresh_errors;
mod first_vm_admission;
mod idle_admission;
mod job_status;
mod lifecycle;
mod long_queue;
mod many_repositories;
mod public_repos;
mod regressions;
mod slow_github;
mod startup_status;
