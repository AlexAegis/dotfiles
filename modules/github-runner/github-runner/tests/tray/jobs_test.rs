use github_runner::{
    runtime_state::StatusMode,
    slot::state::SlotState,
    tray::jobs::{JobEntry, job_count, job_entry, running_jobs},
};

use crate::fixtures::{Scene, each_slot_state, job, running};

fn entry(slots: &[SlotState], slot: usize) -> Option<JobEntry> {
    job_entry(&Scene::active(StatusMode::Active, slots).observe(), slot)
}

fn url(entry: Option<JobEntry>) -> Option<String> {
    entry?.url.map(|url| url.as_str().to_owned())
}

const ACTIONS: &str = "https://github.com/example-owner/example-repo/actions";

#[test]
fn should_label_a_known_job_and_link_its_page() {
    let known = entry(&[running(Some(job("Check", Some(111))))], 0).unwrap();
    assert_eq!(known.label, "example-owner/example-repo: Check");
    assert_eq!(
        url(Some(known)).unwrap(),
        format!("{ACTIONS}/runs/111/job/222")
    );
    let unnamed = entry(&[running(Some(job("", Some(111))))], 0).unwrap();
    assert_eq!(unnamed.label, "example-owner/example-repo: job 222");
    let without_run = entry(&[running(Some(job("Check", None)))], 0);
    assert_eq!(url(without_run).unwrap(), ACTIONS);
}

#[test]
fn should_link_the_actions_page_of_a_slot_that_waits_for_its_job() {
    let states = each_slot_state();
    for (index, state) in [(1, "starting"), (2, "waiting_for_pickup")] {
        let found = entry(&[states[index].clone()], 0).unwrap();
        assert_eq!(found.label, format!("example-owner/example-repo: {state}"));
        assert_eq!(url(Some(found)).unwrap(), ACTIONS);
    }
    let unknown_job = entry(&[running(None)], 0).unwrap();
    assert_eq!(unknown_job.label, "example-owner/example-repo: running");
}

#[test]
fn should_give_no_entry_to_a_slot_without_a_job() {
    let states = each_slot_state();
    for (index, state) in states.iter().enumerate() {
        let has_entry = entry(std::slice::from_ref(state), 0).is_some();
        assert_eq!(has_entry, matches!(index, 1 | 2 | 4), "{}", state.name());
    }
}

#[test]
fn should_label_an_unparsed_repository_as_plain_text_without_a_link() {
    let scene = Scene::active(StatusMode::Active, &[running(None)])
        .with_snapshot(|snapshot| snapshot.slots[0].repo = Some("bad repo/\u{1b}[31m".to_owned()));
    let found = job_entry(&scene.observe(), 0).unwrap();
    assert_eq!(found.label, "bad repo/?[31m: running");
    assert_eq!(found.url, None);
}

#[test]
fn should_find_the_entry_of_each_slot_by_its_index() {
    let slots = [SlotState::Idle, running(Some(job("Check", Some(111))))];
    assert_eq!(entry(&slots, 0), None);
    assert_eq!(
        entry(&slots, 1).unwrap().label,
        "example-owner/example-repo: Check"
    );
    assert_eq!(entry(&slots, 2), None);
}

#[test]
fn should_count_the_entries_and_the_running_jobs() {
    let states = each_slot_state();
    let slots = [
        states[2].clone(),
        running(None),
        states[0].clone(),
        running(None),
    ];
    let observation = Scene::active(StatusMode::Active, &slots).observe();
    assert_eq!(job_count(&observation), 3);
    assert_eq!(running_jobs(&observation), 2);
}

#[test]
fn should_give_no_entry_without_a_trusted_status_file() {
    let untrusted = Scene::active(StatusMode::Active, &[running(None)])
        .with_snapshot(|snapshot| snapshot.pid = 7)
        .observe();
    assert_eq!(job_entry(&untrusted, 0), None);
    assert_eq!(job_count(&untrusted), 0);
    assert_eq!(running_jobs(&untrusted), 0);
}
