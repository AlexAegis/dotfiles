use crate::{Board, Item, Page, board::DraftKind};
use command_center_api::{Command, Decision, Update, review::JudgeState};
use std::time::Duration;

mod commands;
mod keys;
#[cfg(test)]
mod tests;
#[cfg(feature = "desktop")]
pub(crate) use commands::{CAPACITY, UNKNOWN_OUTCOME};
pub(crate) use keys::{AnswerKey, Input, KeyId, LONG_MUTE, NOT_QUIET, SHORT_MUTE};

const QUEUE_CHANGED: &str = "Queue changed: press again";
const VIEW_CHANGED: &str = "View changed: press again";
const UNAVAILABLE: &str = "Queue unavailable";
pub(crate) const MISSING_ANSWER: &str = "Choose an option or type an answer";
const SHAKE: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Control {
    Approve,
    Decline,
    Respond,
    Dismiss,
    Option(usize),
    Type,
    Message,
    Back,
    Mute(Duration),
    Unmute,
}

impl Control {
    fn global(self) -> bool {
        matches!(self, Self::Mute(_) | Self::Unmute)
    }

    fn open(self, page: &Page) -> bool {
        match self {
            Self::Approve => page.primary() == Some(self) && page.can_approve(),
            Self::Decline => page.can_decline(),
            Self::Respond => page.question().is_some() && page.can_approve(),
            Self::Dismiss => page.primary() == Some(self),
            Self::Option(_) | Self::Type | Self::Back => page.question().is_some(),
            Self::Message => page.prompt().is_some(),
            Self::Mute(_) | Self::Unmute => true,
        }
    }
}

pub(crate) enum Effect {
    None,
    Pass,
    Edit(String),
    Submit(commands::Submission),
    Quit,
    Scroll(f64),
}

struct Press {
    control: Control,
    page: Page,
}

#[derive(Default, PartialEq, Eq)]
enum ConnectionState {
    #[default]
    Waiting,
    Available,
    Closing,
}

#[derive(Default, PartialEq, Eq)]
enum Availability {
    #[default]
    Unavailable,
    Answered,
    Available,
}

#[derive(Default)]
pub(crate) struct Gestures {
    state: ConnectionState,
    drawn_availability: Availability,
    held: Option<(KeyId, Press)>,
    pointer: Option<Press>,
    keys_down: Vec<(KeyId, AnswerKey)>,
    quiet_at: Duration,
    pub text_at: Duration,
    pub status: Option<String>,
    pub shake: Option<(Control, Duration)>,
    commands: commands::Commands,
}

impl Gestures {
    fn availability(&self, page: Option<&Page>) -> Availability {
        if self.state != ConnectionState::Available || page.is_none() {
            Availability::Unavailable
        } else if page.is_some_and(|p| self.commands.answered(p)) {
            Availability::Answered
        } else {
            Availability::Available
        }
    }

    #[cfg(all(test, feature = "desktop"))]
    pub fn unarmed(&self) -> bool {
        self.held.is_none()
    }

    pub fn closing(&self) -> bool {
        self.state == ConnectionState::Closing
    }

    pub fn close(&mut self) {
        self.state = ConnectionState::Closing;
        self.cancel();
    }

    pub fn cancel(&mut self) {
        self.held = None;
        self.pointer = None;
    }

    pub fn hidden(&mut self) {
        self.cancel();
        self.drawn_availability = Availability::Unavailable;
    }

    pub fn cancel_pointer(&mut self) {
        self.pointer = None;
    }

    fn cancel_changed(&mut self) {
        if self.held.is_some() || self.pointer.is_some() {
            self.status = Some(QUEUE_CHANGED.into());
        }
        self.cancel();
    }

    pub fn activity(&mut self, clock: Duration) {
        self.quiet_at = clock + Duration::from_secs(1);
    }

    pub fn focus(&mut self, focused: bool, clock: Duration) {
        if !focused {
            self.keys_down.clear();
            self.cancel();
        }
        self.activity(clock);
        self.text_at = self.quiet_at;
    }

