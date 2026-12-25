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

test_repair() {
	make_crate_repository repair
	expect_status 0 'the release before the repairs succeeds' release
	first_tag=$(origin_tags)
	add_function repair_user four 4
	push_change 'feat!: four'
	push_crate_release 0.1.1
	expect 'the changelog has the named version' grep -qF '## [0.1.1]' \
		"$workspace/crates/repair_user/CHANGELOG.md"
	expect 'the changelog has the change' grep -qF '[**breaking**] four' \
		"$workspace/crates/repair_user/CHANGELOG.md"
	expect_refused_crates 'a version below the breaking change' \
		'version 0.1.1 is lower than 0.2.0'
	add_function repair_user five 5
	push_change 'fix: five'
	push_crate_release
	expect 'the repair of a refused version counts the breaking change' \
		output_has 'Next version: 0.2.0.'
	set_stub check-status 1
	expect_refused_crates 'a failed check of crates' \
		"aegis-full-check commit $release_commit: status 1"
	set_stub check-status 0
	printf 'script\n' >"$author/script"
	push_change 'fix: script outside the crates'
	push_crate_release
	expect 'the repair outside the crates raises the version' \
		output_has 'Next version: 0.3.0.'
	expect_status 0 'the repaired version is released' release
	expect_crate_release 'repaired version' 0.1.0,0.3.0 \
		"$first_tag,v0.3.0 $release_commit"
}

test_stopped_upload() {
	add_function repair_base six 6
	push_change 'feat: six'
	push_crate_release
	set_stub push-status 1
	expect_status 1 'a release of crates that cannot push its tag fails' release
	set_stub push-status 0
	checksum_before=$(crate_checksum repair_user 0.3.1)
	expect_api 'the account deletes one of the crates' 204 \
		publish DELETE "$(crate_url repair_user 0.3.1)"
	expect_status 0 'the repeated release uploads the missing crate' release
	expect 'the missing crate has the same bytes' test \
		"$(crate_checksum repair_user 0.3.1)" = "$checksum_before"
	expect 'both crates of the stopped release are there' test \
		"$(published_crates repair_base repair_user)" = \
		'repair_base 0.1.0,0.3.0,0.3.1 repair_user 0.1.0,0.3.0,0.3.1'
	expect_api 'the account deletes a released crate' 204 \
		publish DELETE "$(crate_url repair_user 0.3.1)"
	push_change 'docs: after the deletion'
	expect_refused_crates 'a deleted crate' \
		'the registry does not have repair_user 0.3.1. Release the next version'
}

test_failed_first_release() {
	make_crate_repository start
	set_stub check-status 1
	expect_refused_crates 'a failed check of the first release' \
		"aegis-full-check commit $release_commit: status 1"
	set_stub check-status 0
	add_function start_base two 2
	push_change 'fix: two'
	expect_status 1 'next-version before the first tag is refused' next_version
	expect 'before the first tag: reason' \
		output_has 'For the first release'
	set_version_by_hand 0.1.0 0.5.0
	push_change 'chore: mistaken version'
	set_version_by_hand 0.5.0 0.1.1
	push_change 'chore(release): 0.1.1'
	release_commit=$(git_author rev-parse HEAD) || exit 1
	expect_status 0 'the version below an unreleased one is released' release
	expect_crate_release 'named version' 0.1.1 "v0.1.1 $release_commit"
	push_crate_release 0.1.2
	expect_status 0 'the release that loses its tag succeeds' release
	git_origin update-ref -d refs/tags/v0.1.2 || exit 1
	add_function start_base three 3
	git_author commit -q -a --amend -m 'chore(release): other files' || exit 1
	git_author push -q origin HEAD:refs/heads/other || exit 1
	git_origin update-ref refs/heads/main refs/heads/other || exit 1
	expect_refused_crates 'a version with other bytes in the registry' \
		'the registry has other bytes for start_base 0.1.2. Release the next version'
	set_version_by_hand 0.1.2 0.2.0-beta.1
	push_change 'chore(release): prerelease by hand'
	expect_refused_crates 'a prerelease of crates' \
		'no prereleases of crates: 0.2.0-beta.1'
}

test_old_lockfile() {
	make_crate_repository locked
	git_author rm -q --cached Cargo.lock || exit 1
	printf 'Cargo.lock\n' >>"$author/.gitignore"
	push_change 'chore: ignore the lockfile'
	expect_status 1 'next-version without a committed lockfile is refused' \
		next_version 0.1.1
	expect 'no committed lockfile: reason' output_has \
		'no Cargo.lock in the commit. Commit it, also when .gitignore names it'
	set_version_by_hand 0.1.0 0.1.4
	push_change 'chore(release): 0.1.4 without a lockfile'
	expect_refused_crates 'a release commit without a lockfile' \
		'no Cargo.lock in the commit'
	rm -- "$workspace/Cargo.lock" || exit 1
	git_author revert --no-edit HEAD HEAD~1 >/dev/null || exit 1
	sed -i 's/version = "0\.1\.0"/version = "0.1.5"/' \
		"$workspace/Cargo.toml" || exit 1
	push_change 'chore(release): 0.1.5 without its lockfile'
	expect_refused_crates 'a lockfile with older versions' \
		'--locked was passed'
	push_crate_release 0.1.6
	expect_status 0 'the next version repairs the lockfile' release
	expect_crate_release 'repaired lockfile' 0.1.6 "v0.1.6 $release_commit"
}

make_instance private
log_in_cargo
test_repair
test_stopped_upload
test_failed_first_release
test_old_lockfile
finish_tests
