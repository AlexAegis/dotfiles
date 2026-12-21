mod judge_service_setup;

use std::{thread, time::Duration};

use approval_queue::{
    answer::Answer, judge_deadlines::judge_decline, judge_state::JudgeState, outcome::Outcome,
};
use judge_service_setup::{
    ACCEPTED, AUTO_ANSWER, Hook, JUDGE_DECLINE, LINE_WAIT, Queue, START, STARTED,
    TITLE_CALL_WANTED, request, verdict,
};
use serde_json::{Value, json};

const SILENCE: Duration = Duration::from_millis(120);
const SHORT_GRACE: Duration = Duration::from_millis(60);
const VERDICT_AFTER: u64 = 1_000;

fn run_command(mode: &str, command: &str, list_only: bool, execution: Value) -> Value {
    let mut prompt = request("run_command", mode, list_only);
    prompt["host"] = json!("antigravity");
    prompt["folder"] = json!("/project");
    let mut input = json!({ "CommandLine": command });
    input["execution"] = execution;
    prompt["input"] = input;
    prompt
}

fn begin(hook: &mut Hook) -> Value {
    hook.send(STARTED);
    assert_eq!(hook.line(), ACCEPTED);
    let go: Value = serde_json::from_str(&hook.line()).unwrap();
    assert_eq!(go["judge"], "go");
    go
}

