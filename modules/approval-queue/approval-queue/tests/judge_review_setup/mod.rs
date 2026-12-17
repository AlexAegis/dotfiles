#![allow(
    dead_code,
    reason = "each test file of the judge review uses a part of the helpers"
)]

use approval_queue::{
    clock_reading::ClockReading,
    entry::Entry,
    judge_lines::{GivenVerdict, JudgeLine, ServiceLine, Verdict},
    judge_review::JudgeReview,
    judge_state::{JudgeState, Judgment},
    queue_folder::QueueFolder,
    waiting_entry::WaitingEntry,
};
use tempfile::TempDir;

use crate::queue_folder_setup::{entry, queue};

pub const ADDED: u64 = 1_795_000_000_000;

pub struct Judged {
    pub runtime_folder: TempDir,
    pub queue: QueueFolder,
    pub waiting: WaitingEntry,
    pub entry: Entry,
}

pub fn judged(mode: &str, list_only: bool) -> Judged {
    let (runtime_folder, queue) = queue();
    let entry = Entry {
        mode: mode.to_owned(),
        list_only,
        judge: Some(Judgment {
            state: JudgeState::Waiting,
            at: ADDED,
        }),
        ..entry("Bash")
    };
    let waiting = queue.add(&entry).unwrap();
    Judged {
        runtime_folder,
        queue,
        waiting,
        entry,
    }
}

pub fn at(after_added: u64) -> ClockReading {
    ClockReading {
        wall_millis: ADDED + after_added,
        steady_millis: after_added,
    }
}

pub fn verdict(verdict: Verdict) -> JudgeLine {
    JudgeLine::Verdict(GivenVerdict {
        verdict,
        reason: "Not its folder".to_owned(),
        summary: "Removes a worktree".to_owned(),
    })
}

pub fn stored(judged: &Judged) -> JudgeState {
    judged
        .queue
        .judgment_of(judged.waiting.id())
        .map(|judgment| judgment.state)
        .unwrap()
}

impl Judged {
    pub fn review(&self) -> JudgeReview<'_> {
        JudgeReview::of(&self.queue, self.waiting.id(), &self.entry, 0)
    }
}

pub fn judging(judged: &Judged) -> JudgeReview<'_> {
    let mut review = judged.review();
    assert_eq!(
        review.take_line(Some(JudgeLine::Started), at(100)),
        [ServiceLine::Accepted]
    );
    let go = review.tick(at(200));
    if judged.entry.mode == "auto" {
        assert!(matches!(go.as_slice(), [ServiceLine::GoWithApproval(_)]));
    } else {
        assert_eq!(go, [ServiceLine::Go]);
    }
    review
}
