use super::*;

#[test]
fn should_shake_only_a_visible_decision() {
    let mut board = scene("review");
    for input in [Input::Type, Input::Option(0)] {
        assert!(matches!(board.key(input, false, "", 2), Effect::None));
        assert_eq!(board.gestures.shake, None);
    }
    refuse(&mut board, AnswerKey::Approve);
    assert_eq!(
        board.gestures.shake,
        Some((Control::Approve, Duration::from_millis(400)))
    );
    let mut board = scene("notification");
    refuse(&mut board, AnswerKey::Approve);
    assert_eq!(board.gestures.shake, None);
}

#[test]
fn should_shake_a_closed_action_for_300_ms_without_restarting_it() {
    let mut board = scene("review");
    refuse(&mut board, AnswerKey::Approve);
    let approval = Some((Control::Approve, Duration::from_millis(400)));
    assert_eq!(board.gestures.shake, approval);
    board.poll(0.2, 3, NOW, None);
    refuse(&mut board, AnswerKey::Approve);
    assert_eq!(board.gestures.shake, approval);
    board.poll(0.399, 4, NOW, None);
    assert_eq!(board.gestures.shake, approval);
    board.poll(0.4, 5, NOW, None);
    assert_eq!(board.gestures.shake, None);
}

#[test]
fn should_shake_a_second_closed_action_immediately() {
    let mut board = scene("review");
    refuse(&mut board, AnswerKey::Approve);
    board.poll(0.2, 3, NOW, None);
    refuse(&mut board, AnswerKey::Decline);
    assert_eq!(
        board.gestures.shake,
        Some((Control::Decline, Duration::from_millis(500)))
    );
}
