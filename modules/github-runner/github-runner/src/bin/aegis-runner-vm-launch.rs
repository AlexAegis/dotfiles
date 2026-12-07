use std::{
    env,
    process::ExitCode,
    sync::{Arc, atomic::AtomicBool},
};

use anyhow::{Result, bail};
use github_runner::vm_launch::{LaunchConfig, run_vm_launch};
use signal_hook::{
    consts::signal::{SIGINT, SIGTERM},
    flag,
};

fn main() -> ExitCode {
    let outcome = (|| -> Result<i32> {
        let terminate = Arc::new(AtomicBool::new(false));
        flag::register(SIGTERM, Arc::clone(&terminate))?;
        flag::register(SIGINT, Arc::clone(&terminate))?;

        let mut args = env::args().skip(1);
        let Some(slot) = args.next() else {
            bail!("usage: aegis-runner-vm-launch <slot>");
        };
        if args.next().is_some() {
            bail!("usage: aegis-runner-vm-launch <slot>");
        }
        let cfg = LaunchConfig::from_system_env(&slot)?;
        run_vm_launch(&cfg, &terminate)
    })();

    match outcome {
        Ok(0) => ExitCode::SUCCESS,
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(err) => {
            eprintln!("aegis-runner-vm-launch: {err:#}");
            ExitCode::FAILURE
        }
    }
}
