#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

with_taken_lock() {
	run_in_host flock "$host_root/run/aegis-forgejo.lock" "$@"
}

test_commands_that_change_state_refuse_a_taken_lock() {
	make_host taken
	aegis_forgejo configure >/dev/null || exit 1
	snapshot_before=$(snapshot_host)
	: >"$host_log"
	started_at=$(date +%s)
	expect_status 1 'configure exits with 1 while another command has the lock' \
		with_taken_lock "$host_root/usr/local/bin/aegis-forgejo" configure
	expect 'configure names the lock' output_has \
		"another command holds lock $host_root/run/aegis-forgejo.lock"
	expect_status 1 'service exits with 1 while another command has the lock' \
		with_taken_lock "$host_root/usr/local/bin/aegis-forgejo" service
	expect_status 1 'remove.sh exits with 1 while another command has the lock' \
		with_taken_lock sh "$forgejo_resources/remove.sh"
	expect 'a refused command does not wait for the lock' test \
		"$(($(date +%s) - started_at))" -le 3
	if [ ! -s "$host_log" ] && [ "$(snapshot_host)" = "$snapshot_before" ]; then
		pass 'a refused command starts no program and changes no file'
	else
		fail 'a refused command starts no program and changes no file'
	fi
}

test_commands_that_only_read_ignore_the_lock() {
	expect_status 0 'configure --check passes while another command has the lock' \
		with_taken_lock "$host_root/usr/local/bin/aegis-forgejo" configure --check
	with_taken_lock "$host_root/usr/local/bin/aegis-forgejo" status \
		>"$command_output" 2>&1
	expect 'status prints its lines while another command has the lock' \
		output_has 'valid: lock file'
}

test_lock_is_free_after_a_command() {
	expect_status 0 'configure passes after the other command released the lock' \
		aegis_forgejo configure
	expect_status 0 'a second configure gets the lock that the first released' \
		aegis_forgejo configure
}

test_missing_lock_file_is_created() {
	make_host missing
	expect_status 0 'configure passes without a lock file' aegis_forgejo configure
	expect 'configure creates the lock file with the mode 600' test \
		"$(stat -c %a "$host_root/run/aegis-forgejo.lock")" = 600

	make_host no-run-folder
	rmdir "$host_root/run" || exit 1
	expect_status 1 'configure fails when it cannot create the lock file' \
		aegis_forgejo configure
	expect 'configure names the lock file that it cannot create' output_has \
		"cannot create lock $host_root/run/aegis-forgejo.lock"
	expect 'configure without a lock changes no file' test ! -e \
		"$host_root/etc/aegis-forgejo"
}

test_commands_that_change_state_refuse_a_taken_lock
test_commands_that_only_read_ignore_the_lock
test_lock_is_free_after_a_command
test_missing_lock_file_is_created
finish_tests