    pub fn next_wake(&self, clock: Duration, editing: bool) -> Option<Duration> {
        let text = (editing && self.text_at > clock).then(|| self.text_at.saturating_sub(clock));
        let shake = self
            .shake
            .map(|(_, end)| end.saturating_sub(clock).min(Duration::from_millis(16)));
        text.into_iter().chain(shake).min()
    }

    pub fn tick(&mut self, clock: Duration) -> bool {
        let active = self.shake.is_some();
        self.shake = self.shake.filter(|(_, end)| *end > clock);
        active
    }

    pub fn receive(&mut self, update: &Update, page: Option<&Page>, clock: Duration) {
        let before = self.availability(page);
        if update.interrupted || before == Availability::Unavailable {
            self.drawn_availability = Availability::Unavailable;
        } else if before == Availability::Answered
            && self.drawn_availability == Availability::Available
        {
            self.drawn_availability = Availability::Answered;
        }
        if update.interrupted {
            self.cancel_changed();
            self.state = ConnectionState::Waiting;
            self.activity(clock);
        }
        if page
            .and_then(Page::prompt)
            .is_some_and(|p| update.changed_prompts.contains(p.target.id()))
        {
            self.cancel_changed();
        }
        if let Some(snapshot) = &update.snapshot {
            self.state = if snapshot.stale || snapshot.stopped {
                self.cancel_changed();
                ConnectionState::Waiting
            } else {
                ConnectionState::Available
            };
        }
        self.commands.receive(update, page);
        if before != Availability::Available
            && self.availability(page) == Availability::Available
            && page.is_some_and(|p| p.selection.is_some())
        {
            self.activity(clock);
        }
    }

    pub fn refresh(&mut self, old: &Page, page: &Page, clock: Duration) {
        fn judge(page: &Page) -> Option<&JudgeState> {
            page.prompt()
                .and_then(|p| p.details.judge.as_ref())
                .map(|j| &j.state)
        }
        let changed = match (judge(old), judge(page)) {
            (
                Some(JudgeState::InReview { judging: a, .. }),
                Some(JudgeState::InReview { judging: b, .. }),
            ) => a != b,
            (before, after) => before != after,
        };
        if old.selection != page.selection
            || old.snapshot.stale != page.snapshot.stale
            || (!old.can_approve() && page.can_approve())
            || (!old.can_decline() && page.can_decline())
            || (page.primary() == Some(Control::Dismiss) && !old.has_same_item(page))
            || changed
        {
            self.activity(clock);
        }
        if !old.has_same_item(page) && (old.selection.is_some() || page.selection.is_some()) {
            self.cancel_changed();
        }
    }
}

impl Board {
    pub(crate) fn enabled(&self, control: Control) -> bool {
        self.gestures.state == ConnectionState::Available
            && self.draft.is_none()
            && self.newest().is_some_and(|page| {
                control.open(page) && (control.global() || !self.gestures.commands.answered(page))
            })
    }

