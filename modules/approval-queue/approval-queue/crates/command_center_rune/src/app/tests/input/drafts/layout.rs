use super::*;

fn assert_draft_header_fits(
    rt: &Runtime<Client>,
    width: f32,
    height: f32,
    labels: &[&str],
    wrapped: bool,
) {
    let elements = rt.elements();
    let done = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("done"))
        .unwrap();
    assert!(
        done.rect[0] >= 0.0
            && done.rect[0] + done.rect[2] <= width
            && done.rect[1] >= 0.0
            && done.rect[1] + done.rect[3] <= height
            && done.visible[2] >= done.rect[2] - 1.0
            && done.visible[3] >= done.rect[3] - 1.0,
        "Close rect {:?} visible {:?} in {width}x{height}",
        done.rect,
        done.visible
    );
    for &label in labels {
        let item = elements
            .iter()
            .find(|e| e.text.as_deref() == Some(label))
            .unwrap();
        let text_size = item.text_size.unwrap();
        assert!(
            item.rect[0] + item.rect[2] <= done.rect[0] + 0.5
                && item.rect[0] + text_size[0] <= done.rect[0] + 0.5
                && text_size[0] <= item.rect[2] + 0.5,
            "{label:?} rect {:?} text {text_size:?} overlaps Close {:?} in {width}",
            item.rect,
            done.rect
        );
        if wrapped {
            assert!(
                text_size[1] > item.text_style.as_ref().unwrap().line_height,
                "{label:?} did not wrap at {width}: {text_size:?}"
            );
        }
    }
}

#[test]
fn should_keep_the_departure_verdict_until_the_draft_closes() {
    for (width, close_by_click, has_verdict) in [
        (320.0, false, true),
        (240.0, true, true),
        (120.0, true, true),
        (120.0, true, false),
    ] {
        let (mut rt, controls) = connected(open());
        rt.set_viewport((width, 620.0), 1.0);
        tap(&mut rt, letter("m"));
        rt.paste("draft");
        rt.frame(FRAME);
        let mut next = open();
        next.prompts.remove(0);
        let departures = if has_verdict {
            [(
                "1".into(),
                Judgment {
                    at: NOW,
                    state: JudgeState::DeclinedByJudge(GivenVerdict {
                        verdict: Verdict::Dangerous,
                        summary: "declined".into(),
                        reason: "unsafe".into(),
                    }),
                },
            )]
            .into()
        } else {
            std::collections::BTreeMap::new()
        };
        deliver(
            &controls,
            Update {
                snapshot: Some(next),
                departures,
                ..Update::default()
            },
        );
        rt.frame(FRAME);
        let status = if has_verdict {
            "Declined by judge"
        } else {
            "Prompt left the queue"
        };
        assert_draft_header_fits(&rt, width, 620.0, &["Message", status], width <= 120.0);
        assert_eq!(rt.state.editor.text, "draft");
        if close_by_click {
            click(&mut rt, "done");
        } else {
            tap(&mut rt, Key::Enter);
        }
        assert!(rt.state.board.draft.is_none());
        assert!(rt.state.board.newest().unwrap().answers().is_none());
        none(&controls);
    }
}

#[test]
fn should_ignore_continued_typing_until_the_changed_form_is_dismissed() {
    for width in [320.0, 240.0, 120.0] {
        for leave in ["Close", "Escape", "Enter"] {
            let mut snapshot = question();
            let (mut rt, controls) = connected(snapshot.clone());
            rt.set_viewport((width, 620.0), 1.0);
            tap(&mut rt, letter("t"));
            rt.paste("old answer");
            rt.frame(FRAME);
            snapshot.prompts[0].details.questions = None;
            show(&controls, snapshot);
            rt.key(event(letter("d")));
            rt.frame(FRAME);
            assert!(rt.state.board.gestures.unarmed());
            rt.key_up(event(letter("d")));
            rt.paste("q");
            rt.ime(Ime::Commit("a".into()));
            rt.frame(FRAME);
            assert_eq!(rt.state.editor.text, "");
            assert!(!rt.state.editor.focused);
            assert!(rt.find("draft").is_none());
            assert_draft_header_fits(
                &rt,
                width,
                620.0,
                &["Questions changed: answers cleared"],
                width <= 240.0,
            );
            match leave {
                "Close" => click(&mut rt, "done"),
                "Escape" => tap(&mut rt, Key::Escape),
                _ => tap(&mut rt, Key::Enter),
            }
            assert!(rt.state.board.draft.is_none());
            none(&controls);
            tap(&mut rt, letter("d"));
            assert!(matches!(
                controls.submitted.try_recv(),
                Ok(Command::Decide {
                    decision: Decision::Decline,
                    ..
                })
            ));
            none(&controls);
        }
    }
}

#[test]
fn should_wrap_wait_for_input_in_a_narrow_draft() {
    for width in [150.0, 60.0] {
        let (mut rt, _controls) = connected(open());
        rt.set_viewport((width, 620.0), 1.0);
        rt.window_focus(true);
        rt.frame(FRAME);
        tap(&mut rt, letter("m"));
        let elements = rt.elements();
        let notice = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("wait-for-input"))
            .unwrap();
        let text_size = notice.text_size.unwrap();
        assert!(
            notice.rect[0] + notice.rect[2] <= width + 0.5
                && text_size[0] <= notice.rect[2] + 0.5
                && text_size[1] > notice.text_style.as_ref().unwrap().line_height,
            "wait-for-input rect {:?} text {text_size:?} in {width}",
            notice.rect
        );
    }
}
