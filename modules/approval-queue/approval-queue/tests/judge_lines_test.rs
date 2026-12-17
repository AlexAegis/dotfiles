use approval_queue::{
    judge_lines::{
        GivenVerdict, HookLine, JudgeLine, MAX_REASON_CHARS, MAX_SUMMARY_CHARS, ServiceLine,
        TitleCall, Verdict, has_format_or_control_character,
    },
    request::TitleUpdate,
};
use serde_json::json;

fn verdict_line(verdict: &str, reason: &str, summary: &str) -> String {
    json!({ "judge": "verdict", "verdict": verdict, "reason": reason, "summary": summary })
        .to_string()
}

#[test]
fn should_parse_each_judge_line_of_the_hook() {
    for (line, parsed) in [
        (r#"{"judge":"started"}"#, JudgeLine::Started),
        (r#"{"judge":"message"}"#, JudgeLine::Message),
        (r#"{"judge":"failed"}"#, JudgeLine::Failed),
    ] {
        assert_eq!(JudgeLine::parse(line).unwrap(), parsed, "{line}");
    }
    assert_eq!(
        JudgeLine::parse(&verdict_line("capped", "Own scratch folder", "Removes it")).unwrap(),
        JudgeLine::Verdict(GivenVerdict {
            verdict: Verdict::Capped,
            reason: "Own scratch folder".to_owned(),
            summary: "Removes it".to_owned(),
        })
    );
    for (word, verdict) in [
        ("suspicious", Verdict::Suspicious),
        ("dangerous", Verdict::Dangerous),
    ] {
        let JudgeLine::Verdict(given) = JudgeLine::parse(&verdict_line(word, "", "")).unwrap()
        else {
            panic!("{word} is no verdict");
        };
        assert_eq!(given.verdict, verdict);
    }
}

#[test]
fn should_require_a_lowercase_hex_token_only_for_a_safe_verdict() {
    assert!(JudgeLine::parse(&verdict_line("safe", "Own folder", "")).is_err());
    assert!(JudgeLine::parse(&verdict_line("approve", "", "")).is_err());
    let line = |word, token: &str| {
        json!({
            "judge": "verdict", "verdict": word, "reason": "", "summary": "",
            "safe_approval": token
        })
        .to_string()
    };
    for token in [
        "a".repeat(31),
        "a".repeat(33),
        "A".repeat(32),
        "g".repeat(32),
    ] {
        assert!(JudgeLine::parse(&line("safe", &token)).is_err());
    }
    let valid = "a".repeat(32);
    assert!(matches!(
        JudgeLine::parse(&line("safe", &valid)),
        Ok(JudgeLine::Safe { .. })
    ));
    for word in ["capped", "suspicious", "dangerous"] {
        assert!(JudgeLine::parse(&line(word, &valid)).is_err());
    }
}

#[test]
fn should_refuse_a_judge_line_of_another_form() {
    for line in [
        r#"{"judge":"started","title":"x"}"#,
        r#"{"judge":"failed","reason":"x"}"#,
        r#"{"judge":"accepted"}"#,
        r#"{"judge":"verdict","verdict":"dangerous","reason":"x"}"#,
        r#"{"judge":"verdict","verdict":"dangerous","reason":"x","summary":"y","more":1}"#,
        r#"{"judge":"verdict","verdict":"dangerous","reason":1,"summary":"y"}"#,
        r#"{"judge":1}"#,
        r#"{"judge":"started"} x"#,
    ] {
        assert!(JudgeLine::parse(line).is_err(), "{line}");
    }
}

#[test]
fn should_refuse_a_control_or_format_character_in_the_reason_and_the_summary() {
    for text in [
        "a\nb",
        "a\u{7}b",
        "a\u{202e}b",
        "a\u{200b}b",
        "a\u{feff}b",
        "\u{ad}",
    ] {
        assert!(has_format_or_control_character(text), "{text:?}");
        assert!(
            JudgeLine::parse(&verdict_line("dangerous", text, "")).is_err(),
            "{text:?}"
        );
        assert!(
            JudgeLine::parse(&verdict_line("dangerous", "", text)).is_err(),
            "{text:?}"
        );
    }
    for text in ["Removes target/", "\u{1f600} ok", "a\u{a0}b", "\u{430}"] {
        assert!(!has_format_or_control_character(text), "{text:?}");
    }
}

#[test]
fn should_take_the_longest_reason_and_summary_and_refuse_longer_ones() {
    let longest_reason = "\u{e9}".repeat(MAX_REASON_CHARS);
    let longest_summary = "\u{e9}".repeat(MAX_SUMMARY_CHARS);
    assert!(
        JudgeLine::parse(&verdict_line(
            "dangerous",
            &longest_reason,
            &longest_summary
        ))
        .is_ok()
    );
    let longer_reason = "a".repeat(MAX_REASON_CHARS + 1);
    let longer_summary = "a".repeat(MAX_SUMMARY_CHARS + 1);
    assert!(JudgeLine::parse(&verdict_line("dangerous", &longer_reason, "")).is_err());
    assert!(JudgeLine::parse(&verdict_line("dangerous", "", &longer_summary)).is_err());
}

#[test]
fn should_parse_the_title_call_lines() {
    assert_eq!(
        TitleCall::parse(r#"{"title_call":"pending"}"#).unwrap(),
        TitleCall::Pending {}
    );
    assert_eq!(
        TitleCall::parse(r#"{"title_call":"failed"}"#).unwrap(),
        TitleCall::Failed {}
    );
    assert!(TitleCall::parse(r#"{"title_call":"wanted"}"#).is_err());
    assert!(TitleCall::parse(r#"{"title_call":"pending","title":"x"}"#).is_err());
}

#[test]
fn should_tell_the_judge_lines_from_the_title_lines() {
    assert_eq!(
        HookLine::of(r#"{"judge":"started"}"#),
        HookLine::Judge(Some(JudgeLine::Started))
    );
    assert_eq!(
        HookLine::of(r#"{"judge":"started","x":1}"#),
        HookLine::Judge(None)
    );
    assert_eq!(
        HookLine::of(r#"{"judge":"x","title":"y"}"#),
        HookLine::Judge(None)
    );
    assert_eq!(
        HookLine::of(r#"{"title_call":"pending"}"#),
        HookLine::TitleCall(TitleCall::Pending {})
    );
    assert_eq!(
        HookLine::of(r#"{"title_call":"failed"}"#),
        HookLine::TitleCall(TitleCall::Failed {})
    );
    for line in [
        r#"{"title_call":"x"}"#,
        r#"{"title":"pending"}"#,
        r#"{"title":"A","risk":"ok"}"#,
        "x",
        "[1]",
    ] {
        assert_eq!(HookLine::of(line), HookLine::Other, "{line}");
    }
}

#[test]
fn should_keep_a_model_title_pending_as_a_title() {
    let update = TitleUpdate::parse(r#"{"title":"pending"}"#).unwrap();
    assert_eq!(update.title, "pending");
}

#[test]
fn should_refuse_the_new_lines_as_title_updates_as_a_service_before_the_judge_does() {
    for line in [
        r#"{"title_call":"pending"}"#,
        r#"{"title_call":"failed"}"#,
        r#"{"judge":"started"}"#,
        r#"{"judge":"failed"}"#,
    ] {
        assert!(TitleUpdate::parse(line).is_err(), "{line}");
    }
}

#[test]
fn should_write_each_line_of_the_service_in_its_form() {
    for (line, text) in [
        (ServiceLine::Accepted, r#"{"judge":"accepted"}"#),
        (ServiceLine::Go, r#"{"judge":"go"}"#),
        (ServiceLine::Skip, r#"{"judge":"skip"}"#),
        (ServiceLine::AutoAnswer, r#"{"judge":"auto_answer"}"#),
        (ServiceLine::TitleCallWanted, r#"{"title_call":"wanted"}"#),
    ] {
        assert_eq!(line.json().to_string(), text);
    }
}

#[test]
fn should_refuse_a_lone_surrogate_in_the_text_of_a_verdict() {
    let line = r#"{"judge":"verdict","verdict":"dangerous","reason":"a\ud800b","summary":""}"#;
    assert!(JudgeLine::parse(line).is_err());
    assert_eq!(HookLine::of(line), HookLine::Judge(None));
}
