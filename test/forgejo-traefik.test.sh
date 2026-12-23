#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-binary-helpers.sh
. "$(dirname -- "$0")/forgejo-binary-helpers.sh"
# shellcheck source=traefik-server-helpers.sh
. "$(dirname -- "$0")/traefik-server-helpers.sh"

for needed_program in forgejo traefik npm cargo; do
	command -v "$needed_program" >/dev/null 2>&1 && continue
	if [ -n "${CI:-}" ]; then
		printf 'FAIL: %s missing (required in CI)\n' "$needed_program"
		exit 1
	fi
	printf 'skipped: no %s\n' "$needed_program"
	exit 0
done
forgejo_binary=$(command -v forgejo)
traefik_binary=$(command -v traefik)
upload_hold_seconds=65

helper_pids=
stop_all() {
	stop_server
	for helper_pid in $helper_pids; do
		stop_process "$helper_pid"
	done
}
trap 'trap "" HUP INT TERM; stop_all; rm -rf -- "${scratch:?}"' EXIT

install_traefik() {
	traefik_module=$repo_root/modules/traefik
	test_domain=$(cat "$traefik_module/resources/domain") || exit 1
	host_routes=$host_root/etc/traefik/routes
	AEGIS_TRAEFIK_TEST_ROOT=$host_root
	https_port=$(pick_free_port 0) || exit 1
	AEGIS_TRAEFIK_TEST_PORT=$https_port
	export AEGIS_TRAEFIK_TEST_ROOT AEGIS_TRAEFIK_TEST_PORT
	run_in_dir "$traefik_module" run_in_host sh ./1.root.sh || exit 1
	make_certificate 60
	serve_certificate 60
	CURL_CA_BUNDLE=$host/certificate-60.txt
	export CURL_CA_BUNDLE
	write_test_settings
}

start_tunnel() {
	python3 -I "$repo_root/test/forgejo-tunnel.py" "$1" "$2" \
		"$upload_hold_seconds" &
	helper_pids="$helper_pids $!"
	wait_for_port "$1" || exit 1
}

start_servers() {
	start_traefik
	helper_pids="$helper_pids $traefik_pid"
	tunnel_port=$(pick_free_port 2) || exit 1
	start_tunnel "$tunnel_port" "$https_port"

	default_port=$(pick_free_port 4) || exit 1
	sed -e 's|readTimeout: 0|idleTimeout: 180s|' \
		-e "s|127\.0\.0\.1:$https_port|127.0.0.1:$default_port|" \
		-e 's|/acme\.json|/acme-default.json|' \
		"$host/traefik.yml" >"$host/default-timeout.yml" || exit 1
	expect 'the second Traefik differs in three settings' test \
		"$(diff "$host/traefik.yml" "$host/default-timeout.yml" |
			grep -c '^>')" -eq 3
	start_traefik default-timeout "$default_port"
	helper_pids="$helper_pids $traefik_pid"
	default_tunnel_port=$(pick_free_port 6) || exit 1
	start_tunnel "$default_tunnel_port" "$default_port"

	if start_real_forgejo; then
		pass 'Forgejo starts with an https address'
	else
		fail 'Forgejo starts with an https address'
		print_server_logs
	fi
}

test_configuration() {
	expect_status 0 'configure succeeds with the installed aegis-route' \
		aegis_forgejo configure
	start_servers
	expect_status 0 'the route leads to Forgejo' \
		run_in_host "$host_root/usr/local/bin/aegis-route" check --wait forgejo
	expect_status 0 'setup succeeds with an https address' \
		aegis_forgejo setup --no-prompt
	aegis_forgejo status >"$command_output" 2>/dev/null
	expect 'status reports a valid route' grep -qxF 'valid: route forgejo' \
		"$command_output"
	curl --silent --proxy "http://127.0.0.1:$tunnel_port" --dump-header - \
		--output /dev/null "$instance_url/user/login" >"$command_output"
	expect 'the login page sets its cookies only for https' test \
		"$(grep -ic '^set-cookie:' "$command_output")" -eq \
		"$(grep -ic '^set-cookie:.*; *secure' "$command_output")"
	expect 'the login page sets a cookie' grep -qi '^set-cookie:' \
		"$command_output"
}

