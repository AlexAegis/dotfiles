pub mod action;
pub mod button_effects;
pub mod button_looks;
pub mod button_press;
pub mod buttons;
pub mod command_center_page;
pub mod command_center_view;
pub mod effects;
mod entry_pane;
mod entry_row;
mod entry_text;
pub mod float_ins;
pub mod highlight;
pub mod input_wait;
pub mod key;
pub mod keyboard_modes;
pub mod list_actions;
pub mod list_clock;
pub mod list_effects;
pub mod list_input;
pub mod list_pass;
pub mod list_state;
pub mod list_view;
mod message_draft;
mod pane_button;
mod pane_motion;
pub mod pane_text;
pub mod question_draft;
pub mod queue_item;
pub mod terminal_event;
pub mod terminal_key;
pub mod verdict_badge;

use command_center_api::{
    Prompt, PromptDetails, START_COMMAND, display_text, float_in_sound, review, session,
};
mod notification {
    pub use command_center_api::notification::*;
    pub(crate) mod view;
}
mod terminal;
pub use terminal::run;
