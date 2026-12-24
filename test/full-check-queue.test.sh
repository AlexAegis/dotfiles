#!/bin/sh
# shellcheck source-path=SCRIPTDIR
# shellcheck disable=SC2016,SC2329

# shellcheck source=full-check-helpers.sh
. "$(dirname -- "$0")/full-check-helpers.sh"

repository=$scratch/repository
make_fifos

queue() {
	timeout --foreground "$wait_limit_seconds" "$full_check_command" queue "$@"
}

hold_queue() {
	start_queue sh -c 'printf "first in\n" >>"$records/order"
		printf "ready\n" >"$ready"
		cat "$release" >/dev/null
		printf "first out\n" >>"$records/order"'
	holder_pid=$started_pid
	read_fifo "$ready" >/dev/null
}

release_queue() {
	open_release
	wait_for "end of process $holder_pid" is_gone "$holder_pid"
	expect_status 0 "$1: holder ends" wait "$holder_pid"
}

started_queue_waits() {
	waiter_pid=$(pgrep -P "$started_pid" -r S -x flock)
}

test_plain_command() {
	expect_status 5 'status of the command is returned' queue sh -c 'exit 5'
	expect_status 127 'missing command: status 127' queue "$scratch/missing"
	expect_text 'arguments and input reach the command' 'a b|*|input' \
		"$(printf input | queue sh -c 'printf "%s|%s|" "$1" "$2"; cat' sh 'a b' '*')"
	expect_status 0 'closed standard input: command runs' \
		sh -c '"$full_check_command" queue true <&-'
	expect_text 'command runs with the lowest priority' 19 "$(queue nice)"
	expect_text 'command starts without a child process' none \
		"$(queue sh -c 'read -r children <"/proc/$$/task/$$/children"
			printf "%s\n" "${children:-none}"')"
	expect_text 'Git variables reach the command' decoy \
		"$(GIT_EDITOR=decoy queue sh -c 'printf "%s\n" "$GIT_EDITOR"')"
}

test_command_that_ends_by_a_signal() {
	expect_status 137 'command ended by KILL: status' queue sh -c 'kill -KILL $$'
	expect_text 'command ended by KILL: no output' '' "$(cat "$command_output")"
	expect_status 0 'command that ends its own process group: status' \
		queue sh -c 'trap "trap \"\" TERM; kill 0; wait" EXIT
			sleep 1000 &
			exit 0'
	expect_status 8 'closed error output: status' \
		sh -c '"$full_check_command" queue sh -c "exit 8" 2>&-'
}

test_one_after_the_other() {
	hold_queue
	start_queue sh -c 'printf "second in\n" >>"$records/order"'
	wait_for 'the wait of the second command' started_queue_waits
	expect_text 'second command waits for the first' 'first in' \
		"$(record_text order)"
	release_queue 'two commands'
	end_started
	expect_text 'second command ends' 0 "$started_status"
	expect_text 'commands ran one after the other' \
		"$(printf 'first in\nfirst out\nsecond in')" "$(record_text order)"
	expect 'waiting command says so' \
		grep -q 'waiting' "$scratch/started-output"
}

test_descriptors() {
	exec 9>"$scratch/nine"
	flock 9 || exit 1
	expect_status 0 'descriptor 9 in use: command runs' \
		queue sh -c 'printf "from the command\n" >&9
			ls -l /proc/self/fd >"$records/descriptors"'
	expect_text 'descriptor 9 keeps its file' 'from the command' \
		"$(cat "$scratch/nine")"
	expect_status 1 'descriptor 9 keeps its lock' \
		flock -n "$scratch/nine" true
	exec 9>&-
	expect 'descriptors of the command are recorded' \
		grep -qF "$scratch/nine" "$records/descriptors"
	expect_status 1 'command does not get the lock descriptor' \
		grep -F "$lock_file" "$records/descriptors"

	expect_status 0 'command that leaves a server in another session passes' \
		queue sh -c 'setsid -f sh -c "printf \"%s\n\" \"\$\$\" >\"\$ready\"
			exec sleep 1000" >/dev/null 2>&1
			cat "$ready" >"$records/server"'
	expect 'server in another session still runs' \
		is_running "$(record_text server)"
	expect 'that server does not keep the lock' lock_is_free
	kill -KILL "$(record_text server)"
}

test_nested_call() {
	expect_status 0 'nested call does not wait' queue \
		"$full_check_command" queue sh -c \
		'printf "%s\n" "$AEGIS_FULL_CHECK_QUEUED" >"$records/nested"'
	expect_text 'nested call ran' 1 "$(record_text nested)"
	expect 'nested call reports no wait' output_lacks waiting
}

test_run_without_the_lock() {
	expect_status 0 'missing lock file: status of the command' \
		env "AEGIS_FULL_CHECK_TEST_LOCK=$scratch/none" \
		"$full_check_command" queue sh -c ': >"$records/without-file"'
	expect 'missing lock file: command ran' has_record without-file
	expect 'missing lock file is named' output_has "$scratch/none"
	expect 'missing lock file is not created' test ! -e "$scratch/none"
	expect_text 'missing lock file in posix mode: command runs' ran \
		"$(AEGIS_FULL_CHECK_TEST_LOCK=$scratch/none POSIXLY_CORRECT=1 \
			queue echo ran 2>/dev/null)"
	expect_text 'missing lock file with closed error output: command runs' ran \
		"$(AEGIS_FULL_CHECK_TEST_LOCK=$scratch/none queue echo ran 2>&-)"

	hold_queue
	expect_status 0 'end of the waiting time: status of the command' \
		timeout "$wait_limit_seconds" env AEGIS_FULL_CHECK_TEST_WAIT_SECONDS=1 \
		"$full_check_command" queue sh -c \
		'printf "%s\n" "$AEGIS_FULL_CHECK_QUEUED" >"$records/late"'
	expect_text 'end of the waiting time: nested calls do not wait' 1 \
		"$(record_text late)"
	expect 'end of the waiting time is reported' output_has 'without the queue'
	release_queue 'end of the waiting time'
}

