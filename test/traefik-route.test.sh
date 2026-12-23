#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=traefik-helpers.sh
. "$(dirname -- "$0")/traefik-helpers.sh"

expect_refusal() {
	refusal=$1
	wanted_text=$2
	shift 2
	expect_status 1 "set refuses $refusal" aegis_route set "$@"
	expect "the refusal explains $refusal" output_has "$wanted_text"
}

test_set() {
	make_host set
	run_step 1.root.sh || exit 1
	expect_status 0 'list without a route succeeds' aegis_route list
	expect 'list without a route prints nothing' test ! -s "$command_output"

	expect_status 0 'set adds a route' aegis_route set notes 5000
	expect 'set prints the address and its target' output_has \
		"https://notes.$test_domain -> 127.0.0.1:5000"
	expect 'every user can read the route' test \
		"$(stat -c %a "$host_routes/notes.yml")" = 644
	expect_status 0 'set takes a host other than the route name' \
		aegis_route set forgejo 3300 "git.$test_domain"
	expect_status 0 'list succeeds' aegis_route list
	expect 'list shows each route with its host and port' test \
		"$(tr -s ' ' <"$command_output")" = \
		"forgejo https://git.$test_domain -> 127.0.0.1:3300
notes https://notes.$test_domain -> 127.0.0.1:5000"

	expect_status 0 'a second set of a route succeeds' \
		aegis_route set notes 5001 "memo.$test_domain"
	aegis_route list >"$command_output"
	expect 'a second set replaces the host and the port' test \
		"$(tr -s ' ' <"$command_output" | sed -n '/^notes/p')" = \
		"notes https://memo.$test_domain -> 127.0.0.1:5001"
	expect_status 0 'a released host is free again' aegis_route set old 5002 \
		"notes.$test_domain"
	expect 'set leaves no temporary file' test -z \
		"$(find "$host_routes" -name '.*')"
}

test_refusals() {
	make_host refusals
	run_step 1.root.sh || exit 1
	aegis_route set notes 5000 >/dev/null 2>&1 || exit 1
	files_before=$(snapshot_host)
	long_name=$(printf '%064d' 0)
	for bad_name in ping www mail Notes a.b -a a- a_b ../a '' "$long_name"; do
		expect_refusal "the route name '$bad_name'" 'not a valid route name' \
			"$bad_name" 5001
		expect_refusal "the host '$bad_name.$test_domain'" 'not a valid host' \
			other 5001 "$bad_name.$test_domain"
	done
	for bad_port in 80 1023 65536 05000 123456 5000x -5000 ''; do
		expect_refusal "the port '$bad_port'" 'not a port from 1024 to 65535' \
			other "$bad_port"
	done
	for bad_host in example.test "$test_domain" "evil$test_domain"; do
		expect_refusal "the host '$bad_host'" "not a host under $test_domain" \
			other 5001 "$bad_host"
	done
	expect_refusal 'the host of another route' \
		"notes.$test_domain belongs to route notes" \
		other 5001 "notes.$test_domain"
	expect 'refusals write nothing' test "$(snapshot_host)" = "$files_before"
	expect_status 0 'the longest name and the port limits are valid' \
		aegis_route set "$(printf '%063d' 0)" 65535

	for usage_error in '' 'set' 'set notes' 'set notes 5000 a b' 'remove' \
		'list notes' 'check a b' 'check --wait a b' 'add notes'; do
		# shellcheck disable=SC2086
		expect_status 2 "usage error: aegis-route $usage_error" \
			aegis_route $usage_error
	done
	rm -rf -- "${host_routes:?}"
	expect_status 1 'set fails without the module' aegis_route set notes 5000
	if [ -z "$(find "$host_root" -name '*notes*')" ]; then
		pass 'set without the module writes nothing'
	else
		fail 'set without the module writes nothing'
	fi
	expect_status 1 'set without root rights fails' env -u \
		AEGIS_TRAEFIK_TEST_ROOT "$host_root/usr/local/bin/aegis-route" \
		set notes 5000
	expect 'the error names the missing rights' output_has 'set requires root'
}

