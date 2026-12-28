#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-release-helpers.sh
. "$(dirname -- "$0")/forgejo-release-helpers.sh"

hold_the_check() {
	rm -f -- "$host/check-started" "$host/check-continues"
	mkfifo "$host/check-started" "$host/check-continues" || exit 1
	exec 8<>"$host/check-continues"
	cat >"$host/stubs/check-script" <<EOF || exit 1
printf '%s\n' "\$\$" >"$host/check-started"
read -r _ <"$host/check-continues"
EOF
}

start_release() {
	(
		CDPATH='' cd -- "$clone" || exit 1
		exec "$host/as-user" \
			AEGIS_FORGEJO_TEST_RELEASE_LOCK_WAIT_SECONDS=120 \
			AEGIS_FORGEJO_TEST_RELEASE_WORK_SECONDS=120 \
			"$host_root/usr/local/bin/aegis-forgejo-client" release
	) >"$1" 2>&1 8>&- &
	release_pid=$!
}

start_held_release() {
	hold_the_check
	start_release "$1"
	check_pid=$(timeout 120 cat "$host/check-started") || exit 1
}

process_ends() {
	timeout 60 python3 -I -c 'import os, select, sys
try:
    process = os.pidfd_open(int(sys.argv[1]))
except ProcessLookupError:
    sys.exit()
select.select([process], [], [])' "$1"
}

waits_for_the_lock() {
	lock_deadline=$(($(date +%s) + 60))
	until grep -q '^Waiting for another release: ' "$1"; do
		kill -0 "$release_pid" 2>/dev/null || return 1
		[ "$(date +%s)" -lt "$lock_deadline" ] || return 1
		sleep 0.1
	done
}

test_two_releases_at_once() {
	make_repository parallel
	push_release
	start_held_release "$host/first-output"
	first_pid=$release_pid
	start_release "$host/second-output"
	second_pid=$release_pid
	expect 'the second release waits for the first one' \
		waits_for_the_lock "$host/second-output"
	expect_status 1 'a release that waits too long fails' \
		run_release_in "$clone" AEGIS_FORGEJO_TEST_RELEASE_LOCK_WAIT_SECONDS=1
	expect 'the message names the holder' output_has "held by process $first_pid "
	printf 'go\n' >&8
	expect_status 0 'the first release succeeds' wait "$first_pid"
	expect_status 0 'the second release succeeds' wait "$second_pid"
	rm -f -- "$host/stubs/check-script"
	expect 'the first release publishes' grep -q '^Released 1.1.0' \
		"$host/first-output"
	expect 'the second release finds it published' grep -q \
		'^1.1.0 is already released' "$host/second-output"
	expect_released 'two releases' '1.1.0 latest' "v1.1.0 $release_commit"
	expect 'one check runs' test "$(checks_run)" -eq 1
}

test_signals() {
	make_repository signals
	push_release
	for signal in TERM HUP INT; do
		start_held_release "$host/signal-output"
		kill -s "$signal" "$release_pid" || exit 1
		expect_status 1 "$signal ends the release" wait "$release_pid"
		expect "$signal ends the check" process_ends "$check_pid"
		expect "$signal: names the step and the command" test \
			"$(grep -c 'step "full check": ended by a signal\|^Repeat with: ' \
				"$host/signal-output")" -eq 2
		expect "$signal: nothing released" test -z "$(uploads)$(origin_tags)"
		expect "$signal: temporary files removed" no_release_files
	done

	start_held_release "$host/first-output"
	first_pid=$release_pid
	write_stub "$host_bin/flock" <<'EOF'
trap '' TERM
exec /usr/bin/flock "$@"
EOF
	start_release "$host/signal-output"
	waits_for_the_lock "$host/signal-output" || exit 1
	kill -TERM "$release_pid" || exit 1
	expect_status 1 'TERM ends a release whose wait for the lock ignores it' \
		wait "$release_pid"
	expect 'the holder of the lock still runs its check' test \
		-e "/proc/$check_pid"
	rm -- "$host_bin/flock" || exit 1
	printf 'go\n' >&8
	expect_status 0 'the holder of the lock continues' wait "$first_pid"
	rm -f -- "$host/stubs/check-script"
}

test_lock_of_a_left_process() {
	make_repository left
	push_release
	cat >"$host/stubs/check-script" <<EOF || exit 1
setsid sleep 300 >/dev/null 2>&1 &
printf '%s\n' "\$!" >"$host/left-process"
EOF
	expect_status 0 'a release whose check leaves a process succeeds' release
	rm -f -- "$host/stubs/check-script"
	expect_status 0 'the left process does not keep the lock' \
		run_release_in "$clone" AEGIS_FORGEJO_TEST_RELEASE_LOCK_WAIT_SECONDS=1
	kill -KILL "$(cat "$host/left-process")" || exit 1

	make_repository connected
	push_release
	set_stub leaves-process yes
	expect_status 0 'a release whose connection leaves a process succeeds' \
		release
	rm -f -- "$host/stubs/leaves-process"
	expect_status 0 'the process of the connection does not keep the lock' \
		run_release_in "$clone" AEGIS_FORGEJO_TEST_RELEASE_LOCK_WAIT_SECONDS=1
	while read -r left_process; do
		kill -KILL "$left_process" || exit 1
	done <"$host/left-by-connections"
}

