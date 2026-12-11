use std::{sync::atomic::Ordering, time::Duration};

use anyhow::{Result, bail};

use crate::{
    config::Config,
    setup::{
        host::ImageBuild,
        prompt::Console,
        state::ServiceState,
        steps::{Session, SetupHosts, StepOutcome, ask_line, ask_yes_no},
    },
};

pub const SERVICE_READY_TIMEOUT: Duration = Duration::from_secs(15);

pub fn run_image_step(
    hosts: &SetupHosts<'_>,
    console: &mut dyn Console,
    present: bool,
) -> Result<StepOutcome> {
    console.say("Step image: /var/lib/aegis-runner/images/base.qcow2.");
    let force = if present {
        match ask_yes_no(console, "Rebuild base.qcow2 now (~4-5 min)? [y/N]: ", false) {
            Some(true) => true,
            Some(false) => return Ok(StepOutcome::Saved),
            None => return Ok(StepOutcome::Paused),
        }
    } else {
        let prompt = "Build the Ubuntu 26.04 base image now (~4-5 min)? [Y/n/skip]: ";
        if ask_yes_no(console, prompt, true) != Some(true) {
            return Ok(StepOutcome::Paused);
        }
        false
    };
    match hosts.runtime.build_base_image(force, hosts.abort)? {
        ImageBuild::Built => Ok(StepOutcome::Saved),
        ImageBuild::Deferred => {
            console.say("  The build deferred: VM slots are active. Run setup again later.");
            Ok(StepOutcome::Paused)
        }
        ImageBuild::Aborted => Ok(StepOutcome::Paused),
    }
}

pub fn run_service_step(
    hosts: &SetupHosts<'_>,
    console: &mut dyn Console,
    session: &mut Session,
    config: &Config,
    service: ServiceState,
) -> Result<StepOutcome> {
    console.say("Step service: check the repositories, then start aegis-runner.service.");
    let pem = hosts.store.read_credential()?;
    while let Err(err) = hosts
        .discovery
        .verify_repos_and_preflight(config, &pem, hosts.abort)
    {
        console.say(&format!("  {err}"));
        if ask_line(console, "Press Enter to check again, or skip: ").is_none() {
            return Ok(StepOutcome::Paused);
        }
    }
    let restart =
        service == ServiceState::Outdated || (service.is_running() && session.explicit_service);
    if restart {
        if service == ServiceState::Outdated {
            console.say(
                "  config.toml or the private key changed after aegis-runner.service started.",
            );
        }
        let active_vms = hosts.runtime.list_active_vm_units()?;
        if !active_vms.is_empty() {
            console.say(&format!("  Active VM units: {}", active_vms.join(", ")));
        }
        let prompt = "Restart aegis-runner.service now? [y/N]: ";
        if ask_yes_no(console, prompt, false) != Some(true) {
            return Ok(StepOutcome::Paused);
        }
    }
    hosts.runtime.activate_service(restart)?;
    if !hosts
        .runtime
        .poll_service_ready(SERVICE_READY_TIMEOUT, hosts.abort)?
    {
        if hosts.abort.load(Ordering::Acquire) {
            return Ok(StepOutcome::Paused);
        }
        bail!(
            "aegis-runner.service did not report ready within {}s; \
             see journalctl -u aegis-runner.service",
            SERVICE_READY_TIMEOUT.as_secs()
        );
    }
    session.explicit_service = false;
    console.say("  aegis-runner.service is running.");
    Ok(StepOutcome::Saved)
}
