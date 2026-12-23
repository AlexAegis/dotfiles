#[path = "../common/mock_supervisor.rs"]
mod mock_supervisor;

mod drain_signal;
mod exit_refresh;
mod first_vm_admission;
mod idle_admission;
mod job_status;
mod lifecycle;
mod long_queue;
mod public_repos;
mod regressions;
mod startup_status;
