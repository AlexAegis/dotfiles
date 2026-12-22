use super::*;

#[test]
fn should_return_to_the_first_question_with_the_scrolled_back_button() {
    for step in [FRAME, TIMER] {
        let mut snapshot = open();
        snapshot.prompts.remove(0);
        let questions = snapshot.prompts[0].details.questions.as_mut().unwrap();
        let mut second = questions[0].clone();
        second.options[0].description = "long description ".repeat(500);
        questions.push(second);
        let (mut rt, controls) = connected(snapshot);
        tap(&mut rt, letter("1"));
        click(&mut rt, "Next");
        rt.frame(FRAME);
        let visible = |rt: &Runtime<Client>| {
            rt.elements()
                .into_iter()
                .any(|e| e.key.as_deref() == Some("Back") && e.visible[3] > 0.0)
        };
        assert!(!visible(&rt));
        rt.update(|client, tx| {
            let page = client.board.newest().unwrap();
            let key = page.selected().unwrap().scroll_key(page);
            tx.scroll_by_f64(key, None, Some(100_000.0));
        });
        rt.frame(0.5);
        assert!(visible(&rt));
        timer(&mut rt);
        primary(&mut rt, "Back");
        rt.frame(step);
        assert!(texts(&rt).contains(&"Question 1 of 2".into()));
        assert!(texts(&rt).contains(&"Selected".into()));
        none(&controls);
    }
}

#[test]
fn should_take_the_first_click_on_a_visible_part_of_a_scrolled_option() {
    for step in [FRAME, TIMER] {
        let mut snapshot = open();
        snapshot.prompts.remove(0);
        let questions = snapshot.prompts[0].details.questions.as_mut().unwrap();
        questions[0].options[0].description = "long description ".repeat(500);
        questions.push(questions[0].clone());
        let (mut rt, controls) = connected(snapshot);
        for index in 0..2 {
            if index == 1 {
                rt.set_viewport((560.0, 620.0), 1.0);
                rt.frame(FRAME);
                tap(&mut rt, Key::PageDown);
                rt.frame(0.5);
            }
            timer(&mut rt);
            let [x, y, w, h] = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("option/0"))
                .unwrap()
                .visible;
            assert!(w > 10.0 && h > 10.0);
            let position = (x + w / 2.0, y + h / 2.0);
            button(&mut rt, Primary, true, position);
            button(&mut rt, Primary, false, position);
            rt.frame(step);
            assert!(texts(&rt).contains(&"Selected".into()), "question {index}");
            none(&controls);
            if index == 0 {
                primary(&mut rt, "Next");
                rt.frame(step);
                assert!(texts(&rt).contains(&"Question 2 of 2".into()));
            }
        }
        primary(&mut rt, "Send answers");
        rt.frame(step);
        let Ok(Command::Decide {
            decision: Decision::Respond(answers),
            ..
        }) = controls.submitted.try_recv()
        else {
            panic!()
        };
        assert_eq!(answers.len(), 2);
        assert!(answers.iter().all(|selection| selection.choices == [0]));
        none(&controls);
    }
}

#[test]
fn should_refuse_approval_until_a_frame_shows_recovery() {
    for hidden in [None, Some(true), Some(false)] {
        for accessible in [false, true] {
            for outcome in [Outcome::Refused("Try later".into()), Outcome::Indeterminate] {
                let snapshot = open();
                let target = snapshot.prompts[0].target.clone();
                let (mut rt, controls) = connected(snapshot);
                tap(&mut rt, letter("d"));
                decision(&controls, &Decision::Decline, &target);
                if let Some(hidden) = hidden {
                    availability::reopen(&mut rt, &controls, outcome, hidden);
                } else {
                    assert!(texts(&rt).contains(&"Sending...".into()));
                    deliver(&controls, availability::failure(outcome));
                }
                let approve = |rt: &mut Runtime<Client>| {
                    if accessible {
                        assert!(rt.accessibility_action(APPROVE, Action::Click, None));
                    } else {
                        primary(rt, APPROVE);
                    }
                    rt.frame(FRAME);
                };
                approve(&mut rt);
                none(&controls);
                assert!(rt.state.board.gestures.status.is_some());
                approve(&mut rt);
                decision(&controls, &Decision::ApproveOnce, &target);
            }
        }
    }
}

#[test]
fn should_ignore_options_clipped_behind_the_action_row() {
    for name in ["Send answers", "Decline", "Message"] {
        for step in [FRAME, TIMER] {
            let mut snapshot = open();
            snapshot.prompts.remove(0);
            let target = snapshot.prompts[0].target.clone();
            let question = &mut snapshot.prompts[0].details.questions.as_mut().unwrap()[0];
            question.options[0].description = "long description ".repeat(500);
            let (mut rt, controls) = connected(snapshot);
            tap(&mut rt, letter("1"));
            timer(&mut rt);
            let (_, y) = rt.find(name).unwrap();
            let option = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("option/0"))
                .unwrap();
            assert!(
                y > option.visible[1] + option.visible[3] && y < option.rect[1] + option.rect[3]
            );
            primary(&mut rt, name);
            rt.frame(step);
            match name {
                "Send answers" => decision(
                    &controls,
                    &Decision::Respond(vec![command_center_api::Selection {
                        choices: vec![0],
                        typed: None,
                    }]),
                    &target,
                ),
                "Decline" => decision(&controls, &Decision::Decline, &target),
                _ => {
                    assert!(rt.state.editor.focused);
                    none(&controls);
                }
            }
        }
    }
}
