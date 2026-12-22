use super::*;
use command_center_api::Outcome;

#[test]
fn should_leave_the_prompt_unanswered_when_the_last_frame_showed_a_pending_decline() {
    let (runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let (delivered, inbox) = mpsc::channel();
    let (mut rt, resume) = paused_with_results(&queue, delivered);
    let answers = runtime.path().join("approval-queue/answers");
    let disabled = answers.with_file_name("paused-answers");
    fs::rename(&answers, &disabled).unwrap();
    tap(&mut rt, Key::Text("d".into()));
    resume.send(()).unwrap();
    let result = inbox.recv_timeout(WAIT).unwrap();
    assert_eq!(result.sequence, 1);
    assert!(matches!(result.outcome, Outcome::Refused(reason) if reason.contains("not stored")));
    fs::rename(&disabled, &answers).unwrap();
    assert!(shows(&rt, "Sending..."));
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), None);
    tap(&mut rt, Key::Text("a".into()));
    assert!(shows(&rt, "not stored"));
    close(&mut rt);
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), None);
}

#[test]
fn should_leave_the_prompt_unanswered_when_typing_continues_after_a_form_change() {
    for (prefix, next) in [("pl", "a"), ("re", "d")] {
        let (runtime, queue) = queue();
        let mut prompt = entry("AskUserQuestion");
        let remove_form = next == "a";
        if !remove_form {
            prompt.answer_format = AnswerFormat::Arrays;
        }
        prompt.input.insert(
            "questions".into(),
            json!([{"question":"Format?", "options":[{"label":"A"},{"label":"B"}]}]),
        );
        let waiting = queue.add(&prompt).unwrap();
        let mut rt = connected(&queue);
        let old = rt.state.board.drawn().unwrap().snapshot.prompts[0]
            .target
            .clone();
        tap(&mut rt, Key::Text("t".into()));
        assert!(rt.find("draft").is_some());
        rt.paste(prefix);
        rt.frame(FRAME);
        if remove_form {
            prompt.input.remove("questions");
        } else {
            prompt.input["questions"][0]["options"]
                .as_array_mut()
                .unwrap()
                .swap(0, 1);
        }
        let path = runtime
            .path()
            .join("approval-queue/entries")
            .join(format!("{}.json", waiting.id()));
        fs::write(path, serde_json::to_vec(&prompt).unwrap()).unwrap();
        until(&mut rt, "changed form", |rt| {
            let page = rt.state.board.drawn().unwrap();
            !page.snapshot.stale
                && page.snapshot.prompts.first().is_some_and(|p| {
                    p.target.id() == old.id()
                        && p.target != old
                        && p.details.questions.is_none() == remove_form
                })
        });
        assert!(shows(&rt, "Questions changed"));
        tap(&mut rt, Key::Text(next.into()));
        close(&mut rt);
        assert_eq!(queue.answer_for(waiting.id()).unwrap(), None);
    }
}

#[test]
fn should_send_a_corrected_form_by_enter_or_click_above_a_clipped_option() {
    for keyboard in [false, true] {
        let (runtime, queue) = queue();
        let mut prompt = entry("AskUserQuestion");
        prompt.answer_format = AnswerFormat::Arrays;
        prompt.input.insert(
            "questions".into(),
            json!([{
                "question": "",
                "options": [
                    {"label": "HTML", "description": "long description ".repeat(500)},
                    {"label": "PDF"}
                ]
            }]),
        );
        let waiting = queue.add(&prompt).unwrap();
        let mut rt = connected(&queue);
        assert!(shows(&rt, "Approve once"));
        prompt.input["questions"][0]["question"] = json!("Format?");
        let path = runtime
            .path()
            .join("approval-queue/entries")
            .join(format!("{}.json", waiting.id()));
        fs::write(path, serde_json::to_vec(&prompt).unwrap()).unwrap();
        until(&mut rt, "corrected form", |rt| {
            rt.state
                .board
                .drawn()
                .unwrap()
                .snapshot
                .prompts
                .first()
                .is_some_and(|p| p.details.questions.is_some())
        });
        tap(&mut rt, Key::Text("1".into()));
        assert!(shows(&rt, "Selected"));
        if keyboard {
            tap(&mut rt, Key::Enter);
        } else {
            click(&mut rt, "Send answers");
        }
        close(&mut rt);
        let Some(Answer::Allow {
            answers: Some(Answers::Arrays(parts)),
            ..
        }) = queue.answer_for(waiting.id()).unwrap()
        else {
            panic!("Missing form answer")
        };
        assert_eq!(parts["Format?"], ["HTML"]);
    }
}