test_remove() {
	make_host remove
	run_step 1.root.sh || exit 1
	aegis_route set notes 5000 >/dev/null 2>&1 || exit 1
	aegis_route set other 5001 >/dev/null 2>&1 || exit 1
	expect_status 0 'remove succeeds' aegis_route remove notes
	expect 'remove deletes the route only' test \
		"$(find "$host_routes" -type f -printf '%f\n' | LC_ALL=C sort |
			tr '\n' ' ')" = '_base.yml other.yml '
	expect_status 0 'remove of a missing route succeeds' \
		aegis_route remove notes
	expect 'remove names the missing route' output_has 'No route: notes'
	mv -- "$host_routes" "$host/moved-routes" || exit 1
	expect_status 0 'remove succeeds without the folder of the routes' \
		aegis_route remove notes
	mv -- "$host/moved-routes" "$host_routes" || exit 1
	expect_status 1 'remove refuses the test address' aegis_route remove ping
	expect_status 1 'remove refuses a path' aegis_route remove ../traefik
}

has_lock_waiter() {
	waiter_tries=100
	until grep -q ": -> FLOCK .*:$(stat -c %i "$1") " /proc/locks; do
		waiter_tries=$((waiter_tries - 1))
		[ "$waiter_tries" -gt 0 ] || return 1
		sleep 0.1
	done
}

test_concurrent_changes() {
	make_host concurrent
	run_step 1.root.sh || exit 1
	aegis_route set old 5000 >/dev/null 2>&1 || exit 1
	expect 'other users cannot open the lock file' test \
		"$(stat -c %a "$host_root/run/aegis-route.lock")" = 600
	conflicts=0
	for round in 1 2 3 4 5; do
		pids=
		for name in a b c d; do
			aegis_route set "$name" 5001 "same-$round.$test_domain" \
				>/dev/null 2>&1 &
			pids="$pids $!"
		done
		successes=0
		for pid in $pids; do
			! wait "$pid" || successes=$((successes + 1))
		done
		[ "$successes" -eq 1 ] || conflicts=$((conflicts + 1))
	done
	expect 'one of four simultaneous routes gets the host' test \
		"$conflicts" -eq 0

	mkfifo "$host/release" || exit 1
	flock "$host_root/run/aegis-route.lock" cat "$host/release" >/dev/null &
	lock_pid=$!
	exec 8>"$host/release"
	(exec 8>&- && aegis_route remove old >/dev/null) &
	remove_pid=$!
	expect 'remove waits for another change' has_lock_waiter \
		"$host_root/run/aegis-route.lock"
	expect 'a waiting remove deletes nothing' test -e "$host_routes/old.yml"
	exec 8>&-
	wait "$lock_pid" "$remove_pid"
	expect 'remove continues after the other change' test ! -e \
		"$host_routes/old.yml"
}

test_listener_warning() {
	make_host listener
	run_step 1.root.sh || exit 1
	free_port=$(pick_free_port) || exit 1
	expect_status 0 'set succeeds without a service' \
		aegis_route set notes "$free_port"
	expect 'set warns when no service listens' output_has \
		"warning: nothing listens on 127.0.0.1:$free_port"
	python3 -I "$repo_root/test/traefik-backend.py" "$free_port" &
	server_pid=$!
	wait_for_port "$free_port" || exit 1
	expect_status 0 'set succeeds with a service' \
		aegis_route set notes "$free_port"
	expect 'set does not warn when a service listens' output_lacks warning
	kill "$server_pid"
	wait "$server_pid" 2>/dev/null

	expect_status 1 'check fails when Traefik does not listen' \
		run_in_host env "AEGIS_TRAEFIK_TEST_PORT=$free_port" \
		"$host_root/usr/local/bin/aegis-route" check
	expect 'check names the missing listener' output_has \
		"nothing listens on 127.0.0.1:$free_port"
	expect 'check names the command for the status' output_has \
		'systemctl status traefik.service'
	expect_status 1 'check fails for an unknown route' aegis_route check other
	expect 'check names the unknown route' output_has 'no route: other'
}

test_set
test_refusals
test_remove
test_concurrent_changes
test_listener_warning
finish_tests
