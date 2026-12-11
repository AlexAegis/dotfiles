use std::collections::BTreeMap;

use github_runner::{
    config::RepoKey,
    github::{
        model::{WorkflowJob, aggregate_jobs},
        queued_demand::{QueuedDemand, parse_created_at},
    },
    idle::gate::{IdleGate, QueueWait},
};

const NOW: u64 = 1_765_500_000;
const HOUR: u64 = 3600;
const DEADLINE: u64 = 20 * HOUR;

fn repo(name: &str) -> RepoKey {
    RepoKey {
        owner: "example-org".to_owned(),
        name: name.to_owned(),
    }
}

fn demand(ages_hours: &[Option<u64>]) -> QueuedDemand {
    QueuedDemand::new(
        ages_hours
            .iter()
            .map(|age| age.map(|hours| NOW - hours * HOUR))
            .collect(),
    )
}

fn gate_with_slots(
    host_idle: bool,
    jobs: &[(&str, QueuedDemand)],
    in_flight: &[(&str, usize)],
) -> (BTreeMap<RepoKey, usize>, Option<QueueWait>) {
    let demand: BTreeMap<RepoKey, QueuedDemand> = jobs
        .iter()
        .map(|(name, jobs)| (repo(name), jobs.clone()))
        .collect();
    let mut counts = demand
        .iter()
        .map(|(repo, jobs)| (repo.clone(), jobs.len()))
        .collect();
    let in_flight = in_flight
        .iter()
        .map(|(name, slots)| (repo(name), *slots))
        .collect();
    let gate = IdleGate::new(DEADLINE);
    gate.filter_queued(&mut counts, &demand, host_idle, NOW);
    let wait = gate.queue_wait(&demand, &in_flight, host_idle, NOW);
    (counts, wait)
}

fn gate(
    host_idle: bool,
    jobs: &[(&str, QueuedDemand)],
) -> (BTreeMap<RepoKey, usize>, Option<QueueWait>) {
    gate_with_slots(host_idle, jobs, &[])
}

#[test]
fn should_parse_the_created_at_of_github() {
    assert_eq!(
        parse_created_at("2025-12-12T00:40:00Z"),
        Some(1_765_500_000)
    );
    assert_eq!(
        parse_created_at("2025-12-12T01:40:00+01:00"),
        Some(1_765_500_000)
    );
    assert_eq!(parse_created_at("yesterday"), None);
    assert_eq!(parse_created_at("1969-12-31T23:59:59Z"), None);
}

#[test]
fn should_pass_all_demand_while_the_host_is_idle() {
    let (counts, wait) = gate(true, &[("a", demand(&[Some(1), Some(2)]))]);
    assert_eq!(counts[&repo("a")], 2);
    assert_eq!(wait, None);
}

#[test]
fn should_hold_new_jobs_while_the_host_is_busy() {
    let (counts, wait) = gate(
        false,
        &[
            ("a", demand(&[Some(1), Some(3)])),
            ("b", demand(&[Some(5)])),
        ],
    );
    assert_eq!(counts[&repo("a")], 0);
    assert_eq!(counts[&repo("b")], 0);
    assert_eq!(
        wait,
        Some(QueueWait {
            waiting_jobs: 3,
            oldest_age_secs: Some(5 * HOUR),
        })
    );
}

#[test]
fn should_pass_only_the_overdue_job_of_a_repository_while_busy() {
    let (counts, wait) = gate(false, &[("a", demand(&[Some(21), Some(0)]))]);
    assert_eq!(counts[&repo("a")], 1);
    assert_eq!(
        wait,
        Some(QueueWait {
            waiting_jobs: 1,
            oldest_age_secs: Some(0),
        })
    );
}

