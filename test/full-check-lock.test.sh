#!/bin/sh
# shellcheck source-path=SCRIPTDIR
# shellcheck disable=SC2016,SC2329

# shellcheck source=full-check-helpers.sh
. "$(dirname -- "$0")/full-check-helpers.sh"

make_fifos
shim_release=$scratch/shim-release
export shim_release
mkfifo "$shim_release" || exit 1

blocked_command='printf "%s\n" "$$" >"$records/command"
printf "ready\n" >"$ready"
cat "$release" >/dev/null
exit 0'

start_queue_inside_a_check() {
	setsid sh -c 'AEGIS_FULL_CHECK_SESSION=$$ \
		exec env --default-signal=HUP,INT,TERM "$full_check_command" \
		queue "$@"' sh "$@" >"$scratch/started-output" 2>&1 &
	started_pid=$!
}

expect_lock_until_the_command_ends() {
	expect "$1: command goes on" is_running "$(record_text command)"
	expect_status 1 "$1: command keeps the lock" lock_is_free
	open_release
	expect_status 0 "$1: end of the command frees the lock" \
		flock -w "$wait_limit_seconds" "$lock_file" true
}

test_end_of_the_queue_before_its_command() {
	for signal_case in 'KILL' 'KILL inside a check' 'USR1 inside a check'; do
		clear_records
		case $signal_case in
			*' inside a check')
				start_queue_inside_a_check sh -c "$blocked_command"
				;;
			*) start_queue sh -c "$blocked_command" ;;
		esac
		read_fifo "$ready" >/dev/null
		kill -s "${signal_case%% *}" "$started_pid" || exit 1
		end_started
		expect_lock_until_the_command_ends "$signal_case"
	done
}

test_kill_of_the_group_during_the_cleanup() {
	clear_records
	setsid env --default-signal=HUP,INT,TERM \
		"AEGIS_FULL_CHECK_TEST_GRACE_SECONDS=$wait_limit_seconds" \
		"$full_check_command" queue sh -c '
		trap "kill -KILL \$! 2>/dev/null
			printf \"cleaning\n\" >\"\$ready\"
			cat \"\$release\" >/dev/null
			exit" TERM
		printf "%s\n" "$$" >"$records/command"
		printf "ready\n" >"$ready"
		while :; do sleep 1000 & wait; done' >"$scratch/started-output" 2>&1 &
	started_pid=$!
	read_fifo "$ready" >/dev/null
	kill -s TERM "$started_pid" || exit 1
	read_fifo "$ready" >/dev/null
	kill -s KILL -- "-$started_pid" || exit 1
	end_started
	expect_lock_until_the_command_ends 'TERM, then KILL of the process group'
}

test_signal_to_the_group_of_the_command() {
	clear_records
	start_queue_inside_a_check sh -c \
		"trap '' TERM; kill -s TERM 0; $blocked_command"
	read_fifo "$ready" >/dev/null
	kill -s KILL "$started_pid" || exit 1
	end_started
	expect_lock_until_the_command_ends 'signal to the group of the command'
}

test_process_that_the_command_leaves_behind() {
	clear_records
	start_queue sh -c 'sleep 1000 >/dev/null 2>&1 &
		printf "%s\n" "$!" >"$records/left-process"
		'"$blocked_command"
	read_fifo "$ready" >/dev/null
	kill -s KILL "$started_pid" || exit 1
	end_started
	expect_lock_until_the_command_ends 'KILL, process left behind'
	expect 'KILL, process left behind: the process still runs' \
		is_running "$(record_text left-process)"
	kill -s KILL "$(record_text left-process)" || exit 1
}

test_command_starts_after_the_session_of_the_waiter() {
	clear_records
	write_shim setsid <<'EOT'
case " $* " in
	*' waitpid '*)
		sleep 0.5
		: >"$records/waiter"
		;;
esac
EOT
	PATH=$shims:$PATH expect_status 0 \
		'command starts after the session of the waiter' \
		timeout "$wait_limit_seconds" "$full_check_command" queue \
		sh -c '[ -e "$records/waiter" ]'
}

test_waiter_that_ends_late() {
	write_shim waitpid <<'EOT'
exec cat "$shim_release"
EOT
	PATH=$shims:$PATH expect_status 0 'waiter that ends late: command passes' \
		timeout "$wait_limit_seconds" "$full_check_command" queue true
	expect 'waiter that ends late: lock is free after the command' lock_is_free
	open_fifo "$shim_release"
	PATH=$shims:$PATH start_queue sh -c "$blocked_command"
	read_fifo "$ready" >/dev/null
	kill -s TERM "$started_pid" || exit 1
	end_started
	expect 'waiter that ends late: lock is free after TERM' lock_is_free
	open_fifo "$shim_release"
}

test_waiter_that_cannot_run() {
	write_shim waitpid <<'EOT'
exit 127
EOT
	PATH=$shims:$PATH expect_status 0 \
		'waiter that cannot run: command has the lock' \
		timeout "$wait_limit_seconds" "$full_check_command" queue \
		sh -c '! flock -n "$AEGIS_FULL_CHECK_TEST_LOCK" true'
	expect 'waiter that cannot run: lock is free after the command' \
		lock_is_free
}

test_end_of_the_queue_before_its_command
test_kill_of_the_group_during_the_cleanup
test_signal_to_the_group_of_the_command
test_process_that_the_command_leaves_behind
test_command_starts_after_the_session_of_the_waiter
test_waiter_that_ends_late
test_waiter_that_cannot_run
finish_tests
