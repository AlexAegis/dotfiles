use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicBool, Ordering},
};

use crate::{
    clock::Clock,
    config::RepoKey,
    github::{http::RateLimitedError, rate_limit::RepoRateLimits, rest::GitHubApi},
    slot::state::{RunnerRef, SlotState},
};

pub fn find_busy_slot_indices(
    slots: &[SlotState],
    api: &mut dyn GitHubApi,
    rate_limits: &mut RepoRateLimits,
    clock: &dyn Clock,
    abort: &AtomicBool,
) -> Option<Vec<usize>> {
    let repos: BTreeSet<RepoKey> = slots
        .iter()
        .filter_map(pickup_runner)
        .map(|runner| runner.repo.clone())
        .collect();
    if repos.is_empty() {
        return None;
    }
    let mut polled_any = false;
    let mut busy_slots = Vec::new();
    for repo in repos {
        if abort.load(Ordering::Acquire) {
            break;
        }
        if rate_limits.is_limited(&repo, clock.now()) {
            continue;
        }
        polled_any = true;
        match api.list_runners(&repo, abort) {
            Ok(runners) => {
                for (idx, state) in slots.iter().enumerate() {
                    let is_busy = pickup_runner(state)
                        .filter(|runner| runner.repo == repo)
                        .is_some_and(|runner| {
                            runners
                                .iter()
                                .any(|entry| entry.id == runner.runner_id && entry.busy)
                        });
                    if is_busy {
                        busy_slots.push(idx);
                    }
                }
            }
            Err(err) => {
                if let Some(rl) = err.downcast_ref::<RateLimitedError>() {
                    let done = clock.now();
                    rate_limits.record(&repo, done, rl.retry_after);
                }
                if !abort.load(Ordering::Acquire) {
                    eprintln!("aegis-runner: list_runners failed for {repo}: {err}");
                }
            }
        }
    }
    polled_any.then_some(busy_slots)
}

fn pickup_runner(state: &SlotState) -> Option<&RunnerRef> {
    match state {
        SlotState::Starting {
            runner: Some(runner),
            ..
        }
        | SlotState::WaitingForPickup { runner, .. } => Some(runner),
        _ => None,
    }
}
