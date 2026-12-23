#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-mirror-helpers.sh
. "$(dirname -- "$0")/forgejo-mirror-helpers.sh"

two_days=172800

test_migrates_in_parallel() {
	make_mirror_host parallel
	for repository in one two three four five six; do
		add_github_repository "$repository" "$two_days" "$repository"
	done
	set_stub parallel-migrations 4
	expect_status 0 'mirror sync creates six mirrors' run_mirror_sync
	expect 'mirror sync runs four migrations at a time' test \
		"$(sort -n "$host/stubs/started-migrations-counts" | tail -n 1)" -eq 4
	expect 'parallel migrations create each mirror once' test \
		"$(jq -r .repo_name "$host/stubs/migrate-bodies" | LC_ALL=C sort |
			tr '\n' ' ')" = 'five four one six three two '
	expect 'parallel migrations number each repository once' test \
		"$(sed -n 's|^Mirroring \([0-9]*\)/6: .*|\1|p' "$command_output" | sort |
			tr '\n' ' ')" = '1 2 3 4 5 6 '
	expect 'parallel migrations leave no temporary file' no_temporary_files

	for failing in one two three four; do
		make_mirror_host "parallel-fault-$failing"
		for repository in one two three four; do
			add_github_repository "$repository" "$two_days" "$repository"
		done
		set_stub parallel-migrations 4
		set_stub "migrate-code-$failing" 504
		set_stub migrate-lists-failed 1
		expect_status 1 "failed parallel migration of $failing causes exit 1" \
			run_mirror_sync
		expect "failed parallel migration of $failing does not stop the others" \
			test "$(grep -c '^Created mirror: ' "$command_output")" -eq 3
	done
}

test_migration_progress() {
	make_mirror_host progress
	add_github_repository widget "$two_days" aaa1
	set_stub migrate-seconds 1.2
	set_stub migrate-output-file "$command_output"
	expect_status 0 'mirror sync creates a slow mirror' run_mirror_sync
	expect 'migration is announced before it runs' grep -qxF \
		'Mirroring 1/1: widget' "$host/stubs/output-at-migration"
	expect 'mirror sync prints the time of a migration' grep -qE \
		'^Created mirror: mirrors/widget [(][1-9][0-9]*s[)]$' "$command_output"

	make_mirror_host failed-progress
	add_github_repository widget "$two_days" aaa1
	set_stub migrate-seconds 1.2
	set_stub migrate-code-widget 422
	expect_status 1 'slow migration that fails causes exit 1' run_mirror_sync
	expect 'mirror sync prints the time of a failed migration' grep -qE \
		'cannot mirror widget after [1-9][0-9]*s [(]HTTP 422[)]: failed$' \
		"$command_output"
}

test_parallel_failures_keep_their_messages() {
	make_mirror_host parallel-messages
	set_stub parallel-migrations 4
	for repository in one two three four; do
		add_github_repository "$repository" "$two_days" "$repository"
		set_stub "migrate-code-$repository" 422
		set_stub "migrate-error-$repository" \
			"{\"message\":\"reason of $repository\"}"
	done
	expect_status 1 'four failed parallel migrations cause exit 1' \
		run_mirror_sync
	for repository in one two three four; do
		expect "failed parallel migration of $repository prints its own message" \
			grep -qE "cannot mirror $repository after [0-9]+s [(]HTTP 422[)]: reason of $repository\$" \
			"$command_output"
	done
}

test_migrates_in_parallel
test_migration_progress
test_parallel_failures_keep_their_messages
finish_tests
