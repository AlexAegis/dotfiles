use std::time::{Duration, Instant};

use approval_queue::{
    CommandCenter, action::Action, list_actions::Delivery, list_state::ListState,
    queue_folder::QueueFolder,
};

const WAIT: Duration = Duration::from_secs(3);

pub fn deliver(mut action: Action, queue: &QueueFolder, state: &mut ListState) -> bool {
    let window = CommandCenter::new(queue.clone()).open_window().unwrap();
    let initial = window.receive(WAIT).unwrap().snapshot.unwrap();
    assert!(!initial.stale, "{:?}", initial.errors);
    state.show_mute(initial.muted_until);
    if let Action::Answer { target, .. } = &mut action
        && let Some(prompt) = initial.prompts.into_iter().find(|p| p.target == *target)
    {
        *target = prompt.target;
    }
    let mut delivery = Delivery::default();
    let quits = delivery.submit(action, window.as_ref(), state);
    if !quits {
        let deadline = Instant::now() + WAIT;
        loop {
            let update = window
                .receive(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            if let Some(snapshot) = update.snapshot {
                state.show_mute(snapshot.muted_until);
            }
            if !update.results.is_empty() {
                delivery.complete(state, update.results);
                break;
            }
        }
        if state.pings_muted_until() != queue.pings_muted_until() {
            let snapshot = window.receive(WAIT).unwrap().snapshot.unwrap();
            state.show_mute(snapshot.muted_until);
        }
    }
    assert_eq!(window.close(WAIT), []);
    quits
}
