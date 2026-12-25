#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-binary-helpers.sh
. "$(dirname -- "$0")/forgejo-binary-helpers.sh"
# shellcheck source=forgejo-release-helpers.sh
. "$(dirname -- "$0")/forgejo-release-helpers.sh"
# shellcheck source=forgejo-release-account-helpers.sh
. "$(dirname -- "$0")/forgejo-release-account-helpers.sh"
# shellcheck source=forgejo-crate-helpers.sh
. "$(dirname -- "$0")/forgejo-crate-helpers.sh"
# shellcheck source=forgejo-release-instance-helpers.sh
. "$(dirname -- "$0")/forgejo-release-instance-helpers.sh"

test_versions_that_the_tool_selects() {
	make_crate_repository selects
	expect_status 0 'the first version of a manifest is released' release
	expect_status 1 'next-version without a change is refused' next_version
	expect 'next-version without a change: reason' \
		output_has '0.1.0 is not above the current version 0.1.0'
	printf 'text\n' >"$author/notes.md"
	push_change 'docs: notes'
	expect_status 1 'next-version for a file outside the crates is refused' \
		next_version
	write_crate selects_new ''
	lock_crates
	push_change 'feat: new crate'
	expect_status 1 'next-version for a new crate alone is refused' next_version
	expect 'next-version for a new crate: reason' \
		output_has 'name the next version yourself'
	expect 'a refused next-version changes nothing' test \
		-z "$(git_author status --short)"
	push_crate_release 0.1.1
	expect_status 0 'the version for the new crate is released' release
	expect 'the new crate is in the registry' test \
		"$(published_crates selects_base selects_new)" = \
		'selects_base 0.1.0,0.1.1 selects_new 0.1.1'

	printf '\npub(crate) fn unused() {}\n' \
		>>"$workspace/crates/selects_new/src/lib.rs"
	push_change 'fix: smaller'
	for other_tag in v0.1.2-rc.1 v0.1.2_backup v0.1.1.1 nightly; do
		tag_release "$other_tag"
	done
	push_crate_release
	expect 'a fix raises the patch number, also after a tag of no release' \
		output_has 'Next version: 0.1.2.'
	add_function selects_new other 1
	push_change 'feat: other function'
	push_crate_release
	expect_status 0 'the version with the other function is released' release
	write_crate selects_new ''
	push_change 'fix: remove the other function'
	push_crate_release
	expect 'a removed function raises the breaking number' \
		output_has 'Next version: 0.2.0.'
	expect_status 0 'the breaking version is released' release
}

commit_on_branch() {
	git_author checkout -q -b "$1" "$2" || exit 1
	printf '//! %s\n' "$1" >"$workspace/crates/merged_user/src/$1.rs"
	git_author add -A || exit 1
	git_author commit -q -m "fix: $1" || exit 1
	git_author checkout -q main || exit 1
}

release_from_a_branch() {
	git_author checkout -q -b "release-$1" || exit 1
	printf '//! %s\n' "$1" >"$workspace/crates/merged_user/src/release.rs"
	git_author add -A || exit 1
	git_author commit -q -m "fix: change for $1" || exit 1
	expect_status 0 "next-version on the branch for $1 succeeds" next_version
	expect "next-version on the branch for $1 counts from the last release" \
		output_has "Next version: $1."
	git_author commit -q -a -m "chore(release): $1" || exit 1
	git_author checkout -q main || exit 1
	git_author merge -q --no-ff --no-commit "release-$1" 2>/dev/null || exit 1
	printf '//! merge of %s\n' "$1" \
		>"$workspace/crates/merged_user/src/merge.rs"
	push_change "Merge of $1 with a change of its own"
	expect_status 0 "the merged release commit of $1 is released" release
}

test_merged_branches() {
	make_crate_repository merged
	expect_status 0 'the release before the branches succeeds' release
	commit_on_branch older HEAD
	add_function merged_user three 3
	push_change 'feat!: three'
	push_crate_release
	expect_status 0 'the breaking change before the merges is released' release
	commit_on_branch later HEAD
	git_author merge -q --no-ff --no-edit later || exit 1
	push_crate_release
	expect 'a merged branch from the last release is compared' \
		output_has 'Next version: 0.2.1.'
	expect_status 0 'the version of a merged branch is released' release
	release_from_a_branch 0.2.2
	release_from_a_branch 0.2.3

	git_author merge -q --no-ff --no-edit older || exit 1
	push_change 'docs: after the merge'
	expect_status 1 'next-version after the merge of an older branch is refused' \
		next_version
	expect 'an older branch: note' output_has 'Not compared with v0.2.3'
	expect 'an older branch: reason' \
		output_has 'crates that were not compared'
	push_crate_release 0.2.4
	expect_status 0 'the named version after the merge is released' release
	expect 'the release of an older branch: note' \
		output_has 'Not compared with v0.2.3'
	add_function merged_user four 4
	push_change 'feat!: four'
	push_crate_release
	expect 'the release after an older branch is compared again' \
		output_has 'Next version: 0.3.0.'
}

test_partial_clone_of_crates() {
	make_crate_repository partial
	expect_status 0 'the release before the partial clone succeeds' release
	printf 'pub fn two() -> u16 {\n\t2\n}\n' \
		>"$workspace/crates/partial_user/src/lib.rs"
	push_change 'feat!: another result of two'
	add_function partial_user four 4
	printf '\n[package.metadata]\ntext = "text"\n' \
		>>"$workspace/crates/partial_user/Cargo.toml"
	push_change 'fix: four'
	push_crate_release 0.1.1
	git_origin config uploadpack.allowFilter true || exit 1
	rm -rf -- "${clone:?}"
	as_user git clone -q --filter=blob:none --no-checkout \
		git@github.com:octo/partial.git "$clone" || exit 1
	expect_refused_crates 'a low version in a partial clone' \
		'version 0.1.1 is lower than 0.2.0'
}

test_single_crate() {
	start_repository lone
	workspace=$author
	printf 'text\n' >"$author/readme.md"
	push_change 'docs: readme'
	tag_release v0.0.1
	mkdir -p "$author/src" || exit 1
	printf '%s\n' '[package]' 'name = "lone"' 'version = "0.1.0"' \
		'edition = "2024"' 'publish = ["private"]' >"$author/Cargo.toml"
	printf 'pub fn one() {}\n' >"$author/src/lib.rs"
	printf 'target/\n' >"$author/.gitignore"
	write_registry_config "$author"
	lock_crates
	push_change 'feat: start'
	clone_repository
	printf 'pub fn one() -> u8 {\n\t1\n}\n' >"$author/src/lib.rs"
	push_change 'feat!: one returns a number'
	push_crate_release 0.2.0
	expect_status 0 'a single crate is released' release
	printf '\npub fn two() {}\n' >>"$author/src/lib.rs"
	push_change 'feat: two'
	push_crate_release
	set_stub check-status 1
	expect_status 1 'a failed check of a single crate is refused' release
	set_stub check-status 0
	printf '\npub fn three() {}\n' >>"$author/src/lib.rs"
	push_change 'fix: three'
	push_crate_release
	expect 'the repair of a single crate ignores the changes before its last tag' \
		output_has 'Next version: 0.2.2.'
	expect_status 0 'the repaired version of a single crate is released' release
	expect 'the released versions of a single crate' test \
		"$(published_crates lone)" = 'lone 0.2.0,0.2.2'
}

make_instance private
log_in_cargo
test_versions_that_the_tool_selects
test_merged_branches
test_single_crate
test_partial_clone_of_crates
finish_tests