    fn check(&self, control: Control, shown: &Page) -> Result<(), &'static str> {
        if self.view_changed || self.draft.is_some() {
            return Err(VIEW_CHANGED);
        }
        if self.gestures.state != ConnectionState::Available {
            return Err(UNAVAILABLE);
        }
        let current = self.newest().ok_or(QUEUE_CHANGED)?;
        if self.gestures.drawn_availability == Availability::Unavailable {
            return Err(QUEUE_CHANGED);
        }
        if !control.global() {
            if !shown.has_same_item(current) {
                return Err(QUEUE_CHANGED);
            }
            if self.gestures.drawn_availability == Availability::Answered
                || self.gestures.commands.answered(current)
            {
                return Err(if control == Control::Dismiss {
                    "The notification is already dismissed"
                } else {
                    "The prompt has its answer"
                });
            }
        }
        if !control.open(shown) || !control.open(current) {
            return Err("Action unavailable");
        }
        Ok(())
    }

    fn arm(&mut self, control: Control) -> Option<Press> {
        let check = self.drawn().ok_or(QUEUE_CHANGED).and_then(|page| {
            self.check(control, page)?;
            Ok(Press {
                control,
                page: page.clone(),
            })
        });
        match check {
            Ok(press) => {
                if control == Control::Respond
                    && let Err(reason) = press.page.valid_selections()
                {
                    self.gestures.status = Some(reason);
                    return None;
                }
                Some(press)
            }
            Err(reason) => {
                self.gestures.status = Some(reason.into());
                if reason == "Action unavailable"
                    && self.newest().is_some_and(|page| {
                        page.primary() == Some(control)
                            || (control == Control::Decline && page.prompt().is_some())
                    })
                    && self
                        .gestures
                        .shake
                        .is_none_or(|(action, _)| action != control)
                {
                    self.gestures.shake = Some((control, self.clock + SHAKE));
                }
                None
            }
        }
    }

    pub(crate) fn pointer_down(&mut self, control: Control, inside: bool) {
        if inside {
            self.gestures.commands.acknowledge();
            self.gestures.status = None;
            self.gestures.pointer = self.arm(control);
        } else if self
            .gestures
            .pointer
            .as_ref()
            .is_some_and(|p| p.control == control)
        {
            self.gestures.cancel_pointer();
        }
    }

    pub(crate) fn activate(
        &mut self,
        control: Control,
        accessible: bool,
        inside: bool,
        commits: u64,
    ) -> Effect {
        if accessible {
            self.gestures.commands.acknowledge();
            self.gestures.status = None;
            return self
                .arm(control)
                .map_or(Effect::None, |p| self.fire(p, commits));
        }
        let press = self.gestures.pointer.take();
        if !inside {
            return Effect::None;
        }
        if let Some(press) = press.filter(|p| p.control == control) {
            return self.fire(press, commits);
        }
        if self.arm(control).is_some() {
            self.gestures.status = Some("Click not taken: press again".into());
        }
        Effect::None
    }

    fn fire(&mut self, press: Press, commits: u64) -> Effect {
        let Press { control, page } = press;
        if let Err(reason) = self.check(control, &page) {
            self.gestures.status = Some(reason.into());
            return Effect::None;
        }
        self.gestures.status = None;
        self.gestures.activity(self.clock);
        match control {
            Control::Option(index) => self.pick(index, commits),
            Control::Back => self.move_question(false, commits),
            Control::Message | Control::Type => {
                let kind = if control == Control::Message {
                    DraftKind::Message
                } else {
                    DraftKind::Typed
                };
                return self
                    .open_draft(kind, commits)
                    .map_or(Effect::None, Effect::Edit);
            }
            Control::Dismiss => {
                if let Some(Item::Notification(n)) = page.selected() {
                    return self.submit(Command::Dismiss {
                        key: n.key.clone(),
                        incident_sent_at: n.notification.incident_sent_at,
                    });
                }
            }
            Control::Mute(duration) => return self.submit(Command::Mute(duration)),
            Control::Unmute => return self.submit(Command::Unmute),
            Control::Approve | Control::Decline | Control::Respond => {
                let Some(prompt) = page.prompt() else {
                    return Effect::None;
                };
                let answers = page.answers();
                let decision = match control {
                    Control::Decline => Decision::Decline,
                    Control::Respond => {
                        if !page.last_question() {
                            self.move_question(true, commits);
                            return Effect::None;
                        }
                        let Some(answers) = answers else {
                            return Effect::None;
                        };
                        Decision::Respond(answers.selections.clone())
                    }
                    _ => Decision::ApproveOnce,
                };
                return self.submit(Command::Decide {
                    target: prompt.target.clone(),
                    decision,
                    message: answers.and_then(|a| a.message.clone()),
                });
            }
        }
        Effect::None
    }
}
