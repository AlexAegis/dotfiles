use std::{
    collections::HashMap,
    time::{Duration, Instant, SystemTime},
};

use crate::{
    Prompt,
    action::Action,
    action::Response,
    button_looks::ButtonLooks,
    buttons::{AnswerButton, AnswerButtons, PaneButton},
    key::Key,
    list_effects::ListEffects,
    message_draft::MessageDraft,
    notification::ListedNotification,
    pane_text::PaneTextCache,
    question_draft::QuestionDraft,
    queue_item::ItemId,
    review::JudgeState,
    session::ListedSession,
};

mod answer_keys;
mod effects_view;
mod held_answer;
mod items;
mod judge_view;
mod key_down;
mod key_routing;

use answer_keys::KeyReleases;
use held_answer::HeldAnswer;
pub use held_answer::KEY_RELEASE_GRACE;
use key_down::KeysDown;
pub use key_down::SAME_KEY_WINDOW;

const QUIET_TIME: Duration = Duration::from_secs(1);
const NOT_QUIET: &str = "Too early. Press the key after 1 second without a key.";
const SAME_KEY_AGAIN: &str = "No answer: the same key came again within 0.7 seconds";
const ANSWERED: &str = "The prompt has its answer";
const NO_PROMPT: &str = "No prompt waits";
const DRAFT_ENTRY_LEFT: &str = "The prompt left the queue. Esc closes the message.";
const DRAFT_JUDGE_DECLINED: &str = "The judge declined the prompt. Esc closes the message.";
const QUESTION_ENTRY_LEFT: &str = "The prompt left the queue. Esc closes the text.";
const PASTE_IGNORED: &str = "Pasted text is no answer. The m key opens a message.";
const PASTE_IGNORED_BY_QUESTION: &str = "Pasted text is no answer. The t key opens a text.";
const PASTE_IGNORED_BY_NOTIFICATION: &str =
    "Pasted text is no answer. A notification takes no message.";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrawnPane {
    pub scroll_limit: u16,
    pub shows_buttons: bool,
    pub at_millis: u64,
}

/// What the list shows: the waiting entries, active notifications, the
/// selected item and the text that the owner types.
#[derive(Debug, Default)]
pub struct ListState {
    entries: Vec<Prompt>,
    notifications: Vec<ListedNotification>,
    order: Vec<ItemId>,
    selected: Option<ItemId>,
    quiet_from: Option<Instant>,
    /// The end of the quiet time after the window got the focus. An open
    /// message takes no key before it.
    focus_quiet_from: Option<Instant>,
    answered: HashMap<String, Response>,
    recorded: HashMap<String, Response>,
    approve_active_since: Option<Instant>,
    dismissed_pending: HashMap<String, u64>,
    /// The message field while it is open.
    draft: Option<MessageDraft>,
    /// The message that the next answer to each entry gets, by its ID.
    messages: HashMap<String, String>,
    /// The marks so far for the questions of each entry, by its ID.
    questions: HashMap<String, QuestionDraft>,
    scroll: u16,
    scroll_limit: u16,
    notice: Option<String>,
    refresh_error: Option<String>,
    pings_muted_until: Option<SystemTime>,
    sessions: Vec<ListedSession>,
    pub(crate) stale: bool,
    queue_stopped: bool,
    buttons: AnswerButtons,
    buttons_drawn: bool,
    drawn_at_millis: u64,
    drawn_looks: Option<(String, ButtonLooks)>,
    draft_judgment: Option<(String, JudgeState)>,
    effects: ListEffects,
    effects_at_millis: u64,
    pane_text: PaneTextCache,
    key_releases: KeyReleases,
    last_answer_key: Option<(Key, Instant)>,
    keys_queued_since: Option<Instant>,
    queue_changed_at: Option<Instant>,
    keys_down: KeysDown,
    held_answer: Option<HeldAnswer>,
    fired_answer: Option<Action>,
}

impl ListState {
    /// Takes the current prompt entries of the queue without notifications.
    pub fn refresh(&mut self, entries: Vec<Prompt>, now: Instant) {
        self.refresh_queue(entries, Vec::new(), now);
    }

    /// The window of the list got the focus.
    pub fn gain_focus(&mut self, now: Instant) {
        self.start_quiet_time(now);
        self.focus_quiet_from = Some(now + QUIET_TIME);
    }

    /// Shows a failure that is no refused answer.
    pub fn report(&mut self, failure: &str) {
        self.notice = Some(failure.to_owned());
    }

