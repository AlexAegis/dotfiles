use std::{collections::BTreeSet, ops::RangeInclusive};

use github_runner::github::{known_jobs::KnownJobs, model::WorkflowJob};
use jiff::Timestamp;

fn labels(custom_label: &str) -> Vec<String> {
    vec!["self-hosted".to_owned(), custom_label.to_owned()]
}

fn completed_job(run_id: u64) -> WorkflowJob {
    WorkflowJob {
        id: run_id,
        status: "completed".to_owned(),
        labels: labels("aegis-vm"),
        ..Default::default()
    }
}

fn queued_job(run_id: u64) -> WorkflowJob {
    WorkflowJob {
        status: "queued".to_owned(),
        ..completed_job(run_id)
    }
}

fn read_runs(
    known: &mut KnownJobs,
    active: RangeInclusive<u64>,
    job_of_run: impl Fn(u64) -> WorkflowJob,
) -> BTreeSet<u64> {
    let read = known.start_poll(&active.collect());
    for &run_id in &read {
        known.record(run_id, vec![job_of_run(run_id)], &labels("aegis-vm"));
    }
    read.into_iter().collect()
}

fn job_ids<'a>(jobs: impl Iterator<Item = &'a WorkflowJob>) -> Vec<u64> {
    jobs.map(|job| job.id).collect()
}

#[test]
fn should_read_30_active_runs_in_each_poll() {
    let mut known = KnownJobs::default();
    for _ in 0..3 {
        let read = read_runs(&mut known, 1..=30, queued_job);
        assert_eq!(read, (1..=30).collect());
    }
}

#[test]
fn should_read_more_than_30_runs_in_turns() {
    let mut known = KnownJobs::default();
    for turn in [61..=90, 31..=60, 1..=30, 61..=90] {
        let read = read_runs(&mut known, 1..=90, completed_job);
        assert_eq!(read, turn.collect());
    }
}

#[test]
fn should_read_new_runs_before_the_known_ones() {
    let mut known = KnownJobs::default();
    for _ in 0..2 {
        read_runs(&mut known, 1..=60, completed_job);
    }
    let read = read_runs(&mut known, 1..=65, completed_job);
    assert_eq!(read, (36..=65).collect());
}

#[test]
fn should_read_the_runs_of_the_10_oldest_jobs_of_this_runner_in_each_poll() {
    let age_rank = |run_id: u64| run_id * 7 % 61;
    let job_of_run = |run_id: u64| {
        let rank = age_rank(run_id);
        let created = Timestamp::from_second(1_765_500_000 + i64::try_from(rank).unwrap()).unwrap();
        WorkflowJob {
            labels: labels(if rank <= 12 { "other" } else { "aegis-vm" }),
            created_at: (rank <= 30).then(|| created.to_string()),
            ..queued_job(run_id)
        }
    };
    let mut known = KnownJobs::default();
    for _ in 0..3 {
        read_runs(&mut known, 1..=60, job_of_run);
    }
    assert_eq!(known.jobs().count(), 60);
    let read_in_each_poll = (0..3)
        .map(|_| read_runs(&mut known, 1..=60, job_of_run))
        .reduce(|all, read| &all & &read)
        .unwrap();
    let mut ranks: Vec<u64> = read_in_each_poll.into_iter().map(age_rank).collect();
    ranks.sort_unstable();
    assert_eq!(ranks, (13..=22).collect::<Vec<u64>>());
}

#[test]
fn should_alternate_the_runs_of_the_oldest_jobs_with_the_others() {
    let mut known = KnownJobs::default();
    let job_of_run = |run_id| match run_id {
        2 | 5 => queued_job(run_id),
        _ => completed_job(run_id),
    };
    read_runs(&mut known, 1..=8, job_of_run);
    let read = known.start_poll(&(1..=8).collect());
    assert_eq!(read, [2, 8, 5, 7, 6, 4, 3, 1]);
}