test_read_only_folder_of_the_build() {
	make_repository locked
	printf '%s\n' 'cp index.js built.js' 'mkdir -p locked' ': >locked/file' \
		'chmod 555 locked' >"$author/scripts/build.sh" || exit 1
	push_release
	expect_status 0 'a release whose build locks a folder succeeds' release
	expect_released 'locked folder' '1.1.0 latest' "v1.1.0 $release_commit"
}

release_with_private_umask() {
	(
		umask 077
		release
	)
}

test_stop_before_the_tag() {
	make_repository untagged
	push_release
	set_stub push-status 1
	expect_status 1 'a release that cannot push its tag fails' release
	set_stub push-status 0
	expect 'failed push: names the step' output_has 'push the tag'
	expect 'failed push: the package is uploaded' test "$(uploads)" = \
		'1.1.0 latest'
	expect 'failed push: no tag' test -z "$(origin_tags)"
	push_change 'fix: later'
	expect_status 0 'the repeated release succeeds with another umask' \
		release_with_private_umask
	expect_released 'repeated release' '1.1.0 latest' "v1.1.0 $release_commit"
}

test_registry_stops() {
	make_repository stopped
	push_release
	printf 'drop\n' >"$host/registry/mode"
	expect_refused 'a registry that stops during the upload' 'step "upload"'
	rm -f -- "$host/registry/mode"
	expect_status 0 'the same command continues' release
	expect_released 'after the registry stopped' '1.1.0 latest' \
		"v1.1.0 $release_commit"
}

test_time_limit() {
	make_repository limit
	push_release
	mkfifo "$host/stubs/gh-blocks" || exit 1
	expect_status 1 'a network call without an answer ends' \
		run_release_in "$clone" AEGIS_FORGEJO_TEST_RELEASE_NETWORK_SECONDS=5
	rm -f -- "$host/stubs/gh-blocks"
	expect 'the message names the limit' output_has 'no result after 5s: gh'
	expect 'time limit: nothing released' test -z "$(uploads)$(origin_tags)"
	expect 'time limit: temporary files removed' no_release_files
}

test_inherited_ignored_signals() {
	make_repository ignored-signals
	push_release
	expect_status 0 'registry stops when parent ignores HUP, INT and TERM' \
		timeout -s KILL 5 env --ignore-signal=HUP,INT,TERM sh -c '
			. "$1"
			. "$2"
			host=$3
			token_file=$4
			start_registry ignored-signals-reg
			stop_registries
		' "$0" "$repo_root/test/forgejo-helpers.sh" \
		"$repo_root/test/forgejo-release-helpers.sh" "$host" "$token_file"

	hold_the_check
	(
		CDPATH='' cd -- "$clone" || exit 1
		exec env --ignore-signal=HUP,INT,TERM "$host/as-user" \
			AEGIS_FORGEJO_TEST_RELEASE_LOCK_WAIT_SECONDS=10 \
			AEGIS_FORGEJO_TEST_RELEASE_WORK_SECONDS=5 \
			"$host_root/usr/local/bin/aegis-forgejo-client" release
	) >"$host/ignored-signal-output" 2>&1 8>&- &
	release_pid=$!
	check_pid=$(timeout 10 cat "$host/check-started") || exit 1
	kill -HUP "$release_pid" || exit 1
	expect_status 1 'HUP ends release started under ignored HUP, INT and TERM' \
		wait "$release_pid"
	expect 'HUP under ignored signals ends check' process_ends "$check_pid"
	expect 'HUP under ignored signals names step and command' test \
		"$(grep -c 'step "full check": ended by a signal\|^Repeat with: ' \
			"$host/ignored-signal-output")" -eq 2
	rm -f -- "$host/stubs/check-script"

	timeout -s KILL 5 env --ignore-signal=HUP,INT,TERM "$host/as-user" sh -c '
		sleep 3 &
		child=$!
		kill -TERM "$child"
		wait "$child"
	' 2>/dev/null
	ignored_term_status=$?
	expect 'as-user child exits on SIGTERM under ignored parent signals' test \
		"$ignored_term_status" -eq 143
}

make_release_host recovery
test_two_releases_at_once
test_signals
test_inherited_ignored_signals
test_lock_of_a_left_process
test_read_only_folder_of_the_build
test_stop_before_the_tag
test_registry_stops
test_time_limit
finish_tests
