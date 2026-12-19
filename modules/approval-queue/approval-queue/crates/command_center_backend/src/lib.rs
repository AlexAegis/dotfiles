#[path = "../../../src/backend.rs"]
mod backend;

#[cfg(feature = "test-support")]
pub use backend::*;
pub use backend::{CommandCenter, log_text::failed, serve};
#[cfg(not(feature = "test-support"))]
use backend::{
    alert_settings, alerts, answer, clock_reading, display_text, entry, entry_id, float_in_sound,
    folder_files, judge_deadlines, judge_lines, judge_review, judge_slots, judge_state,
    judge_store, listed_entry, locked_files, log_text, notification, open_list, outcome,
    ping_watch, process_tree, question, question_input, queue_folder, queue_units, request,
    review_policy, service, session_groups, session_state, session_store, side_files, sound_socket,
    tray_view,
};

#[cfg(test)]
mod notifier_contract_test;
#[cfg(test)]
mod window_contract_test;
