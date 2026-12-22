use super::*;

fn long_question() -> Snapshot {
    let mut snapshot = question();
    let form = snapshot.prompts[0].details.questions.as_mut().unwrap();
    form[0].options[0].description = "long description ".repeat(500);
    snapshot
}

fn heading_visible(rt: &Runtime<Client>, label: &str) -> bool {
    rt.elements()
        .into_iter()
        .any(|e| e.text.as_deref() == Some(label) && e.visible[3] > 0.0)
}

fn scroll_down(rt: &mut Runtime<Client>) {
    for _ in 0..5 {
        tap(rt, Key::PageDown);
    }
    rt.frame(0.5);
}

#[test]
fn should_preserve_scroll_on_a_verdict_and_reset_it_on_a_new_form() {
    for mark in [false, true] {
        let mut snapshot = long_question();
        let heading = snapshot.prompts[0].details.questions.as_ref().unwrap()[0]
            .question
            .clone();
        let (mut rt, controls) = connected(snapshot.clone());
        if mark {
            tap(&mut rt, letter("1"));
        }
        assert!(heading_visible(&rt, &heading));
        scroll_down(&mut rt);
        assert!(!heading_visible(&rt, &heading));
        let prompt = &mut snapshot.prompts[0];
        prompt.target = Target::new(prompt.target.id().into(), vec![4]);
        prompt.details.judge = Some(Judgment {
            at: NOW,
            state: JudgeState::Judged(GivenVerdict {
                verdict: Verdict::Safe,
                summary: "Select formats".into(),
                reason: "Only changes the manual".into(),
            }),
        });
        show(&controls, snapshot.clone());
        rt.frame(FRAME);
        assert!(!heading_visible(&rt, &heading));
        snapshot.prompts[0].details.questions.as_mut().unwrap()[0].question = "Replacement?".into();
        show(&controls, snapshot);
        rt.frame(FRAME);
        assert!(heading_visible(&rt, "Replacement?"));
        none(&controls);
    }
}

fn scrolled_form_and_replacement() -> (Runtime<Client>, Controls, Snapshot) {
    let mut snapshot = long_question();
    let (mut rt, controls) = connected(snapshot.clone());
    let prompt = &mut snapshot.prompts[0];
    let form = prompt.details.questions.as_mut().unwrap();
    assert!(heading_visible(&rt, &form[0].question));
    scroll_down(&mut rt);
    assert!(!heading_visible(&rt, &form[0].question));
    prompt.target = Target::new(prompt.target.id().into(), vec![5]);
    form[0].question = "Replacement?".into();
    (rt, controls, snapshot)
}

#[test]
fn should_show_the_new_form_when_a_prompt_leaves_and_returns_while_hidden() {
    let (mut rt, controls, replacement) = scrolled_form_and_replacement();
    rt.set_live_visible(false);
    let commits = rune::commit_generation();
    show(&controls, Snapshot::default());
    assert!(rt.hidden_wake());
    assert!(rt.state.board.newest().unwrap().selected().is_none());
    show(&controls, replacement);
    assert!(rt.hidden_wake());
    assert_eq!(rune::commit_generation(), commits);
    rt.set_live_visible(true);
    rt.frame(FRAME);
    assert!(heading_visible(&rt, "Replacement?"));
    none(&controls);
}

#[test]
fn should_show_the_new_form_after_reselecting_a_prompt_before_a_commit() {
    let (mut rt, controls, replacement) = scrolled_form_and_replacement();
    let commits = rune::commit_generation();
    rt.state.board.select("prompt/3".into(), commits);
    rt.set_live_visible(false);
    show(&controls, replacement);
    assert!(rt.hidden_wake());
    let page = rt.state.board.newest().unwrap();
    assert_eq!(page.selection.as_deref(), Some("prompt/3"));
    rt.set_live_visible(true);
    rt.state.board.select("prompt/2".into(), commits);
    assert_eq!(rune::commit_generation(), commits);
    rt.frame(FRAME);
    assert!(heading_visible(&rt, "Replacement?"));
    none(&controls);
}

#[test]
fn should_show_the_heading_after_moving_between_long_questions() {
    let mut snapshot = long_question();
    let questions = snapshot.prompts[0].details.questions.as_mut().unwrap();
    let mut next = questions[0].clone();
    next.question = "Second question?".into();
    let first = questions[0].question.clone();
    questions.push(next);
    let (mut rt, controls) = connected(snapshot);
    tap(&mut rt, letter("1"));
    for (key, heading) in [(Key::Enter, "Second question?"), (Key::Escape, &first)] {
        scroll_down(&mut rt);
        assert!(!heading_visible(&rt, &first) && !heading_visible(&rt, "Second question?"));
        tap(&mut rt, key);
        rt.frame(0.5);
        assert!(heading_visible(&rt, heading), "{heading}");
        none(&controls);
    }
}
