use std::collections::HashMap;

use command_center_api::{Command, CommandResult, Outcome, SubmitError, Subscription};

use crate::{action::Action, list_state::ListState, queue_item::ItemId};

#[derive(Default)]
pub struct Delivery {
    pending: HashMap<u64, Option<ItemId>>,
}

impl Delivery {
    pub fn submit(
        &mut self,
        action: Action,
        window: &dyn Subscription,
        state: &mut ListState,
    ) -> bool {
        let (command, item) = match action {
            Action::Quit => return true,
            Action::Answer { target, answer } => {
                let id = ItemId::Prompt(target.id().into());
                (answer.command(target), Some(id))
            }
            Action::DismissNotification {
                key,
                incident_sent_at,
            } => (
                Command::Dismiss {
                    key: key.clone(),
                    incident_sent_at,
                },
                Some(ItemId::Notification(key)),
            ),
            Action::MutePings(time) => (Command::Mute(time), None),
            Action::UnmutePings => (Command::Unmute, None),
        };
        match window.submit(command) {
            Ok(sequence) => {
                self.pending.insert(sequence, item);
            }
            Err(error) => refused(
                state,
                item.as_ref(),
                match error {
                    SubmitError::Full => "Too many pending commands",
                    SubmitError::Unavailable => "Queue unavailable",
                },
            ),
        }
        false
    }

    #[must_use]
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn complete(
        &mut self,
        state: &mut ListState,
        results: impl IntoIterator<Item = CommandResult>,
    ) {
        for result in results {
            let Some(item) = self.pending.remove(&result.sequence) else {
                continue;
            };
            match result.outcome {
                Outcome::Recorded => {
                    if let Some(ItemId::Prompt(id)) = item {
                        state.confirm_answer(&id);
                    }
                }
                Outcome::Refused(reason) => refused(state, item.as_ref(), &reason),
                Outcome::Indeterminate => refused(state, item.as_ref(), "Command outcome unknown"),
            }
        }
    }

    pub(crate) fn report_on_close(&mut self, result: CommandResult) {
        if self.pending.remove(&result.sequence).is_some() {
            match result.outcome {
                Outcome::Recorded => {}
                Outcome::Refused(reason) => eprintln!("{reason}"),
                Outcome::Indeterminate => eprintln!("Command outcome unknown"),
            }
        }
    }
}

fn refused(state: &mut ListState, item: Option<&ItemId>, reason: &str) {
    match item {
        Some(ItemId::Prompt(id)) => state.report_refused_answer(id, reason),
        Some(ItemId::Notification(key)) => state.report_refused_dismissal(key, reason),
        None => state.report(reason),
    }
}
