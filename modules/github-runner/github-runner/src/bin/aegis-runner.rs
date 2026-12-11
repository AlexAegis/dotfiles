use std::{
    collections::BTreeSet,
    env,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, bail};
use github_runner::{
    clock::SystemClock,
    config::{Config, VmSizing},
    github::{
        auth::GitHubAuth,
        rate_limit::RepoRateLimits,
        rest::{DEFAULT_GITHUB_API_BASE, GitHubRestClient},
    },
    host_resources::{SystemHostResources, disk_probe_dir},
    idle::{cgroup_signal::CgroupIdleSignal, window::IdleThresholds},
    reaper::ReaperQueue,
    reconcile::{StaleRunnerScanner, reconcile_host_only},
    runtime_state::{SupervisorLock, Untrusted, read_status, trusted_snapshot},
    slot_files::{FsSlotStorage, SlotPaths},
    supervisor::{Supervisor, SupervisorDeps, SupervisorSettings},
    systemd_units::{SUPERVISOR_SERVICE_UNIT, SystemdUnitControl, UnitActiveState, UnitControl},
};
use signal_hook::{
    consts::signal::{SIGINT, SIGTERM, SIGUSR1},
    flag,
};

struct CliArgs {
    command: String,
    config_path: PathBuf,
    vm_env_path: PathBuf,
    lock_path: PathBuf,
    status_path: PathBuf,
    run_slots_dir: PathBuf,
    var_slots_dir: PathBuf,
    base_image: PathBuf,
    credentials_dir: Option<PathBuf>,
}

impl Default for CliArgs {
    fn default() -> Self {
        let slots = SlotPaths::system_default();
        Self {
            command: String::new(),
            config_path: PathBuf::from("/etc/aegis-runner/config.toml"),
            vm_env_path: PathBuf::from("/etc/aegis-runner/vm.env"),
            lock_path: PathBuf::from("/run/aegis-runner/supervisor.lock"),
            status_path: PathBuf::from("/run/aegis-runner/status.json"),
            run_slots_dir: slots.run_slots_dir,
            var_slots_dir: slots.var_slots_dir,
            base_image: slots.base_image,
            credentials_dir: env::var_os("CREDENTIALS_DIRECTORY").map(PathBuf::from),
        }
    }
}

fn parse_args() -> Result<CliArgs> {
    let mut args = env::args().skip(1);
    let Some(command) = args.next() else {
        bail!("usage: aegis-runner <run|status|reconcile|setup> [options]");
    };
    let mut parsed = CliArgs {
        command,
        ..CliArgs::default()
    };
    while let Some(flag_name) = args.next() {
        match flag_name.as_str() {
            "--config" => parsed.config_path = next_path(&mut args, "--config")?,
            "--vm-env" => parsed.vm_env_path = next_path(&mut args, "--vm-env")?,
            "--lock" => parsed.lock_path = next_path(&mut args, "--lock")?,
            "--status-file" => parsed.status_path = next_path(&mut args, "--status-file")?,
            "--run-slots" => parsed.run_slots_dir = next_path(&mut args, "--run-slots")?,
            "--var-slots" => parsed.var_slots_dir = next_path(&mut args, "--var-slots")?,
            "--base-image" => parsed.base_image = next_path(&mut args, "--base-image")?,
            "--credentials-dir" => {
                parsed.credentials_dir = Some(next_path(&mut args, "--credentials-dir")?);
            }
            other => bail!("unknown flag '{other}'"),
        }
    }
    Ok(parsed)
}

fn next_path(args: &mut impl Iterator<Item = String>, flag_name: &str) -> Result<PathBuf> {
    args.next()
        .map(PathBuf::from)
        .with_context(|| format!("missing value for {flag_name}"))
}

fn run_supervisor(args: &CliArgs) -> Result<()> {
    let sigterm = Arc::new(AtomicBool::new(false));
    let sigusr1 = Arc::new(AtomicBool::new(false));
    flag::register(SIGTERM, Arc::clone(&sigterm))?;
    flag::register(SIGINT, Arc::clone(&sigterm))?;
    flag::register(SIGUSR1, Arc::clone(&sigusr1))?;

    let _lock = SupervisorLock::acquire(&args.lock_path)?;
    let config = Config::from_file(&args.config_path)?;
    let sizing = VmSizing::from_env_file(&args.vm_env_path)?;
    let credentials_dir = args
        .credentials_dir
        .as_deref()
        .context("CREDENTIALS_DIRECTORY is not set and --credentials-dir was not provided")?;
    let auth =
        GitHubAuth::from_credentials_dir(&config.auth, credentials_dir, DEFAULT_GITHUB_API_BASE)?;

    let clock = SystemClock;
    let mut api = GitHubRestClient::new(auth, &clock, DEFAULT_GITHUB_API_BASE);
    let disk_probe = disk_probe_dir(&args.var_slots_dir);
    let resources = SystemHostResources::new(PathBuf::from("/proc/meminfo"), disk_probe);
    let mut units = SystemdUnitControl::connect_system()?;
    let storage = FsSlotStorage::new(SlotPaths {
        run_slots_dir: args.run_slots_dir.clone(),
        var_slots_dir: args.var_slots_dir.clone(),
        base_image: args.base_image.clone(),
    });
    let settings = SupervisorSettings {
        status_path: Some(args.status_path.clone()),
        ..SupervisorSettings::default()
    };
    let idle = CgroupIdleSignal::new(
        Path::new("/sys/fs/cgroup"),
        Path::new("/sys/devices/system/cpu/online"),
        IdleThresholds {
            cpu_percent: config.idle_cpu_percent,
            peak_percent: config.idle_cpu_peak_percent,
            window: Duration::from_secs(config.idle_window_secs),
        },
    )?;

    let mut supervisor = Supervisor::new(
        config,
        sizing,
        settings,
        SupervisorDeps {
            clock: &clock,
            api: &mut api,
            resources: &resources,
            units: &mut units,
            storage: &storage,
            idle: Box::new(idle),
        },
    );
    supervisor.run(&sigterm, &sigusr1)
}

