# shellcheck shell=sh

: "${scratch:?}" "${release_user:?}"
: "${host:=}" "${host_root:=}" "${host_bin:=}" "${http_port:=}"

if ! forgejo_binary=$(command -v forgejo); then
	if [ -n "${CI:-}" ]; then
		printf 'FAIL: forgejo binary missing (required in CI)\n'
		exit 1
	fi
	printf 'skipped: no forgejo binary\n'
	exit 0
fi

trap 'trap "" HUP INT TERM; stop_server; rm -rf -- "${scratch:?}"' EXIT

start_forgejo_or_exit() {
	if ! start_real_forgejo; then
		print_server_logs
		exit 1
	fi
}

save_login() {
	(umask 077 && printf 'header = "Authorization: token %s"\n' "$2" \
		>"$host/login-$1") || exit 1
}

api_status() {
	api_login=$1
	api_method=$2
	api_path=$3
	shift 3
	curl --silent --noproxy '*' -K "$host/login-$api_login" -X "$api_method" \
		-H 'Content-Type: application/json' -o "$host/api-answer" \
		-w '%{http_code}' "$@" "http://127.0.0.1:$http_port/api/$api_path" ||
		true
}

expect_api() {
	expect "$1" test "$(
		shift 2
		api_status "$@"
	)" = "$2"
}

save_release_logins() {
	read_token=$(cat "$(release_file read)") || exit 1
	release_token=$(cat "$(release_file publish)") || exit 1
	save_login "${1}read" "$read_token"
	save_login "${1}publish" "$release_token"
}

make_instance() {
	make_host release
	rm -f -- "$host_bin/curl"
	ln -sf "$forgejo_binary" "$host_root/usr/bin/forgejo" || exit 1
	mkdir -p "$host_root/var/lib/forgejo" "$host_root/var/log/forgejo" \
		"$host/backup" || exit 1
	http_port=$(pick_free_port 0) || exit 1
	write_instance_env "INSTANCE_URL=http://localhost:$http_port" \
		"HTTP_PORT=$http_port" ADMIN_NAME=forge_admin \
		ADMIN_EMAIL=admin@example.invalid PACKAGE_OWNER=packages \
		MIRROR_OWNER=mirrors "CARGO_REGISTRY=$1" NPM_SCOPE=@priv \
		"RELEASE_USER=$release_user" "BACKUP_DIR=$host/backup"
	write_user_lookup
	seed_user_lookup
	aegis_forgejo configure >/dev/null || exit 1
	start_forgejo_or_exit
	expect_status 0 'setup makes the release account' setup_account
	: >"$host/login-anonymous"
	save_login admin "$(sed 's/^ENC:forgejo-api://' \
		"$host_root/etc/credstore.encrypted/aegis-forgejo-api")"
	save_release_logins ''
	make_release_user
	apply_client_settings "$http_port"
}
