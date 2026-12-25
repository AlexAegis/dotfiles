# shellcheck shell=sh

: "${host:=}" "${host_root:=}" "${http_port:=}"
: "${client_home:=}" "${client_xdg:=}" "${client_npmrc:=}" "${client_cargo_home:=}"

server_pid=

stop_server() {
	[ -n "$server_pid" ] || return 0
	kill "$server_pid" 2>/dev/null || true
	wait "$server_pid" 2>/dev/null || true
	server_pid=
}

secret_checksums() {
	cksum "$host_root"/etc/forgejo/secrets/*
}

snapshot_forgejo_work() {
	find "$host_root/var/lib/forgejo" -printf '%p %y %m %s %i %T@ %C@\n' |
		LC_ALL=C sort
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
	python3 -I -c 'import os, select, socket, sys
test_shell = os.pidfd_open(int(sys.argv[1]))
reservation = socket.socket()
reservation.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
reservation.bind(("127.0.0.1", 0))
print(reservation.getsockname()[1], flush=True)
if os.fork() == 0:
    os.setsid()
    os.close(1)
    select.select([test_shell], [], [])' "$$"
}

use_api_token_as_github_token() {
	api_credential=$host_root/etc/credstore.encrypted/aegis-forgejo-api
	sed 's/^ENC:forgejo-api:/ENC:forgejo-github:/' "$api_credential" \
		>"${api_credential%-api}-github" || exit 1
	chmod 400 "${api_credential%-api}-github" || exit 1
	AEGIS_FORGEJO_TEST_GITHUB_API_URL=http://127.0.0.1:$http_port/api/v1
	NO_PROXY=127.0.0.1,localhost
	no_proxy=127.0.0.1,localhost
	export AEGIS_FORGEJO_TEST_GITHUB_API_URL NO_PROXY no_proxy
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

run_client_env() {
	run_in_host env "RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}" \
		"HOME=$client_home" "XDG_CONFIG_HOME=$client_xdg" \
		"NPM_CONFIG_USERCONFIG=$client_npmrc" \
		"NPM_CONFIG_CACHE=$host/npm-cache" \
		"CARGO_HOME=$client_cargo_home" \
		CARGO_TERM_COLOR=never \
		NO_PROXY=127.0.0.1,localhost no_proxy=127.0.0.1,localhost \
		"$@"
}

run_with_applied_env() {
	(
		applied_conf=$client_xdg/environment.d/60-aegis-forgejo.conf
		while IFS='=' read -r k v; do
			case $k in
				AEGIS_FORGEJO_URL | CARGO_REGISTRIES_*)
					: "$v"
					eval "$k=\$v"
					export "${k?}"
					;;
			esac
		done <"$applied_conf"
		run_client_env "$@"
	)
}
