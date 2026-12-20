#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

with_lock_busy() {
	run_in_host flock "$host_root/run/aegis-forgejo.lock" "$@"
}

test_mutating_commands_fail_when_locked() {
	make_host taken
	aegis_forgejo configure >/dev/null || exit 1
	snapshot_before=$(snapshot_host)
	: >"$host_log"
	started_at=$(date +%s)
	expect_status 1 'configure exits 1 when lock is busy' \
		with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" configure
	expect 'configure reports busy lock path' output_has \
		"lock busy: $host_root/run/aegis-forgejo.lock"
	expect_status 1 'service exits 1 when lock is busy' \
		with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" service
	expect_status 1 'remove.sh exits 1 when lock is busy' \
		with_lock_busy sh "$forgejo_resources/remove.sh"
	expect 'locked commands fail immediately without waiting' test \
		"$(($(date +%s) - started_at))" -le 3
	if [ ! -s "$host_log" ] && [ "$(snapshot_host)" = "$snapshot_before" ]; then
		pass 'locked commands invoke no subcommands and modify no files'
	else
		fail 'locked commands invoke no subcommands and modify no files'
	fi
}

test_read_only_commands_ignore_lock() {
	expect_status 0 'configure --check succeeds while lock is busy' \
		with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" configure --check
	with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" status \
		>"$command_output" 2>&1
	expect 'status runs while lock is busy' \
		output_has 'valid: lock file'
}

test_lock_released_after_command() {
	expect_status 0 'configure succeeds after lock is released' \
		aegis_forgejo configure
	expect_status 0 'back-to-back configure succeeds' \
		aegis_forgejo configure
}

test_missing_lock_file_created() {
	make_host missing
	expect_status 0 'configure succeeds when lock file does not exist yet' \
		aegis_forgejo configure
	expect 'configure creates lock file with mode 600' test \
		"$(stat -c %a "$host_root/run/aegis-forgejo.lock")" = 600

	make_host no-run-dir
	rmdir "$host_root/run" || exit 1
	expect_status 1 'configure fails when lock directory is missing' \
		aegis_forgejo configure
	expect 'configure reports lock creation failure' output_has \
		"cannot create lock $host_root/run/aegis-forgejo.lock"
	expect 'configure makes no changes when lock creation fails' test ! -e \
		"$host_root/etc/aegis-forgejo"
}

test_mutating_commands_fail_when_locked
test_read_only_commands_ignore_lock
test_lock_released_after_command
test_missing_lock_file_created
finish_tests
