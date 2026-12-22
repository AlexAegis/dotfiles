use super::{Board, Page};
use command_center_api::{
    Selection, Update,
    question::{MAX_MESSAGE_CHARS, Question},
    review::Judgment,
};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DraftKind {
    Message,
    Typed,
    Changed,
}

pub(crate) struct Draft {
    id: String,
    pub kind: DraftKind,
    pub departure: Option<Judgment>,
    pub departed: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Answers {
    pub message: Option<String>,
    pub index: usize,
    pub selections: Vec<Selection>,
}

impl Answers {
    fn new(count: usize) -> Self {
        Self {
            selections: vec![
                Selection {
                    choices: vec![],
                    typed: None
                };
                count
            ],
            ..Self::default()
        }
    }

    pub fn current(&self) -> Option<&Selection> {
        self.selections.get(self.index)
    }

    fn validate(&self, questions: &[Question]) -> Result<(), String> {
        for (marks, question) in self.selections.iter().zip(questions).take(self.index + 1) {
            let parts = marks
                .choices
                .iter()
                .filter_map(|&i| question.options.get(i))
                .map(|option| option.label.as_str())
                .chain(marks.typed.as_deref())
                .collect::<Vec<_>>();
            if parts.is_empty() {
                return Err(crate::gestures::MISSING_ANSWER.into());
            }
            if parts.join(", ").chars().count() > MAX_MESSAGE_CHARS {
                return Err(format!("Answer exceeds {MAX_MESSAGE_CHARS} characters"));
            }
        }
        Ok(())
    }
}

impl Page {
    pub(crate) fn valid_selections(&self) -> Result<(), String> {
        let questions = self
            .prompt()
            .and_then(|p| p.details.questions.as_deref())
            .unwrap_or_default();
        self.answers()
            .ok_or_else(|| crate::gestures::MISSING_ANSWER.to_owned())?
            .validate(questions)
    }

    pub(crate) fn answers(&self) -> Option<&Answers> {
        self.answers.get(self.prompt()?.target.id())
    }

    pub(crate) fn question(&self) -> Option<&Question> {
        let questions = self.prompt()?.details.questions.as_ref()?;
        questions.get(self.answers().map_or(0, |a| a.index))
    }

    pub(crate) fn last_question(&self) -> bool {
        self.prompt()
            .and_then(|p| p.details.questions.as_ref())
            .is_some_and(|q| self.answers().map_or(0, |a| a.index) + 1 == q.len())
    }

    pub(super) fn keep_answers(&mut self, previous: &mut Self) {
        if previous.answers.is_empty() {
            return;
        }
        let mut answers = std::mem::take(&mut previous.answers);
        Arc::make_mut(&mut answers).retain(|id, draft| {
            let find = |page: &Page| {
                page.snapshot
                    .prompts
                    .iter()
                    .position(|p| p.target.id() == id)
            };
            let (Some(old), Some(new)) = (find(previous), find(self)) else {
                return false;
            };
            if previous.snapshot.prompts[old].details.questions
                != self.snapshot.prompts[new].details.questions
            {
                let message = draft.message.take();
                *draft = Answers::new(
                    self.snapshot.prompts[new]
                        .details
                        .questions
                        .as_ref()
                        .map_or(0, Vec::len),
                );
                draft.message = message;
            }
            true
        });
        self.answers = answers;
    }

    fn answers_mut(&mut self) -> Option<&mut Answers> {
        let prompt = self.prompt()?;
        let id = prompt.target.id().to_owned();
        let count = prompt.details.questions.as_ref().map_or(0, Vec::len);
        Some(
            Arc::make_mut(&mut self.answers)
                .entry(id)
                .or_insert_with(|| Answers::new(count)),
        )
    }
}

impl Board {
    #[cfg(feature = "desktop")]
    pub(crate) fn editing(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| draft.kind != DraftKind::Changed)
    }

    pub(crate) fn pick(&mut self, index: usize, commits: u64) {
        let Some(page) = self.newest.as_mut() else {
            return;
        };
        let Some(question) = page.question() else {
            return;
        };
        if index >= question.options.len() {
            self.gestures.status = Some("No such option".into());
            return;
        }
        let multi = question.multi_select;
        if let Some(answers) = page.answers_mut()
            && let Some(marks) = answers.selections.get_mut(answers.index)
        {
            let picked = marks.choices.contains(&index);
            if !multi {
                marks.choices.clear();
                marks.typed = None;
            }
            if picked {
                marks.choices.retain(|i| *i != index);
            } else {
                marks.choices.push(index);
                marks.choices.sort_unstable();
            }
            self.changed(commits);
        }
    }

    pub(crate) fn move_question(&mut self, next: bool, commits: u64) {
        if let Some(page) = self.newest.as_mut()
            && let Some(answers) = page.answers_mut()
        {
            let index = if next {
                answers.index + 1
            } else {
                answers.index.saturating_sub(1)
            };
            if index != answers.index && index < answers.selections.len() {
                answers.index = index;
                page.focus = page.primary();
                self.changed(commits);
            }
        }
    }

    pub(crate) fn open_draft(&mut self, kind: DraftKind, commits: u64) -> Option<String> {
        let page = self.newest()?;
        let prompt = page.prompt()?;
        let answers = page.answers();
        let text = match kind {
            DraftKind::Changed => return None,
            DraftKind::Message => answers.and_then(|a| a.message.clone()),
            DraftKind::Typed => {
                page.question()?;
                answers
                    .and_then(Answers::current)
                    .and_then(|s| s.typed.clone())
            }
        };
        self.draft = Some(Draft {
            id: prompt.target.id().into(),
            kind,
            departure: None,
            departed: false,
        });
        self.changed(commits);
        Some(text.unwrap_or_default())
    }

    pub(crate) fn close_draft(&mut self, text: &str, save: bool, commits: u64) {
        let Some(draft) = self.draft.take() else {
            return;
        };
        self.changed(commits);
        if draft.departed
            || draft.kind == DraftKind::Changed
            || (!save && draft.kind == DraftKind::Typed)
        {
            return;
        }
        let Some(page) = self.newest.as_mut() else {
            return;
        };
        if page.prompt().is_none_or(|p| p.target.id() != draft.id) {
            return;
        }
        let multi = page.question().is_some_and(|q| q.multi_select);
        let Some(answers) = page.answers_mut() else {
            return;
        };
        let text: String = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(MAX_MESSAGE_CHARS)
            .collect();
        let value = (!text.trim().is_empty()).then(|| text.trim().to_owned());
        match draft.kind {
            DraftKind::Changed => {}
            DraftKind::Message => answers.message = value,
            DraftKind::Typed => {
                if let Some(marks) = answers.selections.get_mut(answers.index) {
                    if !multi && value.is_some() {
                        marks.choices.clear();
                    }
                    marks.typed = value;
                }
            }
        }
    }

    pub(super) fn refresh_draft(&mut self, update: &Update) {
        let Some(draft) = &mut self.draft else { return };
        if let Some(verdict) = update.departures.get(&draft.id) {
            draft.departure = Some(verdict.clone());
            draft.departed = true;
        }
        let Some(snapshot) = &update.snapshot else {
            return;
        };
        let Some(prompt) = snapshot.prompts.iter().find(|p| p.target.id() == draft.id) else {
            draft.departed = true;
            return;
        };
        if draft.kind == DraftKind::Typed
            && self
                .newest
                .as_ref()
                .and_then(Page::prompt)
                .is_none_or(|old| old.details.questions != prompt.details.questions)
        {
            draft.kind = DraftKind::Changed;
        }
    }
}
