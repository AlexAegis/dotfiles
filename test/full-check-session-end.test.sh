#!/bin/sh
# shellcheck source-path=SCRIPTDIR
# shellcheck disable=SC2016,SC2329

# shellcheck source=full-check-helpers.sh
. "$(dirname -- "$0")/full-check-helpers.sh"

make_fifos
first_wait=$scratch/first-wait
second_wait=$scratch/second-wait
export first_wait second_wait
mkfifo "$first_wait" "$second_wait" || exit 1

ignore_term='trap "" TERM
printf "%s\n" "$$" >"$records/command"
printf "ready\n" >"$ready"
exec sleep 1000'

use_grace_seconds() {
	AEGIS_FULL_CHECK_TEST_GRACE_SECONDS=$1
	export AEGIS_FULL_CHECK_TEST_GRACE_SECONDS
}

end_queue_with_term() {
	read_fifo "$ready" >/dev/null
	kill -s TERM "$started_pid" || exit 1
	end_started
	expect_text "$1: status" 143 "$started_status"
}

expect_report() {
	expect_text "$1: report" "$2" "$(cat "$scratch/started-output")"
}

expect_kill_report() {
	expect_text "$1: report" \
		"aegis-full-check: still running after TERM, sending KILL: $2" \
		"$(head -n 1 "$scratch/started-output")"
}

expect_own_end() {
	expect "$1: ends by itself" has_record cleaned
	expect_report "$1" ''
}

write_process_without_its_main_thread() {
	cat >"$scratch/threads.py" <<'EOT' || exit 1
import ctypes, os, pathlib, signal, threading, time

signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGTERM})


def main_thread_has_ended():
    status = pathlib.Path("/proc/self/stat").read_text()
    return status.rpartition(")")[2].split()[0] == "Z"


def clean_up_during_the_first_wait():
    while not main_thread_has_ended():
        time.sleep(0.01)
    pathlib.Path(os.environ["ready"]).write_text("ready\n")
    signal.sigwait({signal.SIGTERM})
    pathlib.Path(os.environ["first_wait"]).read_text()
    pathlib.Path(os.environ["records"], "cleaned").touch()
    os._exit(0)


threading.Thread(target=clean_up_during_the_first_wait).start()
ctypes.CDLL(None).pthread_exit(None)
EOT
}

test_process_that_starts_during_the_first_wait() {
	clear_records
	write_shim pidwait <<'EOT'
case " $* " in
	*' -s '*)
		printf 'wait\n' >>"$records/waits"
		case $(wc -l <"$records/waits") in
			1)
				cat "$first_wait"
				exit
				;;
			2) : >"$second_wait" ;;
		esac
		;;
esac
EOT
	cat >"$scratch/late-process" <<'EOT' || exit 1
clean_up() {
	kill -KILL "$!" 2>/dev/null
	exec 3>"$first_wait"
	(
		exec 3>&-
		cat "$second_wait"
		: >"$records/cleaned"
	) &
	exit
}
trap clean_up TERM
printf 'ready\n' >"$ready"
while :; do
	sleep 1000 &
	wait
done
EOT
	PATH=$shims:$PATH start_queue sh "$scratch/late-process"
	end_queue_with_term 'process that starts during the first wait'
	expect_own_end 'process that starts during the first wait'
}

test_process_without_its_main_thread() {
	clear_records
	write_shim pidwait <<'EOT'
case " $* " in
	*' -s '*) [ -e "$records/cleaned" ] || : >"$first_wait" ;;
esac
EOT
	PATH=$shims:$PATH start_queue python3 -I "$scratch/threads.py"
	end_queue_with_term 'process without its main thread'
	expect_own_end 'process without its main thread'
}

test_kill_of_a_process_without_its_main_thread() {
	clear_records
	start_queue python3 -I "$scratch/threads.py"
	end_queue_with_term 'KILL of a process without its main thread'
	expect_kill_report 'KILL of a process without its main thread' python3
}

test_zombie_of_a_process_in_another_session() {
	clear_records
	cat >"$scratch/zombie-parent" <<'EOT' || exit 1
true &
exec setsid sh -c 'printf "%s\n" "$$" >"$ready"; exec sleep 1000'
EOT
	start_queue sh -c 'sh "$1" >/dev/null 2>&1 &
		cat "$ready" >"$records/parent"' sh "$scratch/zombie-parent"
	end_started
	kill -s KILL "$(record_text parent)" || exit 1
	expect_text 'zombie of a process in another session: status' 0 \
		"$started_status"
	expect_report 'zombie of a process in another session' ''
}

test_pidwait_that_fails() {
	clear_records
	write_shim pidwait <<'EOT'
printf 'called\n' >>"$records/calls"
exit 3
EOT
	PATH=$shims:$PATH start_queue sh -c "$ignore_term"
	end_queue_with_term 'pidwait that fails'
	expect_text 'pidwait that fails: once for each signal' 2 \
		"$(wc -l <"$records/calls")"
	expect_kill_report 'pidwait that fails' sleep
}

test_pidwait_that_returns_too_early() {
	clear_records
	write_shim pidwait <<'EOT'
case " $* " in
	*' -s '*) exec sleep 0.1 ;;
esac
EOT
	PATH=$shims:$PATH start_queue sh -c "$ignore_term"
	end_queue_with_term 'pidwait that returns too early'
	expect_kill_report 'pidwait that returns too early' sleep
}

test_process_that_outlasts_kill() {
	clear_records
	write_shim pkill <<'EOT'
case " $* " in
	*' -KILL '*) exit 0 ;;
esac
EOT
	PATH=$shims:$PATH start_queue sh -c 'sh -c "$1" & wait' sh "$ignore_term"
	end_queue_with_term 'process that outlasts KILL'
	kill -s KILL "$(record_text command)" || exit 1
	expect_report 'process that outlasts KILL' \
		"$(printf 'aegis-full-check: still running after %s\n' \
			'TERM, sending KILL: sleep' 'KILL: sleep')"
}

test_other_personality_of_ps() {
	clear_records
	PS_PERSONALITY=bsd
	export PS_PERSONALITY
	start_queue sh -c "$ignore_term"
	unset PS_PERSONALITY
	end_queue_with_term 'other personality of ps'
	expect_kill_report 'other personality of ps' sleep
}

write_process_without_its_main_thread
use_grace_seconds "$wait_limit_seconds"
test_process_that_starts_during_the_first_wait
test_process_without_its_main_thread
test_zombie_of_a_process_in_another_session
test_pidwait_that_fails
use_grace_seconds 1
test_kill_of_a_process_without_its_main_thread
test_pidwait_that_returns_too_early
test_process_that_outlasts_kill
test_other_personality_of_ps
finish_tests