#[test]
fn should_read_every_run_of_a_long_queue_when_each_poll_ends_after_2_runs() {
    let mut known = KnownJobs::default();
    for _ in 0..40 {
        for run_id in known.start_poll(&(1..=40).collect()).into_iter().take(2) {
            known.record(run_id, vec![queued_job(run_id)], &labels("aegis-vm"));
        }
    }
    assert_eq!(known.jobs().count(), 40);

    let mut refreshed = BTreeSet::new();
    for _ in 0..100 {
        for run_id in known.start_poll(&(1..=40).collect()).into_iter().take(2) {
            known.record(run_id, vec![queued_job(run_id)], &labels("aegis-vm"));
            refreshed.insert(run_id);
        }
    }
    assert_eq!(refreshed, (1..=40).collect());
}

#[test]
fn should_refresh_every_run_when_active_queued_runs_exceed_truncation_limit() {
    let mut known = KnownJobs::default();
    read_runs(&mut known, 1..=5, queued_job);
    let mut refreshed = BTreeSet::new();
    for _ in 0..5 {
        for run_id in known.start_poll(&(1..=5).collect()).into_iter().take(4) {
            known.record(run_id, vec![queued_job(run_id)], &labels("aegis-vm"));
            refreshed.insert(run_id);
        }
    }
    assert_eq!(refreshed, (1..=5).collect());
}

#[test]
fn should_read_a_run_that_failed_twice_in_a_row_in_turns_again() {
    let mut known = KnownJobs::default();
    let mut polls_with_the_run = Vec::new();
    for poll in 1..=5 {
        let read = known.start_poll(&(1..=60).collect());
        for &run_id in &read {
            if run_id != 1 {
                known.record(run_id, vec![completed_job(run_id)], &labels("aegis-vm"));
            } else if poll == 2 {
                known.record(run_id, vec![queued_job(run_id)], &labels("aegis-vm"));
            } else {
                known.record_failure(run_id);
            }
        }
        if read.contains(&1) {
            polls_with_the_run.push(poll);
        }
    }
    assert_eq!(polls_with_the_run, [2, 3, 4]);
}

#[test]
fn should_tell_the_jobs_of_this_poll_from_all_known_ones() {
    let mut known = KnownJobs::default();
    for _ in 0..2 {
        read_runs(&mut known, 1..=40, completed_job);
    }
    let of_this_poll: Vec<u64> = (1..=10).chain(21..=40).collect();
    assert_eq!(job_ids(known.jobs_read_in_this_poll()), of_this_poll);
    assert_eq!(known.jobs().count(), 40);
}

#[test]
fn should_forget_the_jobs_of_a_run_that_is_no_longer_active() {
    let mut known = KnownJobs::default();
    read_runs(&mut known, 1..=2, queued_job);
    known.start_poll(&BTreeSet::from([2]));
    assert_eq!(job_ids(known.jobs()), [2]);
}

#[test]
fn should_read_runs_without_jobs_and_failing_runs_in_turns() {
    let outcomes: [fn(&mut KnownJobs, u64); 2] = [
        |known, run_id| known.record(run_id, Vec::new(), &labels("aegis-vm")),
        |known, run_id| known.record_failure(run_id),
    ];
    for record_outcome in outcomes {
        let mut known = KnownJobs::default();
        for turn in [31..=60, 1..=30, 31..=60] {
            let read = known.start_poll(&(1..=60).collect());
            assert_eq!(read, turn.rev().collect::<Vec<u64>>());
            for run_id in read {
                record_outcome(&mut known, run_id);
            }
        }
    }
}

#[test]
fn should_keep_the_jobs_of_a_run_whose_next_read_fails() {
    let mut known = KnownJobs::default();
    read_runs(&mut known, 1..=1, queued_job);
    known.start_poll(&BTreeSet::from([1]));
    known.record_failure(1);
    assert_eq!(job_ids(known.jobs()), [1]);
    assert_eq!(known.jobs_read_in_this_poll().count(), 0);
}

#[test]
fn should_report_a_failure_as_new_until_the_next_read_of_the_run() {
    let mut known = KnownJobs::default();
    let mut new_failures = Vec::new();
    for read_works in [false, false, true, false] {
        known.start_poll(&BTreeSet::from([1]));
        if read_works {
            known.record(1, Vec::new(), &labels("aegis-vm"));
        } else {
            known.record_failure(1);
        }
        new_failures.push(known.has_new_failure());
    }
    assert_eq!(new_failures, [true, false, false, true]);
}
