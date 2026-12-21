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

run_lock_probe() {
	run_in_host sh "$scratch/lock-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" "$@"
}

test_mutating_commands_fail_when_locked() {
	make_host taken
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
	expect_status 1 'restore exits 1 when lock is busy' \
		with_lock_busy "$host_root/usr/local/bin/aegis-forgejo" restore \
		"$host/archive.tar.zst"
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

test_wait_lock_timeout_and_passed_fd() {
	mkdir -p "$host/backup" "$host_root/var/lib/forgejo/data" || exit 1
	write_instance_env "BACKUP_DIR=$host/backup"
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
	if [ ! -s "$host_log" ] && [ "$(snapshot_host)" = "$snapshot_before" ]; then
		pass 'locked backup.sh invokes no commands and changes no files'
	else
		fail 'locked backup.sh invokes no commands and changes no files'
	fi

	chmod 000 "$host_root/run/aegis-forgejo.lock" || exit 1
	expect_status 1 'fallback fails when lock file is unreadable without passed fd' \
		run_lock_probe
	chmod 600 "$host_root/run/aegis-forgejo.lock" || exit 1

	expect_status 0 'passed OpenFile fd works even when lock path is mode 000' \
		run_in_host sh -c \
		'exec 3<"$1"; chmod 000 "$1"; aegis_forgejo_library_dir=$2; LISTEN_PID=$$; LISTEN_FDS=1; LISTEN_FDNAMES=aegis-forgejo-lock; . "$2/library.sh"; rc=0; aegis_forgejo_take_lock || rc=$?; chmod 600 "$1"; exit "$rc"' \
		_ "$host_root/run/aegis-forgejo.lock" \
		"$host_root/usr/local/libexec/aegis-forgejo"

	expect_status 0 'passed OpenFile fd works with unset LISTEN_FDNAMES and wait mode' \
		run_in_host sh -c \
		'exec 3<"$1"; chmod 000 "$1"; aegis_forgejo_library_dir=$2; LISTEN_PID=$$; LISTEN_FDS=1; unset LISTEN_FDNAMES; . "$2/library.sh"; rc=0; aegis_forgejo_wait_lock || rc=$?; chmod 600 "$1"; exit "$rc"' \
		_ "$host_root/run/aegis-forgejo.lock" \
		"$host_root/usr/local/libexec/aegis-forgejo"

	: >"$host/other-lock" || exit 1
	expect_status 0 'passed OpenFile fd selects fd 4 when LISTEN_FDS=2' \
		run_in_host sh -c \
		'exec 3<"$3" 4<"$1"; chmod 000 "$1"; aegis_forgejo_library_dir=$2; LISTEN_PID=$$; LISTEN_FDS=2; LISTEN_FDNAMES=other:aegis-forgejo-lock; . "$2/library.sh"; rc=0; aegis_forgejo_take_lock || rc=$?; chmod 600 "$1"; exit "$rc"' \
		_ "$host_root/run/aegis-forgejo.lock" \
		"$host_root/usr/local/libexec/aegis-forgejo" "$host/other-lock"

	expect_status 1 'passed OpenFile fd fails on contended fd 4 while fd 3 is free' \
		with_lock_busy sh -c \
		'exec 3<"$3" 4<"$1"; chmod 000 "$1"; aegis_forgejo_library_dir=$2; LISTEN_PID=$$; LISTEN_FDS=2; LISTEN_FDNAMES=other:aegis-forgejo-lock; . "$2/library.sh"; rc=0; aegis_forgejo_take_lock || rc=$?; chmod 600 "$1"; exit "$rc"' \
		_ "$host_root/run/aegis-forgejo.lock" \
		"$host_root/usr/local/libexec/aegis-forgejo" "$host/other-lock"

	expect_status 1 'passed OpenFile fd fails when lock is busy and path is mode 000' \
		with_lock_busy sh -c \
		'exec 3<"$1"; chmod 000 "$1"; aegis_forgejo_library_dir=$2; LISTEN_PID=$$; LISTEN_FDS=1; LISTEN_FDNAMES=aegis-forgejo-lock; . "$2/library.sh"; rc=0; aegis_forgejo_take_lock || rc=$?; chmod 600 "$1"; exit "$rc"' \
		_ "$host_root/run/aegis-forgejo.lock" \
		"$host_root/usr/local/libexec/aegis-forgejo"

	expect_status 1 'passed OpenFile fd ignores mismatched LISTEN_PID' \
		run_in_host sh -c \
		'exec 3<"$1"; chmod 000 "$1"; aegis_forgejo_library_dir=$2; LISTEN_PID=999999; LISTEN_FDS=1; LISTEN_FDNAMES=aegis-forgejo-lock; . "$2/library.sh"; rc=0; aegis_forgejo_take_lock || rc=$?; chmod 600 "$1"; exit "$rc"' \
		_ "$host_root/run/aegis-forgejo.lock" \
		"$host_root/usr/local/libexec/aegis-forgejo"

	expect_status 1 'non-blocking lock reports flock error on closed passed fd' \
		run_in_host sh -c \
		'exec 3<&-; aegis_forgejo_library_dir=$1; LISTEN_PID=$$; LISTEN_FDS=1; LISTEN_FDNAMES=aegis-forgejo-lock; . "$1/library.sh"; aegis_forgejo_take_lock' \
		_ "$host_root/usr/local/libexec/aegis-forgejo"
	expect 'closed passed fd take_lock reports flock exit 65' \
		output_has '(flock exit 65)'
	expect 'closed passed fd take_lock does not report lock busy' \
		sh -c '! grep -qF "lock busy" "$1"' _ "$command_output"

	expect_status 1 'waiting lock reports flock error on closed passed fd' \
		run_in_host sh -c \
		'exec 3<&-; aegis_forgejo_library_dir=$1; LISTEN_PID=$$; LISTEN_FDS=1; LISTEN_FDNAMES=aegis-forgejo-lock; . "$1/library.sh"; aegis_forgejo_wait_lock' \
		_ "$host_root/usr/local/libexec/aegis-forgejo"
	expect 'closed passed fd wait_lock reports flock exit 65' \
		output_has '(flock exit 65)'
	expect 'closed passed fd wait_lock does not report timeout' \
		sh -c '! grep -qF "lock wait timed out" "$1"' _ "$command_output"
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