create_repository() {
	(umask 077 && printf 'header = "Authorization: token %s"\n' "$api_token" \
		>"$host/curl-auth") || exit 1
	curl --silent --fail --noproxy '*' -K "$host/curl-auth" \
		--output /dev/null -H 'Content-Type: application/json' \
		-d "{\"name\":\"$1\",\"private\":true}" \
		"http://127.0.0.1:$http_port/api/v1/orgs/packages/repos" || exit 1
}

run_remote_git() {
	git_tunnel_port=$1
	shift
	run_git_http -c "http.proxy=http://127.0.0.1:$git_tunnel_port" \
		-c "http.sslCAInfo=$host/certificate-60.txt" "$@"
}

push_large_commit() {
	push_status=0
	push_start=$(date +%s)
	run_remote_git "$2" -C "$host/work-$1" push -q "$instance_url/packages/$1.git" \
		main >"$host/push-$1.log" 2>&1 || push_status=$?
	printf '%s %s\n' "$push_status" "$(($(date +%s) - push_start))" \
		>"$host/push-$1.result"
}

start_large_pushes() {
	api_token=$(sed 's/^ENC:forgejo-api://' \
		"$host_root/etc/credstore.encrypted/aegis-forgejo-api") || exit 1
	(umask 077 && printf '#!/bin/sh\nprintf "%%s\\n" "%s"\n' "$api_token" \
		>"$host/git-askpass.sh") || exit 1
	chmod 700 "$host/git-askpass.sh" || exit 1
	for repository in unlimited limited; do
		create_repository "$repository"
		work_dir=$host/work-$repository
		run_isolated_git init -q -b main "$work_dir" || exit 1
		run_isolated_git -C "$work_dir" commit -q --allow-empty -m first ||
			exit 1
	done
	expect_status 0 'a small push succeeds' run_remote_git "$tunnel_port" \
		-C "$host/work-unlimited" push -q "$instance_url/packages/unlimited.git" \
		main
	expect_status 0 'a small push succeeds with the default time limit' \
		run_remote_git "$default_tunnel_port" -C "$host/work-limited" push -q \
		"$instance_url/packages/limited.git" main
	for repository in unlimited limited; do
		work_dir=$host/work-$repository
		head -c 3145728 /dev/urandom >"$work_dir/random" || exit 1
		run_isolated_git -C "$work_dir" add random || exit 1
		run_isolated_git -C "$work_dir" commit -q -m second || exit 1
	done
	push_large_commit unlimited "$tunnel_port" &
	unlimited_pid=$!
	push_large_commit limited "$default_tunnel_port" &
	limited_pid=$!
	helper_pids="$helper_pids $unlimited_pid $limited_pid"
}

test_large_pushes() {
	wait "$unlimited_pid" "$limited_pid"
	read -r push_status push_seconds <"$host/push-unlimited.result"
	expect "an upload of $push_seconds seconds takes more than a minute" test \
		"$push_seconds" -ge "$upload_hold_seconds"
	expect 'a push succeeds when its upload takes more than a minute' test \
		"$push_status" -eq 0
	sed 's/^/    /' "$host/push-unlimited.log"
	expect 'Forgejo has the pushed commit' test \
		"$(run_remote_git "$tunnel_port" ls-remote \
			"$instance_url/packages/unlimited.git" refs/heads/main |
			cut -f 1)" = \
		"$(run_isolated_git -C "$host/work-unlimited" rev-parse main)"
	read -r push_status push_seconds <"$host/push-limited.result"
	expect "the default time limit ends such a push ($push_seconds seconds)" \
		test "$push_status" -ne 0
}

run_tunneled() {
	client_runner=$1
	shift
	"$client_runner" env "https_proxy=http://127.0.0.1:$tunnel_port" \
		"HTTPS_PROXY=http://127.0.0.1:$tunnel_port" \
		"NODE_EXTRA_CA_CERTS=$host/certificate-60.txt" \
		"CARGO_HTTP_CAINFO=$host/certificate-60.txt" "$@"
}

