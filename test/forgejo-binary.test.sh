#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

forgejo_binary=$(command -v forgejo) || {
	if [ -n "${CI:-}" ]; then
		printf 'FAIL: forgejo binary missing (required in CI)\n'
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

server_healthy() {
	curl --silent --fail --noproxy '*' --max-time 5 --output /dev/null \
		"http://127.0.0.1:$http_port/api/healthz"
}

wait_for_server() {
	wait_deadline=$(($(date +%s) + 120))
	until server_healthy; do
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

start_real_forgejo() {
	env -u GITEA_WORK_DIR -u GITEA_CUSTOM -u FORGEJO_WORK_DIR \
		-u FORGEJO_CUSTOM "$host_root/usr/bin/forgejo" \
		--work-path "$host_root/var/lib/forgejo" \
		--config "$host_root/etc/forgejo/app.ini" web \
		>"$host/server.log" 2>&1 &
	server_pid=$!
	wait_for_server
}

pick_free_port() {
	if command -v python3 >/dev/null 2>&1; then
		python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1]); s.close()'
		return 0
	fi
	printf '%s\n' "$((20000 + ($$ * 2 + $1) % 20000))"
}

run_git_http() {
	(
		GIT_TERMINAL_PROMPT=0
		GIT_ASKPASS=$host/git-askpass.sh
		NO_PROXY=127.0.0.1,localhost
		no_proxy=127.0.0.1,localhost
		export GIT_TERMINAL_PROMPT GIT_ASKPASS NO_PROXY no_proxy
		run_isolated_git "$@"
	)
}

seed_live_package_and_repo() {
	test_user=testuser
	test_pass=TestPassword1234
	(umask 077 && printf 'user = "%s:%s"\n' "$test_user" "$test_pass" \
		>"$host/curl-auth") || exit 1
	cat >"$host/git-askpass.sh" <<EOF || exit 1
#!/bin/sh
case \$1 in
	*Username* | *username*) printf '%s\n' "$test_user" ;;
	*) printf '%s\n' "$test_pass" ;;
esac
EOF
	chmod 700 "$host/git-askpass.sh" || exit 1

	env -u GITEA_WORK_DIR -u GITEA_CUSTOM -u FORGEJO_WORK_DIR \
		-u FORGEJO_CUSTOM "$host_root/usr/bin/forgejo" \
		--work-path "$host_root/var/lib/forgejo" \
		--config "$host_root/etc/forgejo/app.ini" \
		admin user create --admin --username "$test_user" \
		--email "$test_user@example.invalid" --password "$test_pass" \
		--must-change-password=false >/dev/null || exit 1

	pkg_content='sample-package-payload-v1'
	printf '%s' "$pkg_content" >"$host/payload.txt"
	pkg_url=http://127.0.0.1:$http_port/api/packages/$test_user/generic/demo/1.0.0/payload.txt
	expect_status 0 'uploads generic package to live Forgejo over HTTP' \
		curl --silent --fail --noproxy '*' -K "$host/curl-auth" \
		--upload-file "$host/payload.txt" "$pkg_url"

	expect_status 0 'creates private repository through Forgejo API' \
		curl --silent --fail --noproxy '*' -K "$host/curl-auth" \
		-H 'Content-Type: application/json' \
		-d '{"name":"sample","private":true}' \
		"http://127.0.0.1:$http_port/api/v1/user/repos"

	mkdir -p "$host/seed-work" || exit 1
	run_isolated_git -C "$host/seed-work" init -q -b main || exit 1
	printf 'hello-restored\n' >"$host/seed-work/README.md"
	run_isolated_git -C "$host/seed-work" add README.md || exit 1
	run_isolated_git -C "$host/seed-work" commit -q -m 'init' || exit 1
	expected_head=$(run_isolated_git -C "$host/seed-work" rev-parse main)
	repo_url=http://127.0.0.1:$http_port/$test_user/sample.git
	expect_status 0 'pushes git repository to live Forgejo over HTTP' \
		run_git_http -C "$host/seed-work" push -q "$repo_url" main
}