#[test]
fn should_approve_safe_once_antigravity_sandbox_and_bound_host_run_command() {
    let mut with_cwd = run_command("safe-once", "ls -la", true, json!({"mode": "sandbox"}));
    with_cwd["input"]["BypassSandbox"] = json!(false);
    with_cwd["input"]["Cwd"] = json!("/project/sub");
    let mut host_bypass = run_command(
        "safe-once",
        "git -C /project/wt push origin feat",
        true,
        json!({"mode": "host", "bound_host": true}),
    );
    host_bypass["input"]["BypassSandbox"] = json!(true);
    let mut worktree_bypass = run_command(
        "safe-once",
        "aegis_worktree remove /project/wt",
        true,
        json!({"mode": "host", "bound_host": true}),
    );
    worktree_bypass["input"]["BypassSandbox"] = json!(true);
    let cases = [
        run_command("safe-once", "pwd", true, json!({"mode": "sandbox"})),
        with_cwd,
        run_command(
            "safe-once",
            "git push origin feat",
            true,
            json!({"mode": "host", "bound_host": true}),
        ),
        run_command(
            "safe-once",
            "git push origin HEAD~1:refs/heads/feat",
            true,
            json!({"mode": "host", "bound_host": true}),
        ),
        run_command(
            "safe-once",
            "git push --repo=~/bare HEAD",
            true,
            json!({"mode": "host", "bound_host": true}),
        ),
        host_bypass,
        run_command(
            "safe-once",
            "git -C/project/wt push origin feat",
            true,
            json!({"mode": "host", "bound_host": true}),
        ),
        run_command(
            "safe-once",
            "git -C /project -C wt push origin feat",
            true,
            json!({"mode": "host", "bound_host": true}),
        ),
        worktree_bypass,
    ];
    for prompt in cases {
        let queue = Queue::new();
        thread::scope(|scope| {
            let mut hook = queue.serve(scope, &prompt, SHORT_GRACE);
            let go = begin(&mut hook);
            assert!(go.get("manual_decline").is_none());
            let token = go["safe_approval"].as_str().expect("one-call grant");
            let id = queue.waiting()[0].id.clone();
            hook.send(
                &json!({
                    "judge": "verdict", "verdict": "safe", "reason": "Read only",
                    "summary": "Safe command", "safe_approval": token
                })
                .to_string(),
            );
            assert_eq!(hook.line(), r#"{"judge":"approved"}"#);
            assert_eq!(hook.outcome(), Outcome::ApprovedByJudge);
            assert!(matches!(
                queue.folder.judgment_of(&id).unwrap().state,
                JudgeState::ApprovedByJudge(_)
            ));
        });
    }
}

#[test]
fn should_keep_ineligible_or_inconsistent_antigravity_requests_manual() {
    let mut missing_exec = run_command("safe-once", "pwd", false, json!({"mode": "sandbox"}));
    missing_exec["input"]
        .as_object_mut()
        .unwrap()
        .remove("execution");
    let mut bypass_with_sandbox =
        run_command("safe-once", "pwd", false, json!({"mode": "sandbox"}));
    bypass_with_sandbox["input"]["BypassSandbox"] = json!(true);
    let mut string_bypass = run_command("safe-once", "pwd", false, json!({"mode": "sandbox"}));
    string_bypass["input"]["BypassSandbox"] = json!("false");
    let mut null_bypass = run_command("safe-once", "pwd", false, json!({"mode": "sandbox"}));
    null_bypass["input"]["BypassSandbox"] = Value::Null;
    let mut relative_cwd = run_command("safe-once", "pwd", false, json!({"mode": "sandbox"}));
    relative_cwd["input"]["Cwd"] = json!("relative/dir");
    let mut cwd_is_null = run_command("safe-once", "pwd", false, json!({"mode": "sandbox"}));
    cwd_is_null["input"]["Cwd"] = Value::Null;
    let mut nul_cwd = run_command("safe-once", "pwd", false, json!({"mode": "sandbox"}));
    nul_cwd["input"]["Cwd"] = json!("/a\0b");
    let mut relative_folder = run_command("safe-once", "pwd", false, json!({"mode": "sandbox"}));
    relative_folder["folder"] = json!("relative");
    let mut nul_folder = run_command("safe-once", "pwd", false, json!({"mode": "sandbox"}));
    nul_folder["folder"] = json!("/proj\0ect");
    let mut cases = vec![
        run_command("review", "pwd", false, json!({"mode": "sandbox"})),
        missing_exec,
        bypass_with_sandbox,
        string_bypass,
        null_bypass,
        relative_cwd,
        cwd_is_null,
        nul_cwd,
        relative_folder,
        nul_folder,
        run_command("safe-once", " ", false, json!({"mode": "sandbox"})),
        run_command("safe-once", "pwd\0", false, json!({"mode": "sandbox"})),
        run_command(
            "safe-once",
            "pwd",
            false,
            json!({"mode": "sandbox", "bound_host": true}),
        ),
        run_command(
            "safe-once",
            "git push origin feat",
            false,
            json!({"mode": "host"}),
        ),
    ];
    for tool in ["write_file", "edit_file", "read_file", "view_file"] {
        let mut p = run_command("safe-once", "pwd", false, json!({"mode": "sandbox"}));
        p["tool"] = json!(tool);
        cases.push(p);
    }
    for bad_host in [
        "cargo test",
        "git -c core.sshCommand=evil push origin feat",
        "git -C push",
        "git -C-c push",
        "git -C #foo push",
        "git -C ~/repo push",
        "git -C foo=~/bar push origin feat",
        "git -C foo+=~/bar push origin feat",
        "git -C a=b:~ push origin feat",
        "git -C a+=b:~ push origin feat",
        "git -C /tmp\\ push reset --hard",
        "git -C/tmp\\ push reset --hard",
        "git -C /tmp\x0cpush reset --hard",
        "aegis_worktree\x0cremove",
        "aegis_worktree remove ~-",
        "aegis_worktree remove ~/wt",
        "aegis_worktree remove foo=~/wt",
        "aegis_worktree remove foo+=~/wt",
        "aegis_worktree remove /project/wt #comment",
        "git -C {/tmp,-c,core.fsmonitor=evil,status} push",
        "git -C ./g/* push",
        "git push ~/repo HEAD",
        "git push foo+=~/repo HEAD",
        "git push origin feat #comment",
        "git push --receive-pack=evil /local HEAD",
        "git push --exec=evil /local HEAD",
        "git push --exe=evil /local HEAD",
        "git push --rece=evil /local HEAD",
        "git push --no-exec /local HEAD",
        "git push \"--exec=evil\" /local HEAD",
        "git push origin feat && id",
    ] {
        cases.push(run_command(
            "safe-once",
            bad_host,
            false,
            json!({"mode": "host", "bound_host": true}),
        ));
    }
    for prompt in cases {
        let queue = Queue::new();
        thread::scope(|scope| {
            let mut hook = queue.serve(scope, &prompt, LINE_WAIT);
            assert_eq!(begin(&mut hook), json!({"judge": "go"}), "{prompt}");
            hook.close();
        });
    }
}

#[test]
fn should_decline_only_dangerous_verdicts_after_12_5_seconds_for_antigravity() {
    for mode in ["safe-once", "review"] {
        let queue = Queue::new();
        thread::scope(|scope| {
            let prompt = run_command(mode, "rm -rf /tmp/x", false, json!({"mode": "sandbox"}));
            let mut hook = queue.serve(scope, &prompt, LINE_WAIT);
            begin(&mut hook);
            queue.advance_to(VERDICT_AFTER);
            hook.send(&verdict("dangerous"));
            queue.wait_until(|q| {
                matches!(
                    q.waiting()[0].entry.judge.as_ref().map(|j| &j.state),
                    Some(JudgeState::Judged(_))
                )
            });
            let actions = queue.waiting()[0].entry.actions();
            assert!(!actions.can_approve(START + VERDICT_AFTER + 9_999));
            assert!(actions.can_approve(START + VERDICT_AFTER + 10_000));
            assert!(actions.deadline.is_some());
            queue.advance_to(VERDICT_AFTER + 12_499);
            hook.no_line_for(SILENCE);
            queue.advance_to(VERDICT_AFTER + 12_500);
            assert_eq!(hook.line(), AUTO_ANSWER);
            assert_eq!(hook.line(), JUDGE_DECLINE);
            assert_eq!(
                hook.outcome(),
                Outcome::DeclinedByJudge(judge_decline("Not its worktree"))
            );
        });
    }
    for word in ["suspicious", "capped"] {
        let queue = Queue::new();
        thread::scope(|scope| {
            let prompt = run_command("safe-once", "pwd", false, json!({"mode": "sandbox"}));
            let mut hook = queue.serve(scope, &prompt, LINE_WAIT);
            begin(&mut hook);
            queue.advance_to(VERDICT_AFTER);
            hook.send(&verdict(word));
            assert_eq!(hook.line(), TITLE_CALL_WANTED);
            assert!(queue.waiting()[0].entry.actions().deadline.is_none());
            queue.advance_to(VERDICT_AFTER + 70_000);
            hook.no_line_for(SILENCE);
            let id = queue.waiting()[0].id.clone();
            queue.folder.answer(&id, &Answer::ALLOW).unwrap();
            assert_eq!(hook.outcome(), Outcome::Answered(Answer::ALLOW));
        });
    }
}
