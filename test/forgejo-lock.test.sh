#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

with_lock_busy() {
	run_in_host flock "$host_root/run/aegis-forgejo.lock" "$@"
}

cat >"$scratch/lock-probe.sh" <<'EOF' || exit 1
aegis_forgejo_library_dir=$1
. "$aegis_forgejo_library_dir/library.sh"
if [ "${2:-}" = --wait ]; then
	aegis_forgejo_wait_lock
else
	aegis_forgejo_take_lock
fi
EOF

cat >"$scratch/fd-lock-probe.sh" <<'EOF' || exit 1
aegis_forgejo_library_dir=$1
probe_op=$2
pid_mode=$3
fd_names=$4
fd3_mode=$5
lock_file=${6:-}
other_file=${7:-}

case $fd3_mode in
	single)
		exec 3<"$lock_file" || exit 1
		chmod 000 "$lock_file" || exit 1
		LISTEN_FDS=1
		;;
	second)
		exec 3<"$other_file" 4<"$lock_file" || exit 1
		chmod 000 "$lock_file" || exit 1
		LISTEN_FDS=2
		;;
	closed)
		exec 3<&-
		LISTEN_FDS=1
		;;
	*) exit 2 ;;
esac

if [ "$pid_mode" = self ]; then
	LISTEN_PID=$$
else
	LISTEN_PID=$(($$ + 1))
fi

if [ "$fd_names" = unset ]; then
	unset LISTEN_FDNAMES
else
	LISTEN_FDNAMES=$fd_names
fi

. "$aegis_forgejo_library_dir/library.sh"
rc=0
if [ "$probe_op" = wait ]; then
	aegis_forgejo_wait_lock || rc=$?
else
	aegis_forgejo_take_lock || rc=$?
fi
[ -z "$lock_file" ] || chmod 600 "$lock_file"
exit "$rc"
EOF

run_lock_probe() {
	run_in_host sh "$scratch/lock-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" "$@"
}

test_mutating_commands_fail_when_locked() {
	make_host taken
	write_instance_env ADMIN_NAME= "BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	printf 'dummy\n' >"$host/archive.tar.zst"
	snapshot_before=$(snapshot_host)
	: >"$host_log"
	started_at=$(date +%s)
	expect_status 1 'configure exits 1 when lock is busy' \
		with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" configure
	expect 'configure reports busy lock path' output_has \
		"lock busy: $host_root/run/aegis-forgejo.lock"
	expect_status 1 'service exits 1 when lock is busy' \
		with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" service
	expect 'service reports busy lock path' output_has \
		"lock busy: $host_root/run/aegis-forgejo.lock"
	expect_status 1 'setup exits 1 when lock is busy' \
		with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" setup --no-prompt
	expect 'setup reports busy lock path' output_has \
		"lock busy: $host_root/run/aegis-forgejo.lock"
	expect_status 1 'token exits 1 when lock is busy' \
		with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" token publish
	expect 'token reports busy lock path' output_has \
		"lock busy: $host_root/run/aegis-forgejo.lock"
	expect_status 1 'password exits 1 when lock is busy' \
		with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" password
	expect 'password reports busy lock path' output_has \
		"lock busy: $host_root/run/aegis-forgejo.lock"
	expect_status 1 'restore exits 1 when lock is busy' \
		with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" restore \
		"$host/archive.tar.zst"
	expect 'restore reports busy lock path' output_has \
		"lock busy: $host_root/run/aegis-forgejo.lock"
	expect_status 1 'mirror-sync --only exits 1 when lock is busy' \
		with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" mirror-sync \
		--only widget
	expect 'mirror-sync --only reports busy lock path' output_has \
		"lock busy: $host_root/run/aegis-forgejo.lock"
	expect_status 1 'remove.sh exits 1 when lock is busy' \
		with_lock_busy sh "$forgejo_resources/remove.sh"
	expect 'remove.sh reports busy lock path' output_has \
		"lock busy: $host_root/run/aegis-forgejo.lock"
	expect 'locked commands fail immediately without waiting' test \
		"$(($(date +%s) - started_at))" -le 3
	if [ ! -s "$host_log" ] && [ "$(snapshot_host)" = "$snapshot_before" ]; then
		pass 'locked commands invoke no subcommands and modify no files'
	else
		fail 'locked commands invoke no subcommands and modify no files'
	fi
}