fn run_reconcile(args: &CliArgs) -> Result<()> {
    let abort = Arc::new(AtomicBool::new(false));
    flag::register(SIGTERM, Arc::clone(&abort))?;
    flag::register(SIGINT, Arc::clone(&abort))?;

    let _lock = SupervisorLock::acquire(&args.lock_path)?;
    let storage = FsSlotStorage::new(SlotPaths {
        run_slots_dir: args.run_slots_dir.clone(),
        var_slots_dir: args.var_slots_dir.clone(),
        base_image: args.base_image.clone(),
    });
    let clock = SystemClock;
    let mut units = SystemdUnitControl::connect_system()?;
    reconcile_host_only(&mut units, &storage, &clock, &abort)?;
    if let Some(credentials_dir) = args.credentials_dir.as_deref()
        && args.config_path.is_file()
    {
        let config = Config::from_file(&args.config_path)?;
        let auth = GitHubAuth::from_credentials_dir(
            &config.auth,
            credentials_dir,
            DEFAULT_GITHUB_API_BASE,
        )?;
        let mut api = GitHubRestClient::new(auth, &clock, DEFAULT_GITHUB_API_BASE);
        let mut reaper = ReaperQueue::default();
        let mut rate_limits = RepoRateLimits::default();
        let mut scanner = StaleRunnerScanner::new(
            config.repos.clone(),
            config.hostname_tag.clone(),
            Duration::ZERO,
        );
        let scan_failures = scanner.scan_due(
            &mut api,
            &mut reaper,
            &BTreeSet::new(),
            &mut rate_limits,
            &clock,
            &abort,
        );
        reaper.process_due(&mut api, &mut rate_limits, &clock, &abort);
        if abort.load(Ordering::Acquire) {
            bail!("reconcile aborted by signal");
        }
        if scan_failures > 0 {
            bail!("{scan_failures} repository stale-runner scan(s) failed");
        }
        if !reaper.is_empty() {
            bail!("{} stale runner(s) remain unreaped", reaper.len());
        }
    }
    Ok(())
}

fn run_status(args: &CliArgs) -> Result<ExitCode> {
    let units = SystemdUnitControl::connect_system()?;
    let service = units.unit_status(SUPERVISOR_SERVICE_UNIT)?;
    let unit_running = matches!(
        service.active_state,
        UnitActiveState::Active | UnitActiveState::Activating
    );
    let not_running = || {
        println!("not running (unit state: {:?})", service.active_state);
        Ok(ExitCode::from(3))
    };
    if !unit_running {
        return not_running();
    }
    let file = read_status(&args.status_path)?;
    match trusted_snapshot(&file, service.main_pid) {
        Ok(snap) => {
            println!(
                "running pid={} mode={} slots={} base_image_warning={}",
                snap.pid,
                snap.mode,
                snap.slots.len(),
                snap.base_image_age_warning
            );
            println!(
                "  host state={} busy={} waiting_jobs={} oldest_wait={}",
                snap.idle.host_state,
                snap.idle
                    .host_busy_percent
                    .map_or_else(|| "-".to_owned(), |percent| format!("{percent}%")),
                snap.idle.waiting_jobs,
                snap.idle
                    .oldest_waiting_job_age_secs
                    .map_or_else(|| "-".to_owned(), |secs| format!("{secs}s")),
            );
            for slot in &snap.slots {
                println!(
                    "  slot {}: {} repo={} runner={}",
                    slot.slot,
                    slot.state,
                    slot.repo.as_deref().unwrap_or("-"),
                    slot.runner_name.as_deref().unwrap_or("-")
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(Untrusted::NoMainProcess) => not_running(),
        Err(Untrusted::OtherPid(pid)) => {
            println!(
                "running pid={} (stale status snapshot pid={pid})",
                service.main_pid
            );
            Ok(ExitCode::SUCCESS)
        }
        Err(Untrusted::Corrupt(reason)) => {
            println!(
                "running pid={} (corrupt status snapshot: {reason})",
                service.main_pid
            );
            Ok(ExitCode::SUCCESS)
        }
        Err(Untrusted::Missing) => {
            println!("running pid={} (no status snapshot yet)", service.main_pid);
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn main() -> ExitCode {
    if env::args().nth(1).as_deref() == Some("setup") {
        return github_runner::setup::run_cli(env::args().skip(2));
    }
    let outcome = (|| -> Result<ExitCode> {
        let args = parse_args()?;
        match args.command.as_str() {
            "run" => {
                run_supervisor(&args)?;
                Ok(ExitCode::SUCCESS)
            }
            "reconcile" => {
                run_reconcile(&args)?;
                Ok(ExitCode::SUCCESS)
            }
            "status" => run_status(&args),
            other => bail!("unknown command '{other}', expected run, status, reconcile or setup"),
        }
    })();
    match outcome {
        Ok(code) => code,
        Err(err) => {
            eprintln!("aegis-runner: {err:#}");
            ExitCode::FAILURE
        }
    }
}
