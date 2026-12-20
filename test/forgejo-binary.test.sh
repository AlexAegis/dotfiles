#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

forgejo_binary=$(command -v forgejo) || {
	if [ -n "${CI:-}" ]; then
		printf 'FAIL: no forgejo binary, which CI must install\n'
		exit 1
	fi
	printf 'skipped: no forgejo binary\n'
	exit 0
}

server_pid=
stop_server() {
	[ -n "$server_pid" ] || return 0
	kill "$server_pid" 2>/dev/null || true
	wait "$server_pid" 2>/dev/null || true
	server_pid=
}
trap 'trap "" HUP INT TERM; stop_server; rm -rf -- "${scratch:?}"' EXIT

secret_checksums() {
	cksum "$host_root"/etc/forgejo/secrets/*
}

server_answers() {
	curl --silent --fail --noproxy '*' --max-time 5 --output /dev/null \
		"http://127.0.0.1:$http_port/api/healthz"
}

wait_for_server() {
	wait_deadline=$(($(date +%s) + 120))
	until server_answers; do
		kill -0 "$server_pid" 2>/dev/null || return 1
		[ "$(date +%s)" -lt "$wait_deadline" ] || return 1
		sleep 1
	done
}

print_server_logs() {
	for server_log in "$host/server.log" \
		"$host_root/var/log/forgejo/forgejo.log"; do
		[ ! -e "$server_log" ] || tail -n 40 "$server_log" | sed 's/^/    /'
	done
}

test_rendered_configuration_starts_the_server() {
	make_host binary
	ln -sf "$forgejo_binary" "$host_root/usr/bin/forgejo" || exit 1
	mkdir -p "$host_root/var/lib/forgejo" "$host_root/var/log/forgejo" || exit 1
	http_port=$((20000 + $$ % 20000))
	write_instance_env "HTTP_PORT=$http_port"
	expect_status 0 'configure passes with the secret generator of Forgejo' \
		aegis_forgejo configure
	checksums_before=$(secret_checksums)
	rendered_before=$(cat "$host_root/etc/forgejo/app.ini")

	env -u GITEA_WORK_DIR -u GITEA_CUSTOM -u FORGEJO_WORK_DIR \
		-u FORGEJO_CUSTOM "$host_root/usr/bin/forgejo" \
		--work-path "$host_root/var/lib/forgejo" \
		--config "$host_root/etc/forgejo/app.ini" web \
		>"$host/server.log" 2>&1 &
	server_pid=$!
	if wait_for_server; then
		pass 'Forgejo starts with the rendered app.ini and answers /api/healthz'
	else
		fail 'Forgejo starts with the rendered app.ini and answers /api/healthz'
		print_server_logs
	fi
	stop_server

	expect_status 0 'app.ini equals the render after the start' \
		run_job render-app-ini.sh --check
	expect 'Forgejo wrote nothing into app.ini' test \
		"$(cat "$host_root/etc/forgejo/app.ini")" = "$rendered_before"
	expect 'Forgejo kept each secret file' test "$(secret_checksums)" = \
		"$checksums_before"
	expect_status 0 'configure --check passes after the start' \
		aegis_forgejo configure --check
	expect 'Forgejo created its database in the work path of app.ini' test -s \
		"$host_root/var/lib/forgejo/data/forgejo.db"
}

test_rendered_configuration_starts_the_server
finish_tests
