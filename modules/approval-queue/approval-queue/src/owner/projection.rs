use command_center_api::{Prompt, PromptDetails, ReadStatus, Target, review::JudgeState};

use crate::{
    entry::Entry,
    listed_entry::ListedEntry,
    question::{kind_of, questions_of},
};

impl Entry {
    pub(super) fn target(&self, id: String, status: ReadStatus) -> serde_json::Result<Target> {
        let mut phase = self.judge.clone();
        if let Some(judgment) = &mut phase
            && let JudgeState::InReview { messages, .. } = &mut judgment.state
        {
            *messages = 0;
            judgment.at = 0;
        }
        let revision = serde_json::to_vec(&(
            status as u8,
            phase,
            &self.host,
            &self.session,
            &self.user,
            self.user_is_verified,
            &self.folder,
            &self.mode,
            self.list_only,
            &self.tool,
            &self.input,
            self.answer_format.is_joined(),
        ))?;
        Ok(Target::new(id, revision))
    }
}

impl ListedEntry {
    pub fn prompt(self, read_status: ReadStatus) -> serde_json::Result<Prompt> {
        let entry = self.entry;
        let received_millis = self
            .id
            .split_once('-')
            .map(|(prefix, _)| prefix)
            .filter(|prefix| prefix.len() >= 19 && prefix.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|prefix| prefix.parse::<u128>().ok())
            .map_or_else(
                || entry.received.saturating_mul(1000),
                |nanos| u64::try_from(nanos / 1_000_000).unwrap_or(u64::MAX),
            );
        let target = entry.target(self.id, read_status)?;
        let summary = entry.summary()?;
        Ok(Prompt {
            target,
            details: PromptDetails {
                received_millis,
                kind: kind_of(&entry.tool),
                fields: entry.fields(),
                questions: questions_of(&entry),
                actions: entry.actions(),
                summary,
                received: entry.received,
                user: entry.user,
                user_is_verified: entry.user_is_verified,
                host: entry.host,
                session: entry.session,
                folder: entry.folder,
                mode: entry.mode,
                tool: entry.tool,
                title: entry.title,
                title_pending: entry.title_pending,
                reason: entry.reason,
                list_only: entry.list_only,
                judge: entry.judge,
                read_status,
            },
        })
    }
}
