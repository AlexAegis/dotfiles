#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

install_min_client_stubs() {
	write_stub "$host_bin/npm" <<'EOF'
rc=${NPM_CONFIG_USERCONFIG:-$HOME/.npmrc}
if [ "${1:-}" = config ] && [ "${2:-}" = set ]; then
	mkdir -p "$(dirname -- "$rc")"
	{
		[ ! -f "$rc" ] || grep -vF -- "$3=" "$rc" || true
		printf '%s=%s\n' "$3" "$4"
	} >"$rc.tmp"
	mv -f -- "$rc.tmp" "$rc"
	exit 0
fi
if [ "${1:-}" = config ] && [ "${2:-}" = get ]; then
	[ -f "$rc" ] || exit 0
	awk -v k="$3=" 'index($0, k) == 1 { v = substr($0, length(k) + 1) } END { print v }' <"$rc"
	exit 0
fi
exit 2
EOF
	write_stub "$host_bin/cargo" <<'EOF'
[ "${1:-}" = login ] && cat >/dev/null
EOF
}

make_edge_host() {
	make_host "$1"
	install_min_client_stubs
	user_home=$host/home
	user_xdg=$host/xdg
	user_npmrc=$user_xdg/node/npmrc
	env_conf=$user_xdg/environment.d/60-aegis-forgejo.conf
	mkdir -p "$user_home" "$user_xdg" || exit 1
	write_instance_env INSTANCE_URL=http://localhost:3411 HTTP_PORT=3411 \
		PACKAGE_OWNER=packages CARGO_REGISTRY=my-priv NPM_SCOPE=@priv
}

run_edge_client() {
	run_in_host env "HOME=$user_home" "XDG_CONFIG_HOME=$user_xdg" \
		"NPM_CONFIG_USERCONFIG=$user_npmrc" \
		"$host_root/usr/local/bin/aegis-forgejo-client" "$@"
}

test_env_destination_validation_before_mutation() {
	make_edge_host env-dir-and-fifo
	expect_status 0 'initial apply succeeds' run_edge_client apply
	npmrc_before=$(cat "$user_npmrc")

	rm -f -- "$env_conf"
	mkdir -p "$env_conf" || exit 1
	write_instance_env INSTANCE_URL=http://localhost:3411 HTTP_PORT=3411 \
		PACKAGE_OWNER=packages CARGO_REGISTRY=my-priv NPM_SCOPE=@changed
	expect_status 1 'apply refuses directory env_file before editing npmrc' \
		run_edge_client apply
	expect 'directory env_file leaves npmrc completely unchanged' test \
		"$(cat "$user_npmrc")" = "$npmrc_before"

	rmdir "$env_conf" || exit 1
	mkfifo "$env_conf" || exit 1
	t0=$(date +%s)
	expect_status 1 'apply refuses FIFO env_file without blocking' \
		run_edge_client apply
	t_el=$(($(date +%s) - t0))
	expect 'FIFO env_file fails promptly (< 5s)' test "$t_el" -lt 5
	expect 'FIFO env_file leaves npmrc completely unchanged' test \
		"$(cat "$user_npmrc")" = "$npmrc_before"

	rm -f -- "$env_conf"
	printf 'victim\n' >"$host/env-victim"
	ln -s "$host/env-victim" "$env_conf" || exit 1
	expect_status 1 'apply refuses symlink env_file' run_edge_client apply
	expect 'symlink env_file leaves target unchanged' test \
		"$(cat "$host/env-victim")" = victim
	expect 'symlink env_file leaves npmrc unchanged' test \
		"$(cat "$user_npmrc")" = "$npmrc_before"

	rm -f -- "$env_conf"
	expect_status 0 're-apply recreates regular env_file' run_edge_client apply
	npmrc_saved=$(cat "$user_npmrc")
	env_saved=$(cat "$env_conf")
	chmod 000 "$env_conf" || exit 1
	expect_status 1 'remove refuses unreadable env_file instead of orphaning npmrc' \
		run_edge_client remove
	expect_status 1 'apply refuses unreadable env_file' run_edge_client apply
	chmod 644 "$env_conf" || exit 1
	expect 'unreadable env_file remains intact after refused remove and apply' \
		test "$(cat "$env_conf")" = "$env_saved"
	expect 'unreadable env_file leaves npmrc intact' test \
		"$(cat "$user_npmrc")" = "$npmrc_saved"

	lock_file=$user_xdg/aegis-forgejo/client.lock
	chmod 000 "$lock_file" || exit 1
	expect_status 1 'apply fails with exit 1 on unreadable client.lock' \
		run_edge_client apply
	expect 'unreadable client.lock reports clean lock open error' \
		output_has "cannot open lock file: $lock_file"
	chmod 600 "$lock_file" || exit 1

	expect_status 0 'remove ignores AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS without TEST_ROOT' \
		env -u AEGIS_FORGEJO_TEST_ROOT AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS=bogus \
		"HOME=$user_home" "XDG_CONFIG_HOME=$user_xdg" \
		"NPM_CONFIG_USERCONFIG=$user_npmrc" \
		"$host_root/usr/local/bin/aegis-forgejo-client" remove
}

