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

test_next_version_and_release_with_directory_option() {
	make_crate_repository dir_crates
	expect_status 0 'crate release -C publishes 0.1.0 from outside the clone' \
		run_in_dir "$host/tmp" as_user \
		"$host_root/usr/local/bin/aegis-forgejo-client" release -C "$clone"
	expect_crate_release 'crate release -C 0.1.0' 0.1.0 \
		"v0.1.0 $release_commit"

	add_function dir_crates_user three 3
	push_change 'feat: three'
	fetch_release_tags
	expect_status 0 'next-version -C updates crate worktree from outside' \
		run_in_dir "$host/tmp" as_user \
		"$host_root/usr/local/bin/aegis-forgejo-client" next-version \
		-C "$workspace"
	expect 'next-version -C selects 0.1.1' \
		output_has "Next version: 0.1.1. Changed files in $author:"
	push_change 'chore(release): 0.1.1'
	release_commit=$(git_author rev-parse HEAD) || exit 1
	expect_status 0 'crate release -C publishes 0.1.1 from outside' \
		run_in_dir "$host/tmp" as_user \
		"$host_root/usr/local/bin/aegis-forgejo-client" release -C "$clone"
	expect_crate_release 'crate release -C 0.1.1' 0.1.0,0.1.1 \
		"v0.1.0 $(git_origin rev-parse 'v0.1.0^{commit}'),v0.1.1 $release_commit"

	add_function dir_crates_user four 4
	push_change 'fix: four'
	fetch_release_tags
	expect_status 0 'next-version -C <dir> <version> accepts an explicit version' \
		run_in_dir "$host/tmp" as_user \
		"$host_root/usr/local/bin/aegis-forgejo-client" next-version \
		-C "$workspace" 0.2.0
	expect 'next-version -C <dir> <version> selects 0.2.0' \
		output_has "Next version: 0.2.0. Changed files in $author:"
}

test_cargo_read_token_cannot_publish() {
	make_crate_repository auth_crates
	expect_status 0 'initial crate release publishes 0.1.0' \
		run_in_dir "$host/tmp" as_user \
		"$host_root/usr/local/bin/aegis-forgejo-client" release -C "$clone"
	expect 'read token reads published 0.1.0 from Cargo index' test \
		"$(published_crates auth_crates_base auth_crates_user)" = \
		'auth_crates_base 0.1.0 auth_crates_user 0.1.0'

	add_function auth_crates_base extra 9
	set_version_by_hand 0.1.0 0.1.1
	push_change 'feat: candidate 0.1.1'
	run_in_dir "$workspace" as_user env "CARGO_TARGET_DIR=$host/pack-target" \
		cargo package --locked -p auth_crates_base >/dev/null 2>&1 || exit 1
	candidate_crate=$host/pack-target/package/auth_crates_base-0.1.1.crate

	(umask 077 && printf 'Bearer %s\n' "$read_token" >"$host/read-auth") ||
		exit 1
	(umask 077 && printf 'Bearer %s\n' "$release_token" >"$host/pub-auth") ||
		exit 1

	expect_status 1 'Cargo publish with read-only token is refused' \
		python3 -I "$forgejo_resources/crate-publish.py" \
		--token-file "$host/read-auth" "$crate_index" "$crate_index" \
		"$candidate_crate"
	expect 'read-only token publish refusal reports HTTP 401 or 403' grep -qE \
		'Upload of auth_crates_base failed: HTTP 40[13]' "$command_output"
	expect 'candidate 0.1.1 remains absent from Cargo index after read-token attempt' \
		test "$(published_crates auth_crates_base)" = 'auth_crates_base 0.1.0'

	expect_status 0 'same candidate .crate publishes cleanly with write token' \
		python3 -I "$forgejo_resources/crate-publish.py" \
		--token-file "$host/pub-auth" "$crate_index" "$crate_index" \
		"$candidate_crate"
	expect 'candidate 0.1.1 is present after write-token publish' test \
		"$(published_crates auth_crates_base)" = 'auth_crates_base 0.1.0,0.1.1'
}

make_instance private
log_in_cargo
test_next_version_and_release_with_directory_option
test_cargo_read_token_cannot_publish
finish_tests
