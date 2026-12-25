#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-release-files-helpers.sh
. "$(dirname -- "$0")/forgejo-release-files-helpers.sh"

tag_project() {
	run_isolated_git -C "$project" tag "$@" || exit 1
}

commit_text() {
	printf '%s\n' "$1" >"$project/$1"
	commit_project
}

start_branch() {
	run_isolated_git -C "$project" checkout -q "$@" || exit 1
}

merge_into_main() {
	run_isolated_git -C "$project" checkout -q main || exit 1
	run_isolated_git -C "$project" merge -q --no-ff --no-edit "$@" \
		>/dev/null || exit 1
	project_commit=$(run_isolated_git -C "$project" rev-parse HEAD) || exit 1
}

expect_last_tag() {
	expect_status 0 "$1 is read" release_files last-release-tag "$project_commit"
	expect "$1: tag and commit" test "$(tr '\t' ' ' <"$command_output")" = "$2"
}

compare_with() {
	expect_status 0 "$2: comparison" release_files comparable-crates "$1" \
		"$project_commit" private
	expect "$2: versions, folder, manifest and merges" test \
		"$(tr '\t' ' ' <"$command_output" | paste -sd ,)" = "$3"
}

expect_comparison() {
	last_commit=$project_commit
	commit_project
	compare_with "$last_commit" "$1" "$2"
}

test_last_release_tag() {
	start_project
	commit_text start
	expect_last_tag 'a history without a tag' ''
	for other_tag in 0.9.0 v0.9 v0.9.0-rc.1 v0.9.0_backup v0.9.0.1 v0.9.0rc1 \
		v0.9.0+local v00.9.0 version nightly; do
		tag_project "$other_tag"
	done
	expect_last_tag 'a history without a release tag' ''
	tag_project v0.9.0
	tag_project v0.10.0
	expect_last_tag 'two release tags on one commit' "v0.10.0 $project_commit"
	commit_text second
	tag_project -a -m text v0.2.0
	expect_last_tag 'a lower release tag after higher ones' \
		"v0.2.0 $project_commit"
	last_commit=$project_commit
	commit_text third
	branch_commit=$project_commit
	commit_text fourth
	tag_project v0.11.0
	main_commit=$project_commit
	project_commit=$branch_commit
	expect_last_tag 'a release tag after the commit' "v0.2.0 $last_commit"
	start_branch -b side "$branch_commit"
	commit_text side
	tag_project v0.9.1
	merge_into_main side
	run_isolated_git -C "$project" config column.ui always || exit 1
	expect_last_tag 'release tags on two merged branches' \
		"v0.11.0 $main_commit"
	expect_status 1 'the tags of an unreadable commit are refused' \
		release_files last-release-tag "$(printf '%040d' 1)"
}

test_comparable_crates() {
	start_project
	commit_text start
	write_workspace '' 0.1.0
	write_member crates/one
	expect_comparison 'a last release without crates' ''
	write_workspace '' 0.1.1
	write_member crates/two
	expect_comparison 'a new crate' '0.1.0 0.1.1 . crates/one/Cargo.toml'
	rm -r -- "$project/crates/two" || exit 1
	expect_comparison 'a removed crate' '0.1.1 0.1.1 . crates/one/Cargo.toml'
	mv -- "$project/crates/one" "$project/crates/moved" || exit 1
	expect_comparison 'a crate that moved' ''
	write_member crates/two
	sed -i 's/^version.*/version = "0.0.5"/' "$project/crates/two/Cargo.toml"
	expect_comparison 'a commit with two versions' ''
	printf '[package\npublish = ["private"]\n' |
		write_manifest crates/two/Cargo.toml
	expect_comparison 'a commit with a broken manifest' ''
	write_member crates/two
	expect_comparison 'a last release with a broken manifest' ''
	write_workspace crates/two/nested/ 0.1.1
	write_member crates/two/nested/three
	expect_comparison 'a commit with two workspaces' ''
	rm -r -- "$project/crates/two" || exit 1
	expect_comparison 'a last release with two workspaces' ''
	write_member 'crates/t	wo'
	expect_comparison 'a folder with a tab in its name' ''

	start_project
	write_manifest kernel/Cargo.toml <<'EOF'
[package]
name = "kernel"
version = "0.1.0"
publish = ["private"]
EOF
	commit_project
	printf 'text\n' >"$project/readme.md"
	expect_comparison 'a crate in a subfolder' \
		'0.1.0 0.1.0 kernel kernel/Cargo.toml'
	write_workspace '' 0.1.0
	write_member kernel
	expect_comparison 'a crate that joined a workspace' ''
	expect_status 1 'the crates of an unreadable commit are refused' \
		release_files comparable-crates "$(printf '%040d' 1)" \
		"$project_commit" private
}

start_history() {
	start_project
	write_workspace '' 0.1.0
	write_member crates/one
	commit_project
	older_commit=$project_commit
	compared='0.1.0 0.1.0 . crates/one/Cargo.toml'
}

test_merged_release_commits() {
	start_history
	start_branch -b release
	commit_text release
	last_commit=$project_commit
	compare_with "$last_commit" 'a release without later commits' "$compared"
	merge_into_main release
	release_merge="$project_commit $last_commit"
	compare_with "$last_commit" 'a release commit on a merged branch' \
		"$compared,$release_merge"
	start_branch -b later
	commit_text later
	compare_with "$last_commit" 'a branch after this merge' \
		"$compared,$release_merge"
	merge_into_main later
	compare_with "$last_commit" 'a merged branch after this merge' \
		"$compared,$release_merge"

	start_history
	start_branch -b first
	commit_text first
	start_branch -b second
	commit_text second
	last_commit=$project_commit
	merge_into_main first
	merge_into_main second
	compare_with "$last_commit" 'a release commit on top of a merged branch' \
		"$compared,$project_commit $last_commit"

	start_branch -b third "$last_commit"
	commit_text third
	third_commit=$project_commit
	start_branch -b fourth "$last_commit"
	commit_text fourth
	fourth_commit=$project_commit
	start_branch -B main "$older_commit"
	merge_into_main third fourth
	compare_with "$last_commit" 'a merge of two branches after the release' \
		"$compared,$project_commit $third_commit $fourth_commit"
}

test_branches_from_before_the_release() {
	start_history
	commit_text release
	last_commit=$project_commit
	start_branch -b older "$older_commit"
	commit_text older
	merge_into_main older
	compare_with "$last_commit" 'a branch from before the last release' ''
	last_commit=$project_commit
	compare_with "$last_commit" 'a release after the merge of this branch' \
		"$compared"
	start_branch --orphan other
	commit_text other
	merge_into_main --allow-unrelated-histories other
	compare_with "$last_commit" 'a branch with a first commit of its own' ''
}

test_last_release_tag
test_comparable_crates
test_merged_release_commits
test_branches_from_before_the_release
finish_tests
