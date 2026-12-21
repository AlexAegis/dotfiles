use super::api_text;
use crate::theme::{BODY, CAUTION, DANGER, HEADING, Ink, REVIEW, SAFE, VERDICT, bright, tint};
use command_center_api::{
    PromptDetails, ReadStatus,
    review::{JudgeState, Verdict},
};
use rune::{El, col, text};

pub fn view(details: &PromptDetails, ink: &Ink) -> El {
    let mut panel = col().key("judgment").w_full().gap(6.0);
    if details.read_status == ReadStatus::Degraded {
        panel = panel.child(
            text("Cannot read the latest judgment")
                .font(HEADING)
                .color(bright(DANGER)),
        );
    }
    let Some(judgment) = &details.judge else {
        return panel;
    };
    let Some((label, hue)) = status(&judgment.state) else {
        return panel;
    };
    let verdict = match &judgment.state {
        JudgeState::InReview { messages, .. } => {
            return panel.child(
                text(format!("{label}   Judge messages: {messages}"))
                    .font(HEADING)
                    .color(bright(REVIEW)),
            );
        }
        JudgeState::DeclinedByJudge(v) | JudgeState::ApprovedByJudge(v) | JudgeState::Judged(v) => {
            Some(v)
        }
        _ => None,
    };
    let mut body = col()
        .key("verdict")
        .w_full()
        .fill(tint(hue))
        .radius(9.0)
        .padding(14.0)
        .gap(5.0)
        .child(text(label).font(VERDICT).color(bright(hue)));
    if let Some(v) = verdict {
        body = body
            .child(
                api_text::line(&v.summary, HEADING, ink.text)
                    .w_full()
                    .wrap_anywhere(),
            )
            .child(
                api_text::line(&v.reason, BODY, ink.dim)
                    .w_full()
                    .wrap_anywhere(),
            );
    }
    panel.child(body)
}

pub fn status(state: &JudgeState) -> Option<(&'static str, f32)> {
    Some(match state {
        JudgeState::NoJudge => return None,
        JudgeState::Waiting | JudgeState::InReview { judging: false, .. } => {
            ("Waiting for review", REVIEW)
        }
        JudgeState::InReview { judging: true, .. } => ("Review in progress", REVIEW),
        JudgeState::NotJudged => ("Not reviewed", CAUTION),
        JudgeState::DeclinedByJudge(_) => ("Declined by judge", DANGER),
        JudgeState::ApprovedByJudge(_) => ("Approved by judge", SAFE),
        JudgeState::Judged(v) => match v.verdict {
            Verdict::Safe => ("Safe", SAFE),
            Verdict::Capped => ("Safe, needs approval", SAFE),
            Verdict::Suspicious => ("Suspicious", CAUTION),
            Verdict::Dangerous => ("Dangerous", DANGER),
        },
    })
}