test_rendered_config_backup_verify_and_restore() {
	make_host binary
	ln -sf "$forgejo_binary" "$host_root/usr/bin/forgejo" || exit 1
	mkdir -p "$host_root/var/lib/forgejo" "$host_root/var/log/forgejo" \
		"$host/backup" || exit 1
	http_port=$(pick_free_port 0) || exit 1
	first_port=$http_port
	other_port=$(pick_free_port 1) || exit 1
	while [ "$other_port" -eq "$first_port" ]; do
		other_port=$(pick_free_port 1) || exit 1
	done
	write_instance_env "HTTP_PORT=$http_port" "BACKUP_DIR=$host/backup"
	expect_status 0 'configure succeeds with real forgejo secret generator' \
		aegis_forgejo configure
	checksums_before=$(secret_checksums)
	rendered_before=$(cat "$host_root/etc/forgejo/app.ini")

	if start_real_forgejo; then
		pass 'Forgejo starts with rendered app.ini and passes /api/healthz'
	else
		fail 'Forgejo starts with rendered app.ini and passes /api/healthz'
		print_server_logs
	fi
	seed_live_package_and_repo
	stop_server

	expect_status 0 'app.ini matches rendered template after startup' \
		run_job render-app-ini.sh --check
	expect 'Forgejo leaves app.ini unmodified on startup' test \
		"$(cat "$host_root/etc/forgejo/app.ini")" = "$rendered_before"
	expect 'Forgejo leaves secret files unchanged' test "$(secret_checksums)" = \
		"$checksums_before"
	expect_status 0 'configure --check passes after startup' \
		aegis_forgejo configure --check
	expect 'Forgejo initializes sqlite database under WORK_PATH' test -s \
		"$host_root/var/lib/forgejo/data/forgejo.db"

	expect_status 0 'backup.sh creates archive of live Forgejo instance' \
		run_job backup.sh
	archive=$(find "$host/backup" -maxdepth 1 -type f -name 'forgejo-*.tar.zst')
	expect 'backup archive exists' test -f "$archive"
	expect_status 0 'restore --verify passes on real Forgejo backup' \
		aegis_forgejo restore --verify "$archive"

	rm -rf -- "$host_root/var/lib/forgejo" "$host_root/etc/forgejo"
	mkdir -p "$host_root/var/lib/forgejo" || exit 1
	write_instance_env "HTTP_PORT=$other_port" "BACKUP_DIR=$host/backup"
	expect_status 0 'second instance configures fresh secrets and DB' \
		aegis_forgejo configure
	http_port=$other_port
	if start_real_forgejo; then
		pass 'second Forgejo instance starts before restore overwrite'
	else
		fail 'second Forgejo instance starts before restore overwrite'
		print_server_logs
	fi
	stop_server
	http_port=$first_port

	expect_status 0 'restore replaces second instance from archive' \
		aegis_forgejo restore "$archive"
	expect 'restored secrets match original instance' test \
		"$(secret_checksums)" = "$checksums_before"

	if start_real_forgejo; then
		pass 'restored Forgejo instance starts cleanly and passes /api/healthz'
	else
		fail 'restored Forgejo instance starts cleanly and passes /api/healthz'
		print_server_logs
	fi

	restored_pkg=$(curl --silent --fail --noproxy '*' -K "$host/curl-auth" \
		"$pkg_url") || restored_pkg=
	expect 'restored Forgejo serves identical generic package over HTTP' test \
		"$restored_pkg" = "$pkg_content"
	anon_code=$(curl --silent --noproxy '*' -o /dev/null -w '%{http_code}' \
		"$pkg_url") || anon_code=
	expect 'restored Forgejo still requires authentication for package reads' \
		test "$anon_code" = 401
	expect_status 0 'restored Forgejo serves git clone over HTTP' \
		run_git_http clone -q "$repo_url" "$host/restored-clone"
	expect 'cloned repository head matches original commit' test \
		"$(run_isolated_git -C "$host/restored-clone" rev-parse HEAD)" = "$expected_head"
	expect 'cloned repository content matches original file' test \
		"$(cat "$host/restored-clone/README.md")" = hello-restored
	stop_server
}

test_rendered_config_backup_verify_and_restore
finish_tests