    pub(crate) fn show_refresh_error(&mut self, error: Option<String>) {
        self.refresh_error = error;
    }

    /// True while the quiet time after a new focus lasts. An open message
    /// or own answer then takes no key and no pasted text, and the quiet time starts again.
    fn refuses_after_new_focus(&mut self, now: Instant) -> bool {
        let refuses = self.focus_quiet_from.is_some_and(|from| now < from);
        if refuses {
            self.focus_quiet_from = Some(now + QUIET_TIME);
            self.notice = Some(NOT_QUIET.to_owned());
        }
        refuses
    }

    /// Takes text that the terminal marks as pasted: text of the message, and
    /// never keys of the list. A line break becomes a space.
    pub fn paste(&mut self, text: &str, now: Instant) {
        if self.takes_text() && self.refuses_after_new_focus(now) {
            return;
        }
        let pasted = text.chars().map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        });
        if let Some(draft) = &mut self.draft {
            self.notice = None;
            pasted.for_each(|character| draft.push(character));
        } else if let Some(questions) = self
            .questions
            .values_mut()
            .find(|draft| draft.text().is_some())
        {
            self.notice = None;
            pasted.for_each(|character| questions.push(character));
        } else {
            let notice = if self.selected_notification().is_some() {
                PASTE_IGNORED_BY_NOTIFICATION
            } else if self.question_draft().is_some() {
                PASTE_IGNORED_BY_QUESTION
            } else {
                PASTE_IGNORED
            };
            self.notice = Some(notice.to_owned());
            self.start_quiet_time(now);
        }
    }

    /// Takes back an answer that the queue refused, so the owner can answer
    /// again.
    pub fn report_refused_answer(&mut self, id: &str, reason: &str) {
        self.answered.remove(id);
        self.notice = Some(reason.to_owned());
    }

    pub fn confirm_answer(&mut self, id: &str) {
        if let Some(answer) = self.answered.get(id) {
            self.recorded.insert(id.into(), answer.clone());
        }
    }

    pub(crate) fn recorded_answer(&self, id: &str) -> Option<&Response> {
        self.recorded.get(id)
    }

    /// Takes the sessions that reported a state, for the part below the
    /// prompts.
    pub fn show_sessions(&mut self, sessions: Vec<ListedSession>) {
        self.sessions = sessions;
    }

    #[must_use]
    pub fn sessions(&self) -> &[ListedSession] {
        &self.sessions
    }

    /// Takes the time until which the pings are muted, for the title.
    pub fn show_mute(&mut self, until: Option<SystemTime>) {
        self.pings_muted_until = until;
    }

    #[must_use]
    pub fn pings_muted_until(&self) -> Option<SystemTime> {
        self.pings_muted_until
    }

    /// Takes whether the socket of the queue is gone, for the border of the
    /// list and the empty pane.
    pub fn show_queue_stopped(&mut self, stopped: bool) {
        self.queue_stopped = stopped;
    }

    #[must_use]
    pub fn queue_stopped(&self) -> bool {
        self.queue_stopped
    }

    /// Takes the count of the lines that the selected item has below its
    /// pane, which is how far the pane scrolls.
    pub fn limit_scroll(&mut self, limit: u16) {
        self.scroll_limit = limit;
        self.scroll = self.scroll.min(limit);
    }

    pub fn show_drawn_pane(&mut self, drawn: DrawnPane, now: Instant) {
        self.limit_scroll(drawn.scroll_limit);
        self.buttons_drawn = drawn.shows_buttons;
        self.drawn_at_millis = drawn.at_millis;
        self.start_quiet_time_at_new_active_button(now);
        if !drawn.shows_buttons {
            self.buttons.focus_list();
        }
    }

    #[must_use]
    pub fn entries(&self) -> &[Prompt] {
        &self.entries
    }

    #[must_use]
    pub fn selected(&self) -> Option<&Prompt> {
        let ItemId::Prompt(id) = self.selected.as_ref()? else {
            return None;
        };
        self.entries.iter().find(|listed| listed.target.id() == id)
    }

    #[must_use]
    pub fn selected_notification(&self) -> Option<&ListedNotification> {
        let ItemId::Notification(key) = self.selected.as_ref()? else {
            return None;
        };
        self.notification_of(key)
    }

    fn notification_of(&self, key: &str) -> Option<&ListedNotification> {
        self.notifications.iter().find(|listed| listed.key == key)
    }

    /// The answer that the owner gave to the entry and that its service
    /// process did not take yet.
    #[must_use]
    pub fn answer_of(&self, id: &str) -> Option<&Response> {
        self.answered.get(id)
    }

    /// The questions of the selected entry with the marks so far. `None`
    /// for an entry without questions that the list can answer.
    #[must_use]
    pub fn question_draft(&self) -> Option<QuestionDraft> {
        let listed = self.selected()?;
        match self.questions.get(listed.target.id()) {
            Some(draft) => Some(draft.clone()),
            None => Some(QuestionDraft::new(
                listed.target.id().to_owned(),
                listed.details.questions.clone()?,
            )),
        }
    }

    /// The text of an own answer to a question while the owner types it.
    #[must_use]
    pub fn question_text(&self) -> Option<&str> {
        self.questions.values().find_map(QuestionDraft::text)
    }

    /// The text of the message field while it is open.
    #[must_use]
    pub fn message(&self) -> Option<&str> {
        self.draft.as_ref().map(|draft| draft.text.as_str())
    }

    /// True while the message field is open for the selected entry. An
    /// open message of an entry that left belongs to no pane.
    #[must_use]
    pub fn message_is_of_selected(&self) -> bool {
        self.draft
            .as_ref()
            .zip(self.selected())
            .is_some_and(|(draft, listed)| listed.target.id() == draft.id)
    }

    /// The message that the next answer to the selected entry gets.
    #[must_use]
    pub fn kept_message(&self) -> Option<&str> {
        let selected = self.selected()?;
        self.messages.get(selected.target.id()).map(String::as_str)
    }

    #[must_use]
    pub fn notice(&self) -> Option<&str> {
        if self.notice.as_deref() == Some(NOT_QUIET) {
            self.notice.as_deref()
        } else if self.draft_entry_left() {
            Some(if self.draft_was_declined_by_judge() {
                DRAFT_JUDGE_DECLINED
            } else {
                DRAFT_ENTRY_LEFT
            })
        } else if self.draft.is_none() && self.question_text_entry_left() {
            Some(QUESTION_ENTRY_LEFT)
        } else {
            self.notice.as_deref().or(self.refresh_error.as_deref())
        }
    }

    #[must_use]
    pub fn scroll(&self) -> u16 {
        self.scroll
    }

    #[must_use]
    pub fn focused_button(&self) -> Option<AnswerButton> {
        self.buttons.focused()
    }

    #[must_use]
    pub fn focused_pane_button(&self) -> Option<PaneButton> {
        self.buttons.focused_pane()
    }

    #[must_use]
    pub fn pressed_button(&self) -> Option<AnswerButton> {
        self.buttons.pressed()
    }

    #[must_use]
    pub fn pressed_pane_button(&self) -> Option<PaneButton> {
        self.buttons.pressed_pane()
    }

    pub fn update_pressed_look(&mut self, now: Instant) {
        self.buttons
            .update_pressed_look(self.selected.as_ref(), now);
    }

    pub(crate) fn buttons(&self) -> &AnswerButtons {
        &self.buttons
    }

    pub(crate) fn pane_text(&self) -> &PaneTextCache {
        &self.pane_text
    }

    fn draft_entry_left(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| !contains(&self.entries, &draft.id))
    }

    fn question_text_entry_left(&self) -> bool {
        self.questions
            .values()
            .any(|draft| draft.text().is_some() && !contains(&self.entries, draft.id()))
    }

    fn start_quiet_time(&mut self, now: Instant) {
        self.quiet_from = Some(now + QUIET_TIME);
    }

    fn is_quiet(&self, now: Instant) -> bool {
        self.quiet_from.is_none_or(|from| now >= from)
    }

    fn target(&mut self, is_same_key_again: bool) -> Option<String> {
        let id = self.unanswered()?;
        if is_same_key_again {
            self.notice = Some(SAME_KEY_AGAIN.to_owned());
            return None;
        }
        Some(id)
    }

    /// The selected entry when it has no answer. Else sets the notice.
    fn unanswered(&mut self) -> Option<String> {
        let selected = self.selected().map(|listed| listed.target.id().to_owned());
        let refusal = match &selected {
            None => NO_PROMPT,
            Some(id) if self.answered.contains_key(id) => ANSWERED,
            Some(_) => return selected,
        };
        self.notice = Some(refusal.to_owned());
        None
    }

    fn record(&mut self, target: command_center_api::Target, answer: Response) -> Action {
        self.answered.insert(target.id().into(), answer.clone());
        Action::Answer { target, answer }
    }
}

fn contains(entries: &[Prompt], id: &str) -> bool {
    entries.iter().any(|listed| listed.target.id() == id)
}
