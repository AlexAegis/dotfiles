use github_runner::{
    config::RepoKey,
    job_page::{actions_url, display_name, job_url},
    slot::state::RunningJob,
};

#[test]
fn should_replace_each_character_outside_printable_ascii_with_a_question_mark() {
    let cases = [
        ('\u{0}', "C0 NUL"),
        ('\u{1b}', "C0 ESC"),
        ('\t', "C0 tab"),
        ('\u{7f}', "DEL"),
        ('\u{85}', "C1 NEL"),
        ('\u{9b}', "C1 CSI"),
        ('\u{202e}', "right-to-left override"),
        ('\u{200b}', "zero width space"),
        ('\u{2028}', "line separator"),
        ('\u{e0041}', "tag latin capital letter A"),
        ('\u{fe0f}', "variation selector 16"),
        ('\u{3164}', "hangul filler"),
        ('\u{ffa0}', "halfwidth hangul filler"),
        ('\u{345}', "combining greek ypogegrammeni"),
        ('\u{5b0}', "hebrew point sheva"),
        ('\u{1f680}', "rocket emoji"),
    ];
    for (character, label) in cases {
        assert_eq!(
            display_name(&format!("build{character}linux")),
            "build?linux",
            "{label}"
        );
    }
}

#[test]
fn should_replace_a_run_of_other_characters_with_one_question_mark() {
    assert_eq!(
        display_name("test\u{202e}\u{200b}\u{1f680}\u{fe0f}\u{1b}[31m"),
        "test?[31m"
    );
    assert_eq!(display_name("a\u{1f680} \u{1f680}b"), "a? ?b");
    assert_eq!(display_name("why?\u{1f680}"), "why??");
}

#[test]
fn should_keep_printable_ascii_and_collapse_and_trim_spaces() {
    assert_eq!(
        display_name("  build (ubuntu-latest, 1.2)   / test #3  "),
        "build (ubuntu-latest, 1.2) / test #3"
    );
    assert_eq!(display_name("Tests f\u{fc}r Linux"), "Tests f?r Linux");
}

#[test]
fn should_cut_the_name_at_80_characters() {
    let long = "x".repeat(81);
    assert_eq!(display_name(&long), "x".repeat(80));
    assert_eq!(display_name(&"y".repeat(80)), "y".repeat(80));
    assert_eq!(
        display_name(&format!("{} yz", "x".repeat(79))),
        "x".repeat(79)
    );
}

#[test]
fn should_return_an_empty_name_for_an_empty_or_blank_input() {
    assert_eq!(display_name(""), "");
    assert_eq!(display_name("   "), "");
}

fn repo() -> RepoKey {
    RepoKey::parse("example-owner/example-repo").unwrap()
}

#[test]
fn should_link_the_page_of_a_job_of_a_known_run() {
    let job = RunningJob {
        job_id: 222,
        run_id: Some(111),
        name: "Check".to_owned(),
    };
    assert_eq!(
        job_url(&repo(), &job).as_str(),
        "https://github.com/example-owner/example-repo/actions/runs/111/job/222"
    );
}

#[test]
fn should_link_the_actions_page_for_a_job_of_an_unknown_run() {
    let job = RunningJob {
        job_id: 222,
        run_id: None,
        name: "Check".to_owned(),
    };
    assert_eq!(job_url(&repo(), &job), actions_url(&repo()));
    assert_eq!(
        actions_url(&repo()).as_str(),
        "https://github.com/example-owner/example-repo/actions"
    );
}