test_wait_lock_timeout_and_passed_fd() {
	mkdir -p "$host/backup" "$host_root/var/lib/forgejo/data" || exit 1
	write_instance_env ADMIN_NAME= "BACKUP_DIR=$host/backup"
	: >"$host_log"
	snapshot_before=$(snapshot_host)
	started_at=$(date +%s)
	expect_status 1 'waiting lock times out when lock stays busy' \
		with_lock_busy sh "$scratch/lock-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" --wait
	expect 'waiting lock timeout mentions duration and lock path' output_has \
		"lock wait timed out after 1s: $host_root/run/aegis-forgejo.lock"
	expect 'waiting lock waited for timeout' test \
		"$(($(date +%s) - started_at))" -ge 1

	started_at=$(date +%s)
	expect_status 1 'backup.sh waits and exits 1 when lock stays busy' \
		with_lock_busy "$host_root/usr/local/libexec/aegis-forgejo/backup.sh"
	expect 'backup.sh waited for lock timeout' test \
		"$(($(date +%s) - started_at))" -ge 1
	expect 'backup.sh lock timeout mentions timeout and lock path' output_has \
		"lock wait timed out after 1s: $host_root/run/aegis-forgejo.lock"
	expect_status 1 'mirror-sync.sh waits and exits 1 when lock stays busy' \
		with_lock_busy "$host_root/usr/local/libexec/aegis-forgejo/mirror-sync.sh"
	expect 'mirror-sync.sh lock timeout mentions timeout and lock path' output_has \
		"lock wait timed out after 1s: $host_root/run/aegis-forgejo.lock"
	if [ ! -s "$host_log" ] && [ "$(snapshot_host)" = "$snapshot_before" ]; then
		pass 'locked timer jobs invoke no commands and change no files'
	else
		fail 'locked timer jobs invoke no commands and change no files'
	fi

	chmod 000 "$host_root/run/aegis-forgejo.lock" || exit 1
	expect_status 1 'fallback fails when lock file is unreadable without passed fd' \
		run_lock_probe
	chmod 600 "$host_root/run/aegis-forgejo.lock" || exit 1

	expect_status 0 'passed OpenFile fd works even when lock path is mode 000' \
		run_in_host sh "$scratch/fd-lock-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" \
		take self aegis-forgejo-lock single "$host_root/run/aegis-forgejo.lock"

	expect_status 0 'passed OpenFile fd works with unset LISTEN_FDNAMES and wait mode' \
		run_in_host sh "$scratch/fd-lock-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" \
		wait self unset single "$host_root/run/aegis-forgejo.lock"

	: >"$host/other-lock" || exit 1
	expect_status 0 'passed OpenFile fd selects fd 4 when LISTEN_FDS=2' \
		run_in_host sh "$scratch/fd-lock-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" \
		take self other:aegis-forgejo-lock second \
		"$host_root/run/aegis-forgejo.lock" "$host/other-lock"

	expect_status 1 'passed OpenFile fd fails on contended fd 4 while fd 3 is free' \
		with_lock_busy sh "$scratch/fd-lock-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" \
		take self other:aegis-forgejo-lock second \
		"$host_root/run/aegis-forgejo.lock" "$host/other-lock"

	expect_status 1 'passed OpenFile fd fails when lock is busy and path is mode 000' \
		with_lock_busy sh "$scratch/fd-lock-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" \
		take self aegis-forgejo-lock single "$host_root/run/aegis-forgejo.lock"

	expect_status 1 'passed OpenFile fd ignores mismatched LISTEN_PID' \
		run_in_host sh "$scratch/fd-lock-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" \
		take other aegis-forgejo-lock single "$host_root/run/aegis-forgejo.lock"

	expect_status 1 'non-blocking lock reports flock error on closed passed fd' \
		run_in_host sh "$scratch/fd-lock-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" \
		take self aegis-forgejo-lock closed
	expect 'closed passed fd take_lock reports flock exit 65' \
		output_has '(flock exit 65)'
	expect 'closed passed fd take_lock does not report lock busy' \
		output_lacks 'lock busy'

	expect_status 1 'waiting lock reports flock error on closed passed fd' \
		run_in_host sh "$scratch/fd-lock-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" \
		wait self aegis-forgejo-lock closed
	expect 'closed passed fd wait_lock reports flock exit 65' \
		output_has '(flock exit 65)'
	expect 'closed passed fd wait_lock does not report timeout' \
		output_lacks 'lock wait timed out'
}

test_read_only_commands_ignore_lock() {
	expect_status 0 'configure --check succeeds while lock is busy' \
		with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" configure --check
	with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" status \
		>"$command_output" 2>&1
	expect 'status runs while lock is busy' \
		output_has 'valid: lock file'
	with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" restore --verify \
		"$host/archive.tar.zst" >"$command_output" 2>&1 || true
	expect 'restore --verify runs without waiting on lock' \
		output_has 'archive failed zstd check'
	with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" export \
		"$host/export-out" >"$command_output" 2>&1 || true
	expect 'export runs without waiting on lock' \
		output_has 'ADMIN_NAME is not set'
}

test_lock_released_after_command() {
	expect_status 0 'configure succeeds after lock is released' \
		aegis_forgejo configure
	expect_status 0 'back-to-back configure succeeds' \
		aegis_forgejo configure
	expect_status 0 'waiting lock succeeds immediately when free' \
		run_lock_probe --wait
}

test_missing_lock_file_created() {
	make_host missing
	write_instance_env "BACKUP_DIR=$host/backup"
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
test_wait_lock_timeout_and_passed_fd
test_read_only_commands_ignore_lock
test_lock_released_after_command
test_missing_lock_file_created
finish_tests