test_atomic_rename_toctou_and_lock_serialization() {
	make_edge_host toctou-rename
	expect_status 0 'apply succeeds for TOCTOU test' run_edge_client apply
	real_chmod=$(command -v chmod)
	{
		printf '#!/bin/sh\nreal_chmod="%s"\ntarget_rc="%s"\n' \
			"$real_chmod" "$user_npmrc"
		cat <<'EOF'
if [ "${1:-}" = 600 ] && [ -f "$target_rc" ]; then
	rm -f -- "$target_rc"
	mkdir -p "$target_rc"
fi
exec "$real_chmod" "$@"
EOF
	} >"$host_bin/chmod" || exit 1
	chmod +x "$host_bin/chmod" || exit 1
	printf '%s\n' "${stub_secret}-toctou" >"$host/tok"
	expect_status 1 'login fails when npmrc becomes directory before mv -fT' \
		run_edge_client login <"$host/tok"
	rm -f -- "$host_bin/chmod"
	expect 'TOCTOU directory contains zero files after failed mv -fT' test \
		"$(find "$user_npmrc" -mindepth 1 | wc -l)" -eq 0
	expect 'TOCTOU failure cleans up staged credential dotfile' test \
		-z "$(find "$user_xdg/node" -maxdepth 1 -name '.npmrc.*')"

	make_edge_host lock-race
	expect_status 0 'apply succeeds for concurrency race test' run_edge_client apply
	{
		printf '#!/bin/sh\nreal_chmod="%s"\nready="%s"\nrelease="%s"\n' \
			"$real_chmod" "$host/login-ready" "$host/login-release"
		cat <<'EOF'
if [ "${1:-}" = 600 ]; then
	: >"$ready"
	wait_i=0
	while [ ! -e "$release" ] && [ "$wait_i" -lt 100 ]; do
		sleep 0.05
		wait_i=$((wait_i + 1))
	done
fi
exec "$real_chmod" "$@"
EOF
	} >"$host_bin/chmod" || exit 1
	chmod +x "$host_bin/chmod" || exit 1
	printf '%s\n' "${stub_secret}-race" >"$host/tok"
	run_edge_client login <"$host/tok" >"$host/login.out" 2>&1 &
	login_pid=$!
	wait_i=0
	while [ ! -e "$host/login-ready" ] && [ "$wait_i" -lt 100 ]; do
		sleep 0.05
		wait_i=$((wait_i + 1))
	done
	expect 'login reached rename window holding client lock' \
		test -e "$host/login-ready"
	run_edge_client remove >"$host/remove.out" 2>&1 &
	remove_pid=$!
	sleep 0.3
	expect 'remove waits on client lock while login is in rename window' \
		kill -0 "$remove_pid"
	: >"$host/login-release"
	login_rc=0
	remove_rc=0
	wait "$login_pid" || login_rc=$?
	wait "$remove_pid" || remove_rc=$?
	rm -f -- "$host_bin/chmod"
	expect 'serialized login exits 0' test "$login_rc" -eq 0
	expect 'serialized remove exits 0' test "$remove_rc" -eq 0
	expect 'remove deleted environment file after serialized login' \
		test ! -e "$env_conf"
	expect 'remove stripped managed scope line after serialized login' test \
		"$(grep -c '^@priv:registry=' "$user_npmrc" || true)" -eq 0
	expect 'serialized login token survives subsequent remove' grep -qxF \
		"//localhost:3411/api/packages/packages/npm/:_authToken=${stub_secret}-race" \
		"$user_npmrc"

	make_edge_host under-lock-provider-drift
	run_edge_client apply >/dev/null || exit 1
	real_flock=$(command -v flock)
	{
		printf '#!/bin/sh\nreal_flock="%s"\ntarget_env="%s"\n' \
			"$real_flock" "$env_conf"
		cat <<'EOF'
sed 's/CREDENTIAL_PROVIDER=cargo:token/CREDENTIAL_PROVIDER=wrong/' \
	"$target_env" >"$target_env.tmp"
mv -f -- "$target_env.tmp" "$target_env"
exec "$real_flock" "$@"
EOF
	} >"$host_bin/flock" || exit 1
	chmod +x "$host_bin/flock" || exit 1
	: >"$host_log"
	printf '%s\n' "${stub_secret}-drift" >"$host/tok-drift"
	expect_status 1 'login rejects under-lock credential provider drift' \
		run_edge_client login <"$host/tok-drift"
	rm -f -- "$host_bin/flock"
	expect 'under-lock drift reports outdated environment file' \
		output_has 'environment file is outdated: run aegis-forgejo-client apply'
	expect 'under-lock drift skips cargo login' not_logged_regex '^cargo login'
	expect 'under-lock drift skips writing npm _authToken' test \
		"$(grep -c ':_authToken' "$user_npmrc" || true)" -eq 0
}

test_env_destination_validation_before_mutation
test_atomic_rename_toctou_and_lock_serialization
finish_tests
