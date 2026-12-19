use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use command_center_api::{Command, Decision, Selection};

use crate::{
    answer::{Answer, Answers},
    entry::Entry,
    judge_deadlines::millis_of,
    question::{Question, questions_of},
    queue_folder::QueueFolder,
    request::AnswerFormat,
    sound_socket::send_sound,
};

pub(super) fn execute(
    queue: &QueueFolder,
    command: Command,
    clock: impl FnOnce() -> SystemTime,
) -> Result<()> {
    match command {
        Command::Decide {
            target,
            decision,
            message,
        } => {
            let decline = matches!(decision, Decision::Decline);
            queue.decide(
                target.id(),
                |entry| {
                    let message = message
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned);
                    match decision {
                        Decision::Decline => Ok(Answer::Deny { message }),
                        Decision::ApproveOnce => Ok(Answer::Allow {
                            answers: None,
                            message,
                        }),
                        Decision::Respond(selections) => Ok(Answer::Allow {
                            answers: Some(encode(entry, selections)?),
                            message,
                        }),
                    }
                },
                |entry| {
                    let mut prompt = entry.clone();
                    let status = queue.read_review(target.id(), &mut prompt);
                    ensure!(
                        prompt.target(target.id().into(), status)? == target,
                        "Prompt changed"
                    );
                    let actions = prompt.actions();
                    let available = if decline {
                        actions.decline
                    } else {
                        actions.can_approve(millis_of(clock()))
                    };
                    ensure!(available, "Action unavailable");
                    Ok(())
                },
            )
        }
        Command::Dismiss {
            key,
            incident_sent_at,
        } => {
            let epoch = clock().duration_since(UNIX_EPOCH)?.as_secs();
            ensure!(
                queue.dismiss_notification(&key, incident_sent_at, epoch)?,
                "Notification changed"
            );
            Ok(())
        }
        Command::Mute(duration) => queue.mute_pings(clock(), duration),
        Command::Unmute => queue.unmute_pings(),
        Command::Sound(sound) => Ok(send_sound(queue.sound_socket(), &sound)?),
    }
}

fn encode(entry: &Entry, selections: Vec<Selection>) -> Result<Answers> {
    let questions = questions_of(entry).context("Prompt has no questions")?;
    ensure!(
        questions.len() == selections.len(),
        "Question count changed"
    );
    let answers = questions
        .into_iter()
        .zip(selections)
        .map(|(question, selection)| {
            let values = selected(&question, selection)?;
            Ok((question.question, values))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(match entry.answer_format {
        AnswerFormat::Arrays => Answers::Arrays(answers.into_iter().collect()),
        AnswerFormat::Joined => Answers::Joined(
            answers
                .into_iter()
                .map(|(question, parts)| (question, parts.join(", ")))
                .collect(),
        ),
    })
}

fn selected(question: &Question, mut selection: Selection) -> Result<Vec<String>> {
    let choices = &mut selection.choices;
    choices.sort_unstable();
    ensure!(
        choices.windows(2).all(|pair| pair[0] != pair[1]),
        "Repeated choice"
    );
    let mut parts = choices
        .iter()
        .map(|&index| {
            question
                .options
                .get(index)
                .map(|choice| choice.label.clone())
                .context("Unknown choice")
        })
        .collect::<Result<Vec<_>>>()?;
    if let Some(typed) = selection.typed {
        ensure!(!typed.trim().is_empty(), "Empty response");
        parts.push(typed);
    }
    ensure!(
        !parts.is_empty() && (question.multi_select || parts.len() == 1),
        "Invalid response count"
    );
    Ok(parts)
}
