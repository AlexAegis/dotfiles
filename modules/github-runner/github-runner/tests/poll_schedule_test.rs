use std::time::{Duration, Instant};

use github_runner::{
    config::RepoKey,
    github::{
        poll_schedule::{PollGroup, PollSchedule},
        rate_limit::RepoRateLimits,
    },
};

const HOUR: u64 = 3600;

fn repos() -> [RepoKey; 3] {
    ["a", "b", "c"].map(|name| RepoKey {
        owner: "example-org".to_owned(),
        name: name.to_owned(),
    })
}

struct Scenario {
    start: Instant,
    schedule: PollSchedule,
    limits: RepoRateLimits,
}

impl Scenario {
    /// Every repository was read at the start.
    fn new() -> Self {
        let start = Instant::now();
        let mut schedule = PollSchedule::new(&repos(), 15, 90, start);
        for repo in &repos() {
            schedule.record_poll(repo, start, start);
            schedule.record_fallback(repo, start);
        }
        Self {
            start,
            schedule,
            limits: RepoRateLimits::default(),
        }
    }

    fn at(&self, secs: u64) -> Instant {
        self.start + Duration::from_secs(secs)
    }

    fn due(&self, group: PollGroup, secs: u64) -> Vec<String> {
        let due = self.schedule.due_repos(group, &self.limits, self.at(secs));
        due.into_iter().map(|repo| repo.name).collect()
    }
}

#[test]
fn should_read_the_runs_of_a_repository_in_use_three_times_per_interval() {
    let [in_use, quiet, _] = repos();
    let mut scenario = Scenario::new();
    let last_active_run = scenario.at(2);
    scenario
        .schedule
        .record_active_run(&in_use, last_active_run);
    for (repo, read_after, first_due) in [
        (&in_use, 0, 5),
        (&quiet, 0, 15),
        (&in_use, HOUR - 4, HOUR + 1),
        (&in_use, HOUR + 1, HOUR + 16),
    ] {
        let read = scenario.at(read_after);
        scenario.schedule.record_poll(repo, read, read);
        let is_due = |secs| scenario.schedule.poll_is_due(repo, scenario.at(secs));
        assert!(!is_due(first_due - 1), "{repo} read at {read_after}");
        assert!(is_due(first_due), "{repo} read at {read_after}");
    }
}

#[test]
fn should_read_the_fallback_lists_of_a_quiet_repository_every_fourth_time() {
    let [in_use, quiet, _] = repos();
    let mut scenario = Scenario::new();
    scenario.schedule.record_active_run(&in_use, scenario.start);
    for (repo, first_due) in [(&in_use, 90), (&quiet, 360)] {
        let is_due = |secs| scenario.schedule.fallback_is_due(repo, scenario.at(secs));
        assert!(!is_due(first_due - 1), "{repo}");
        assert!(is_due(first_due), "{repo}");
    }
}

#[test]
fn should_give_each_repository_its_group_and_the_longest_due_the_first_place() {
    let [a, b, _] = repos();
    let mut scenario = Scenario::new();
    let (earlier, later) = (scenario.at(1), scenario.at(3));
    scenario.schedule.record_poll(&a, later, later);
    scenario.schedule.record_poll(&b, earlier, earlier);
    assert_eq!(scenario.due(PollGroup::First, 20), [""; 0]);
    assert_eq!(scenario.due(PollGroup::Others, 20), ["c", "b", "a"]);
    assert_eq!(scenario.due(PollGroup::Others, 15), ["c"]);

    scenario.schedule.record_active_run(&a, later);
    scenario.schedule.record_active_run(&b, later);
    assert_eq!(scenario.due(PollGroup::First, 20), ["b", "a"]);
    assert_eq!(scenario.due(PollGroup::Others, 20), ["c"]);
}

#[test]
fn should_put_a_due_refresh_first_and_keep_it_until_a_read_at_its_time() {
    let [a, b, _] = repos();
    let mut scenario = Scenario::new();
    let (read_before, refresh_at) = (scenario.at(9), scenario.at(10));
    scenario.schedule.record_active_run(&a, scenario.start);
    scenario.schedule.request_refresh(&b, refresh_at);
    scenario
        .schedule
        .record_poll(&b, read_before, scenario.at(11));
    assert!(!scenario.schedule.refresh_is_due(&b, scenario.at(9)));
    assert!(scenario.schedule.refresh_is_due(&b, scenario.at(10)));
    assert_eq!(scenario.due(PollGroup::First, 9), ["a"]);
    assert_eq!(scenario.due(PollGroup::First, 10), ["b", "a"]);

    scenario.schedule.record_poll(&b, refresh_at, refresh_at);
    assert!(!scenario.schedule.refresh_is_due(&b, scenario.at(10)));
    assert_eq!(scenario.due(PollGroup::First, 10), ["a"]);
    assert!(!scenario.schedule.poll_is_due(&b, scenario.at(24)));
}

#[test]
fn should_leave_out_rate_limited_and_removed_repositories() {
    let [a, b, _] = repos();
    let mut scenario = Scenario::new();
    let minute = Duration::from_mins(1);
    scenario.limits.record(&a, scenario.start, minute);
    scenario.schedule.remove(&b);
    assert_eq!(scenario.due(PollGroup::Others, 59), ["c"]);
    assert_eq!(scenario.due(PollGroup::Others, 60), ["a", "c"]);
}

#[test]
fn should_defer_due_fallback_on_poll_error_and_keep_jobs_poll_at_full_interval() {
    let [a, _, _] = repos();
    let mut scenario = Scenario::new();
    scenario.schedule.record_active_run(&a, scenario.start);
    scenario.schedule.record_jobs_poll(&a, scenario.start);
    assert!(scenario.schedule.poll_is_due(&a, scenario.at(5)));
    assert!(!scenario.schedule.jobs_poll_is_due(&a, scenario.at(14)));
    assert!(scenario.schedule.jobs_poll_is_due(&a, scenario.at(15)));

    let limits = RepoRateLimits::default();
    let mut fresh = PollSchedule::new(std::slice::from_ref(&a), 15, 90, scenario.start);
    assert!(fresh.has_due_repo(&limits, scenario.start));
    fresh.record_poll_error(&a, scenario.start);
    assert!(!fresh.has_due_repo(&limits, scenario.start));
    assert!(!fresh.fallback_is_due(&a, scenario.at(14)));
    assert!(fresh.has_due_repo(&limits, scenario.at(15)));
    assert!(fresh.fallback_is_due(&a, scenario.at(15)));
}

#[test]
fn should_stagger_many_repositories_within_one_poll_interval_at_startup() {
    let start = Instant::now();
    let many: Vec<RepoKey> = (0..50)
        .map(|idx| RepoKey {
            owner: "example-org".to_owned(),
            name: format!("repo-{idx}"),
        })
        .collect();
    let schedule = PollSchedule::new(&many, 15, 90, start);
    let limits = RepoRateLimits::default();
    assert!(!schedule.poll_is_due(&many[49], start));
    assert!(schedule.poll_is_due(&many[49], start + Duration::from_secs(15)));
    assert!(schedule.has_due_repo(&limits, start));
    assert_eq!(
        schedule
            .due_repos(PollGroup::Others, &limits, start + Duration::from_secs(15))
            .len(),
        50
    );
}
