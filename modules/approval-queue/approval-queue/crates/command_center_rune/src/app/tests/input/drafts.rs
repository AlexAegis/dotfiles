use super::*;
use command_center_api::Selection;
use rune::Ime;

mod layout;
mod scroll;

fn question() -> Snapshot {
    let mut snapshot = sample();
    snapshot.prompts.remove(0);
    snapshot
}

fn enter(rt: &mut Runtime<Client>, text: &str) {
    assert!(rt.state.editor.focused);
    rt.paste(text);
    rt.frame(FRAME);
    tap(rt, Key::Enter);
    assert!(rt.state.board.draft.is_none());
}

#[test]
fn should_keep_messages_separate_and_send_only_the_selected_message() {
    let (mut rt, controls) = connected(open());
    click(&mut rt, "Message");
    enter(&mut rt, " approved locally ");
    tap(&mut rt, letter("j"));
    tap(&mut rt, letter("m"));
    assert_eq!(rt.state.editor.text, "");
    enter(&mut rt, "for the form");
    tap(&mut rt, letter("k"));
    tap(&mut rt, letter("m"));
    assert_eq!(rt.state.editor.text, "approved locally");
    tap(&mut rt, Key::Escape);
    none(&controls);
    tap(&mut rt, Key::Enter);
    let Command::Decide {
        decision, message, ..
    } = controls.submitted.try_recv().unwrap()
    else {
        panic!()
    };
    assert_eq!(decision, Decision::ApproveOnce);
    assert_eq!(message.as_deref(), Some("approved locally"));
    none(&controls);
}

#[test]
fn should_keep_editing_after_clicking_a_disabled_control() {
    for key in ["m", "t"] {
        let (mut rt, controls) = connected(question());
        tap(&mut rt, letter(key));
        assert!(rt.state.editor.focused);
        for control in [
            "prompt/3",
            "Mute 10 min",
            "1 hour",
            "option/0",
            "Type answer",
        ] {
            click(&mut rt, control);
            assert!(rt.state.editor.focused, "{control}");
            rt.accessibility_action(control, rune::a11y::Action::Click, None);
            rt.frame(FRAME);
            assert!(rt.state.editor.focused, "{control}");
            assert!(!texts(&rt).contains(&"View changed: press again".into()));
            none(&controls);
        }
        assert_eq!(
            rt.state.board.newest().unwrap().selection.as_deref(),
            Some("prompt/2")
        );
        tap(&mut rt, letter("d"));
        rt.paste("abc");
        rt.frame(FRAME);
        rt.ime(Ime::Commit("!".into()));
        rt.frame(FRAME);
        none(&controls);
        assert!(rt.state.editor.focused);
        assert_eq!(rt.state.editor.text, "dabc!");
        tap(&mut rt, Key::Escape);
        click(&mut rt, "prompt/3");
        assert_eq!(
            rt.state.board.newest().unwrap().selection.as_deref(),
            Some("prompt/3")
        );
    }
}

#[test]
fn should_ignore_text_and_restart_the_quiet_second_for_all_input_sources() {
    for click_first in [false, true] {
        for source in ["key", "paste", "ime"] {
            let (mut rt, controls) = connected(open());
            tap(&mut rt, letter("m"));
            rt.window_focus(true);
            rt.frame(FRAME);
            rt.frame(0.7);
            if click_first {
                click(&mut rt, "draft");
            }
            assert!(!rt.state.editor.focused);
            match source {
                "key" => {
                    rt.key(event(letter("a")));
                }
                "paste" => {
                    rt.paste("clipboard");
                }
                _ => {
                    rt.ime(Ime::Commit("compose".into()));
                }
            }
            rt.frame(FRAME);
            assert_eq!(
                texts(&rt)
                    .iter()
                    .filter(|s| *s == "Wait one second without typing")
                    .count(),
                1
            );
            rt.frame(0.55);
            assert!(!rt.state.editor.focused, "{source} click={click_first}");
            assert_eq!(rt.state.editor.text, "");
            rt.frame(0.55);
            rt.frame(FRAME);
            assert!(rt.state.editor.focused, "{source} click={click_first}");
            rt.key(event(letter("d")));
            rt.frame(FRAME);
            rt.paste(" ok");
            rt.frame(FRAME);
            rt.ime(Ime::Commit("!".into()));
            rt.frame(FRAME);
            assert_eq!(rt.state.editor.text, "d ok!");
            none(&controls);
        }
    }
}

#[test]
fn should_address_a_message_to_the_new_selection_in_one_frame() {
    let (mut rt, controls) = connected(open());
    rt.key(event(letter("j")));
    rt.key(event(letter("m")));
    rt.frame(FRAME);
    enter(&mut rt, "this question");
    let page = rt.state.board.newest().unwrap();
    assert_eq!(page.prompt().unwrap().target.id(), "2");
    assert_eq!(
        page.answers().unwrap().message.as_deref(),
        Some("this question")
    );
    tap(&mut rt, letter("k"));
    assert!(rt.state.board.newest().unwrap().answers().is_none());
    none(&controls);
}