#[test]
fn should_report_the_age_of_a_held_job_and_not_of_an_overdue_job_of_another_repository() {
    let (counts, wait) = gate(
        false,
        &[("a", demand(&[Some(21)])), ("b", demand(&[Some(1)]))],
    );
    assert_eq!(counts[&repo("a")], 1);
    assert_eq!(counts[&repo("b")], 0);
    assert_eq!(
        wait,
        Some(QueueWait {
            waiting_jobs: 1,
            oldest_age_secs: Some(HOUR),
        })
    );
}

#[test]
fn should_not_count_a_job_that_a_slot_in_flight_covers_as_waiting() {
    let (counts, wait) = gate_with_slots(false, &[("a", demand(&[Some(1)]))], &[("a", 1)]);
    assert_eq!(counts[&repo("a")], 0);
    assert_eq!(wait, None);
}

#[test]
fn should_count_the_jobs_past_the_slots_in_flight_as_waiting() {
    let (counts, wait) = gate_with_slots(
        false,
        &[("a", demand(&[Some(21), Some(3), Some(1)]))],
        &[("a", 2)],
    );
    assert_eq!(counts[&repo("a")], 1);
    assert_eq!(
        wait,
        Some(QueueWait {
            waiting_jobs: 1,
            oldest_age_secs: Some(HOUR),
        })
    );
}

#[test]
fn should_pass_a_job_exactly_at_the_deadline() {
    let (counts, wait) = gate(false, &[("a", demand(&[Some(20)]))]);
    assert_eq!(counts[&repo("a")], 1);
    assert_eq!(wait, None);
}

#[test]
fn should_never_raise_a_count_that_an_earlier_filter_lowered() {
    let demand_map = BTreeMap::from([(repo("a"), demand(&[Some(21), Some(22)]))]);
    let mut counts = BTreeMap::from([(repo("a"), 0)]);
    IdleGate::new(DEADLINE).filter_queued(&mut counts, &demand_map, false, NOW);
    assert_eq!(counts[&repo("a")], 0);
}

#[test]
fn should_hold_a_job_without_created_at_until_the_host_is_idle() {
    let (counts, wait) = gate(false, &[("a", demand(&[None]))]);
    assert_eq!(counts[&repo("a")], 0);
    assert_eq!(
        wait,
        Some(QueueWait {
            waiting_jobs: 1,
            oldest_age_secs: None,
        })
    );
}

#[test]
fn should_remove_the_oldest_job_first() {
    let mut jobs = demand(&[Some(1), None, Some(21)]);
    assert_eq!(jobs.age_secs(0, NOW), Some(21 * HOUR));
    jobs.remove_oldest();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs.age_secs(0, NOW), Some(HOUR));
    assert_eq!(jobs.age_secs(1, NOW), None);
    assert_eq!(jobs.overdue_count(NOW, DEADLINE), 0);
}

fn job(id: u64, status: &str, created_at: Option<&str>) -> WorkflowJob {
    WorkflowJob {
        id,
        status: status.to_owned(),
        labels: vec!["self-hosted".to_owned(), "aegis-vm".to_owned()],
        runner_name: None,
        created_at: created_at.map(str::to_owned),
        ..Default::default()
    }
}

#[test]
fn should_collect_the_created_at_of_each_queued_matching_job() {
    let labels = ["self-hosted".to_owned(), "aegis-vm".to_owned()];
    let jobs = [
        job(1, "queued", Some("2025-12-11T03:40:00Z")),
        job(2, "queued", Some("not a time")),
        job(3, "queued", None),
        job(4, "in_progress", Some("2025-12-11T00:00:00Z")),
        job(1, "queued", Some("2025-12-11T03:40:00Z")),
    ];
    let snapshot = aggregate_jobs(&jobs, &labels);
    assert_eq!(snapshot.queued.len(), 3);
    assert_eq!(snapshot.queued.age_secs(0, NOW), Some(21 * HOUR));
    assert_eq!(
        snapshot
            .jobs_without_created_at
            .into_iter()
            .collect::<Vec<_>>(),
        vec![2, 3]
    );
}