test_signals_to_the_queue() {
	for signal_case in 'HUP 129' 'INT 130' 'TERM 143'; do
		signal=${signal_case% *}
		clear_records
		start_queue sh -c 'sleep 1000 &
			printf "%s\n" "$!" >"$records/server"
			printf "%s\n" "$$" >"$records/command"
			printf "ready\n" >"$ready"
			wait'
		read_fifo "$ready" >/dev/null
		kill -s "$signal" "$started_pid" || exit 1
		end_started
		expect_text "$signal: status of the queue" "${signal_case#* }" \
			"$started_status"
		expect "$signal: command is ended" is_gone "$(record_text command)"
		expect "$signal: its background process is ended" \
			is_gone "$(record_text server)"
		expect "$signal: lock is free" lock_is_free
	done
}

test_signal_while_waiting() {
	hold_queue
	start_queue sh -c ': >"$records/waited"'
	wait_for 'the wait of the command' started_queue_waits
	kill -s TERM "$started_pid" || exit 1
	end_started
	expect_text 'TERM while waiting: status' 143 "$started_status"
	expect 'TERM while waiting: command did not run' lacks_record waited
	expect 'TERM while waiting: waiter is ended' is_gone "$waiter_pid"
	release_queue 'TERM while waiting'
}

test_signal_while_waiting_with_term_ignored() {
	hold_queue
	env --ignore-signal=TERM --default-signal=HUP "$full_check_command" \
		queue true >"$scratch/started-output" 2>&1 &
	started_pid=$!
	wait_for 'the wait of the command' started_queue_waits
	kill -s HUP "$started_pid" || exit 1
	end_started
	expect_text 'HUP while waiting, TERM ignored: status' 129 "$started_status"
	expect 'HUP while waiting, TERM ignored: waiter is ended' \
		is_gone "$waiter_pid"
	release_queue 'HUP while waiting, TERM ignored'
}

start_staged() {
	(
		cd "$repository" &&
			exec env --default-signal=TERM "$full_check_command" staged
	) >"$command_output" 2>&1 &
	started_pid=$!
	read_fifo "$ready" >/dev/null
}

test_queue_inside_a_check() {
	clear_records
	make_repository "$repository"
	write_check "$repository" <<'EOT'
"$full_check_command" queue sh -c '
	trap "printf \"passed on\n\" >\"\$records/signal\"; exit 7" TERM
	printf "%s\n" "$$" >"$records/command"
	sleep 1000 &
	printf "%s\n" "$!" >"$records/server"
	printf "ready\n" >"$ready"
	wait' &
queue_pid=$!
cat "$release" >/dev/null
kill -s TERM "$queue_pid"
queue_status=0
wait "$queue_pid" || queue_status=$?
printf '%s\n' "$queue_status" >"$records/queue-status"
! flock -n "$AEGIS_FULL_CHECK_TEST_LOCK" true || : >"$records/lock-free"
EOT
	git -C "$repository" add -A || exit 1

	start_staged
	open_release
	end_started
	expect_text 'signal to the queue inside a check: check continues' 0 \
		"$started_status"
	expect_text 'signal to the queue inside a check: passed on' 'passed on' \
		"$(record_text signal)"
	expect_text 'signal to the queue inside a check: status of the command' 7 \
		"$(record_text queue-status)"
	expect 'signal to the queue inside a check: lock is free' \
		has_record lock-free
	expect 'end of the check ends what the queue left' \
		is_gone "$(record_text server)"

	clear_records
	start_staged
	kill -s TERM "$started_pid" || exit 1
	end_started
	expect_text 'signal to the check: status' 143 "$started_status"
	expect 'signal to the check ends the queued command' \
		is_gone "$(record_text command)"
	expect 'signal to the check ends its background process' \
		is_gone "$(record_text server)"
	expect 'signal to the check: lock is free' lock_is_free
	expect 'signal to the check: no export left' no_export_left
}

test_queue_in_a_session_inside_a_check() {
	clear_records
	write_check "$repository" <<'EOT'
setsid --wait "$full_check_command" queue sh -c '
	sleep 1000 &
	printf "%s\n" "$!" >"$records/server"'
EOT
	git -C "$repository" add -A || exit 1
	expect_status 0 'queue in a session of its own inside a check passes' \
		in_dir "$repository" "$full_check_command" staged
	expect 'queue in a session of its own ends what its command left' \
		is_gone "$(record_text server)"
}

test_plain_command
test_command_that_ends_by_a_signal
test_one_after_the_other
test_descriptors
test_nested_call
test_run_without_the_lock
test_signals_to_the_queue
test_signal_while_waiting
test_signal_while_waiting_with_term_ignored
test_queue_inside_a_check
test_queue_in_a_session_inside_a_check
finish_tests