#[test]
fn should_send_choices_and_text_in_question_order_after_going_back() {
    let mut snapshot = question();
    let target = snapshot.prompts[0].target.clone();
    let questions = snapshot.prompts[0].details.questions.as_mut().unwrap();
    let mut copy = questions[0].clone();
    copy.multi_select = false;
    copy.question = "Choose one".into();
    questions.push(copy);
    let (mut rt, controls) = connected(snapshot);
    refused_key(&mut rt, &controls, Key::Enter);
    assert!(texts(&rt).contains(&"Choose an option or type an answer".into()));
    tap(&mut rt, letter("2"));
    click(&mut rt, "option/0");
    tap(&mut rt, letter("t"));
    enter(&mut rt, "also plain");
    click(&mut rt, "Next");
    assert!(texts(&rt).contains(&"Choose one".into()));
    tap(&mut rt, letter("1"));
    tap(&mut rt, letter("2"));
    tap(&mut rt, Key::Escape);
    assert!(texts(&rt).contains(&"also plain".into()));
    tap(&mut rt, Key::Enter);
    assert!(texts(&rt).contains(&"Choose one".into()));
    click(&mut rt, "Type answer");
    enter(&mut rt, "plain");
    none(&controls);
    click(&mut rt, "Send answers");
    decision(
        &controls,
        &Decision::Respond(vec![
            Selection {
                choices: vec![0, 1],
                typed: Some("also plain".into()),
            },
            Selection {
                choices: vec![],
                typed: Some("plain".into()),
            },
        ]),
        &target,
    );
}

#[test]
fn should_bound_text_and_check_the_combined_answer_length() {
    let (mut rt, controls) = connected(question());
    tap(&mut rt, letter("1"));
    tap(&mut rt, letter("t"));
    enter(&mut rt, &"é".repeat(501));
    refused_key(&mut rt, &controls, Key::Enter);
    assert!(texts(&rt).contains(&"Answer exceeds 500 characters".into()));
    tap(&mut rt, letter("1"));
    tap(&mut rt, Key::Enter);
    let Command::Decide {
        decision: Decision::Respond(answers),
        ..
    } = controls.submitted.try_recv().unwrap()
    else {
        panic!()
    };
    assert_eq!(answers[0].typed, Some("é".repeat(500)));
}

#[test]
fn should_drop_an_open_typed_answer_when_the_form_changes() {
    let mut snapshot = question();
    let (mut rt, controls) = connected(snapshot.clone());
    tap(&mut rt, letter("1"));
    tap(&mut rt, letter("t"));
    rt.paste("old answer");
    rt.frame(FRAME);
    snapshot.prompts[0].details.questions.as_mut().unwrap()[0]
        .options
        .swap(0, 1);
    show(&controls, snapshot);
    rt.frame(FRAME);
    assert_eq!(rt.state.editor.text, "");
    assert!(texts(&rt).contains(&"Questions changed: answers cleared".into()));
    tap(&mut rt, letter("d"));
    none(&controls);
    tap(&mut rt, Key::Enter);
    assert!(rt.state.board.draft.is_none());
    refused_key(&mut rt, &controls, Key::Enter);
    tap(&mut rt, letter("1"));
    tap(&mut rt, Key::Enter);
    assert!(matches!(
        controls.submitted.try_recv(),
        Ok(Command::Decide {
            decision: Decision::Respond(_),
            ..
        })
    ));
    none(&controls);
}

#[test]
fn should_clear_the_editor_when_a_hidden_form_changes() {
    let mut snapshot = question();
    let (mut rt, controls) = connected(snapshot.clone());
    tap(&mut rt, letter("t"));
    rt.paste("old answer");
    rt.frame(FRAME);
    assert_eq!(rt.state.editor.text, "old answer");
    rt.set_live_visible(false);
    snapshot.prompts[0].details.questions.as_mut().unwrap()[0]
        .options
        .remove(0);
    show(&controls, snapshot);
    rt.frame(FRAME);
    rt.set_live_visible(true);
    rt.frame(FRAME);
    assert_eq!(rt.state.editor.text, "");
    tap(&mut rt, letter("a"));
    tap(&mut rt, Key::Enter);
    assert!(rt.state.board.draft.is_none());
    none(&controls);
}

#[test]
fn should_keep_pasted_word_boundaries_in_both_editors() {
    let (mut rt, controls) = connected(question());
    let prefix = "é".repeat(490);
    for key in ["m", "t"] {
        tap(&mut rt, letter(key));
        enter(&mut rt, &format!("{prefix}\na\tb\r\ncdéfgh"));
    }
    tap(&mut rt, Key::Enter);
    let Command::Decide {
        decision: Decision::Respond(answers),
        message,
        ..
    } = controls.submitted.try_recv().unwrap()
    else {
        panic!()
    };
    let expected = Some(format!("{prefix} a b cdéfg"));
    assert_eq!(message, expected);
    assert_eq!(answers[0].typed, expected);
    none(&controls);
}