prepare_client() {
	client_home=$host/client-home
	client_xdg=$host/client-xdg
	client_npmrc=$client_xdg/node/npmrc
	client_cargo_home=$host/cargo-home
	mkdir -p "$client_home" "$client_xdg" "$client_cargo_home" \
		"$host/npm-package" "$host/npm-user" "$host/crate/src" \
		"$host/crate-user/src" || exit 1
	write_stub "$host_bin/sudo" <<'EOF'
while [ "$1" != -- ]; do
	shift
done
shift
exec "$@"
EOF
	expect_status 0 'apply --auto-login sets up npm and cargo' \
		run_tunneled run_client_env \
		"$host_root/usr/local/bin/aegis-forgejo-client" apply --auto-login \
		</dev/null
	expect_status 0 'the client check succeeds' run_client_env \
		"$host_root/usr/local/bin/aegis-forgejo-client" check
}

test_npm() {
	printf '{"name":"@priv/hello","version":"1.0.0","license":"UNLICENSED"}\n' \
		>"$host/npm-package/package.json"
	expect_status 0 'npm publish succeeds through Traefik' \
		run_in_dir "$host/npm-package" run_tunneled run_with_applied_env npm publish
	printf '{"name":"user","version":"1.0.0","dependencies":{"@priv/hello":"1.0.0"}}\n' \
		>"$host/npm-user/package.json"
	expect_status 0 'npm install succeeds through Traefik' \
		run_in_dir "$host/npm-user" run_tunneled run_with_applied_env npm install \
		--offline=false
	resolved_url=$(jq -r '.packages["node_modules/@priv/hello"].resolved' \
		"$host/npm-user/package-lock.json")
	case $resolved_url in
		"$instance_url"/api/packages/packages/npm/*)
			pass 'the lockfile of npm has the https address'
			;;
		*) fail "the lockfile of npm has the https address ($resolved_url)" ;;
	esac
}

test_cargo() {
	printf '[package]\nname = "priv-hello"\nversion = "0.1.0"\nedition = "2021"\ndescription = "test"\nlicense = "MIT"\npublish = ["private"]\n' \
		>"$host/crate/Cargo.toml"
	printf 'pub const WORD: &str = "word-of-the-crate";\n' >"$host/crate/src/lib.rs"
	expect_status 0 'cargo publish succeeds through Traefik' \
		run_in_dir "$host/crate" run_tunneled run_with_applied_env cargo publish \
		--registry private --allow-dirty
	printf '[package]\nname = "user"\nversion = "0.1.0"\nedition = "2021"\n[dependencies]\npriv-hello = { version = "0.1", registry = "private" }\n' \
		>"$host/crate-user/Cargo.toml"
	printf 'fn main() { println!("{}", priv_hello::WORD); }\n' \
		>"$host/crate-user/src/main.rs"
	expect_status 0 'cargo run succeeds with a crate from Traefik' \
		run_in_dir "$host/crate-user" run_tunneled run_with_applied_env cargo run --quiet
	expect 'the program prints the word of the crate' output_has \
		word-of-the-crate
	expect 'the lockfile of cargo has the https address' grep -qF \
		"sparse+$instance_url/api/packages/packages/cargo/" \
		"$host/crate-user/Cargo.lock"
}

make_host traefik
rm -f -- "$host_bin/curl"
ln -sf "$forgejo_binary" "$host_root/usr/bin/forgejo" || exit 1
mkdir -p "$host_root/var/lib/forgejo" "$host_root/var/log/forgejo" \
	"$host/backup" || exit 1
install_traefik
http_port=$(pick_free_port 8) || exit 1
instance_url=https://code.$test_domain
write_instance_env "INSTANCE_URL=$instance_url" "HTTP_PORT=$http_port" \
	ADMIN_NAME=forge_admin ADMIN_EMAIL=admin@example.invalid \
	PACKAGE_OWNER=packages MIRROR_OWNER=mirrors CARGO_REGISTRY=private \
	NPM_SCOPE=@priv "BACKUP_DIR=$host/backup"
test_configuration
start_large_pushes
prepare_client
test_npm
test_cargo
test_large_pushes
finish_tests
