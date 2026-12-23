#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

install_autologin_stubs() {
	write_stub "$host_bin/npm" <<'EOF'
rc=${NPM_CONFIG_USERCONFIG:-$HOME/.npmrc}
if [ "${1:-}" = config ] && [ "${2:-}" = set ]; then
	key=$3
	val=$4
	mkdir -p "$(dirname -- "$rc")"
	{
		[ ! -f "$rc" ] || grep -vF -- "$key=" "$rc" || true
		printf '%s=%s\n' "$key" "$val"
	} >"$rc.tmp"
	mv -f -- "$rc.tmp" "$rc"
	exit 0
fi
exit 2
EOF
	write_stub "$host_bin/cargo" <<'EOF'
if [ "${1:-}" = login ] && [ "${2:-}" = --registry ]; then
	reg=$3
	tok=$(cat)
	env_key=$(printf '%s' "$reg" | LC_ALL=C tr '[:lower:]-' '[:upper:]_')
	eval "idx=\${CARGO_REGISTRIES_${env_key}_INDEX:-}"
	eval "prov=\${CARGO_REGISTRIES_${env_key}_CREDENTIAL_PROVIDER:-}"
	[ -n "$idx" ] && [ "$prov" = cargo:token ] || exit 1
	ch=${CARGO_HOME:-$HOME/.cargo}
	mkdir -p "$ch"
	printf '[registries.%s]\ntoken = "%s"\n' "$reg" "$tok" \
		>"$ch/credentials.toml"
	printf '%s|%s\n' "$reg" "$tok" >>"$stub_host/stubs/cargo-logins"
	exit 0
fi
exit 2
EOF
	write_stub "$host_bin/sudo" <<'EOF'
noninteractive=0
while [ "$#" -gt 0 ]; do
	case $1 in
		-n)
			noninteractive=1
			shift
			;;
		--)
			shift
			break
			;;
		*) break ;;
	esac
done
if [ "${1:-}" = true ]; then
	printf 'sudo: true is not allowed\n' >&2
	exit 1
fi
if [ "$noninteractive" -eq 1 ] &&
	[ "$(stub_value sudo-n-status 0)" -ne 0 ]; then
	printf 'sudo: a password is required\n' >&2
	exit 1
fi
exec "$@"
EOF
}

make_autologin_host() {
	make_host "$1"
	install_autologin_stubs
	mkdir -p "$host/backup" "$host/home" "$host/xdg" "$host/cargo" || exit 1
	user_home=$host/home
	user_xdg=$host/xdg
	user_npmrc=$user_xdg/node/npmrc
	user_cargo=$host/cargo
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		ADMIN_NAME=forge-admin ADMIN_EMAIL=admin@mail.test \
		PACKAGE_OWNER=packages MIRROR_OWNER=mirrors \
		CARGO_REGISTRY=aegis NPM_SCOPE=@aegis "BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	seed_valid_setup_stubs forge-admin packages mirrors
	set_stub generated-token "${stub_secret}-auto-tok-1"
	: >"$host_log"
}

run_client() {
	run_in_host env "HOME=$user_home" "XDG_CONFIG_HOME=$user_xdg" \
		"NPM_CONFIG_USERCONFIG=$user_npmrc" "CARGO_HOME=$user_cargo" \
		"$host_root/usr/local/bin/aegis-forgejo-client" "$@"
}

test_autologin_initial_and_idempotent() {
	make_autologin_host initial
	expect_status 0 'apply --auto-login mints and stores npm and cargo tokens' \
		run_client apply --auto-login </dev/null
	expect 'auto-login invoked sudo token publish without sudo -n true' \
		grep -qF "sudo -n -- $host_root/usr/local/bin/aegis-forgejo token publish" \
		"$host_log"
	expect 'auto-login never calls sudo -n true' \
		not_logged_regex '^sudo -n true'
	expect 'auto-login wrote mode 600 npmrc' \
		test "$(stat -c %a "$user_npmrc")" = 600
	expect 'auto-login wrote npm _authToken' grep -qxF \
		"//forge.test:3411/api/packages/packages/npm/:_authToken=${stub_secret}-auto-tok-1" \
		"$user_npmrc"
	expect 'auto-login wrote cargo credentials.toml token' grep -qxF \
		"token = \"Bearer ${stub_secret}-auto-tok-1\"" \
		"$user_cargo/credentials.toml"

	: >"$host_log"
	set_stub generated-token "${stub_secret}-auto-tok-2"
	expect_status 0 'repeat apply --auto-login skips when both tokens exist' \
		run_client apply --auto-login </dev/null
	expect 'repeat apply --auto-login makes zero sudo calls' \
		not_logged_regex '^sudo '
	expect 'repeat apply --auto-login preserves existing npm token' grep -qxF \
		"//forge.test:3411/api/packages/packages/npm/:_authToken=${stub_secret}-auto-tok-1" \
		"$user_npmrc"
	expect 'repeat apply --auto-login preserves existing cargo token' grep -qxF \
		"token = \"Bearer ${stub_secret}-auto-tok-1\"" \
		"$user_cargo/credentials.toml"
}

test_autologin_partial_and_legacy_cargo() {
	make_autologin_host keep-npm
	mkdir -p "$user_xdg/node" || exit 1
	printf '//forge.test:3411/api/packages/packages/npm/:_authToken=%s\n' \
		"${stub_secret}-existing-npm" >"$user_npmrc"
	chmod 600 "$user_npmrc" || exit 1
	expect_status 0 'auto-login populates missing cargo while preserving npm token' \
		run_client apply --auto-login </dev/null
	expect 'existing npm token is preserved verbatim' grep -qxF \
		"//forge.test:3411/api/packages/packages/npm/:_authToken=${stub_secret}-existing-npm" \
		"$user_npmrc"
	expect 'missing cargo token was written' grep -qxF \
		"token = \"Bearer ${stub_secret}-auto-tok-1\"" \
		"$user_cargo/credentials.toml"

	make_autologin_host keep-cargo
	printf '[registries.aegis]\ntoken = "Bearer %s"\n' \
		"${stub_secret}-existing-cargo" >"$user_cargo/credentials.toml"
	expect_status 0 'auto-login populates missing npm while preserving cargo token' \
		run_client apply --auto-login </dev/null
	expect 'existing cargo token is preserved verbatim' grep -qxF \
		"token = \"Bearer ${stub_secret}-existing-cargo\"" \
		"$user_cargo/credentials.toml"
	expect 'cargo login was not called when cargo token already existed' \
		test ! -e "$host/stubs/cargo-logins"
	expect 'missing npm token was written' grep -qxF \
		"//forge.test:3411/api/packages/packages/npm/:_authToken=${stub_secret}-auto-tok-1" \
		"$user_npmrc"

	make_autologin_host legacy-cargo-file
	mkdir -p "$user_xdg/node" || exit 1
	printf '//forge.test:3411/api/packages/packages/npm/:_authToken=%s\n' \
		"${stub_secret}-existing-npm" >"$user_npmrc"
	chmod 600 "$user_npmrc" || exit 1
	printf '[registries.aegis]\ntoken = "Bearer %s"\n' \
		"${stub_secret}-legacy-cargo" >"$user_cargo/credentials"
	expect_status 0 'legacy CARGO_HOME/credentials satisfies cargo auth' \
		run_client apply --auto-login </dev/null
	expect 'legacy CARGO_HOME/credentials makes zero sudo calls' \
		not_logged_regex '^sudo '
	expect 'legacy CARGO_HOME/credentials stays untouched' grep -qxF \
		"token = \"Bearer ${stub_secret}-legacy-cargo\"" \
		"$user_cargo/credentials"
}

test_autologin_modes_pending_and_usage() {
	make_autologin_host no-cached-sudo
	set_stub sudo-n-status 1
	expect_status 0 'non-interactive auto-login prints pending when sudo -n fails' \
		run_client apply --auto-login </dev/null
	expect 'pending auto-login prints manual login command' \
		output_has 'pending: run sudo aegis-forgejo token publish | aegis-forgejo-client login'
	expect 'pending auto-login still wrote environment file' \
		test -f "$user_xdg/environment.d/60-aegis-forgejo.conf"
	expect 'pending auto-login writes no cargo credentials' \
		test ! -e "$user_cargo/credentials.toml"

	: >"$host_log"
	expect_status 0 'AEGIS_FORGEJO_NO_PROMPT=1 on PTY uses sudo -n and prints pending' \
		run_in_host env AEGIS_FORGEJO_NO_PROMPT=1 "HOME=$user_home" \
		"XDG_CONFIG_HOME=$user_xdg" "NPM_CONFIG_USERCONFIG=$user_npmrc" \
		"CARGO_HOME=$user_cargo" python3 -I "$repo_root/test/forgejo-pty.py" \
		--timeout 10 -- "$host_root/usr/local/bin/aegis-forgejo-client" \
		apply --auto-login
	expect 'AEGIS_FORGEJO_NO_PROMPT=1 on PTY prints pending' \
		output_has 'pending: run sudo aegis-forgejo token publish | aegis-forgejo-client login'
	expect 'AEGIS_FORGEJO_NO_PROMPT=1 on PTY never calls interactive sudo' \
		not_logged_regex '^sudo -- '

	expect_status 0 'interactive PTY auto-login runs sudo without -n' \
		run_in_host env "HOME=$user_home" "XDG_CONFIG_HOME=$user_xdg" \
		"NPM_CONFIG_USERCONFIG=$user_npmrc" "CARGO_HOME=$user_cargo" \
		python3 -I "$repo_root/test/forgejo-pty.py" --timeout 10 -- \
		"$host_root/usr/local/bin/aegis-forgejo-client" apply --auto-login
	expect 'PTY auto-login wrote npm _authToken' grep -qxF \
		"//forge.test:3411/api/packages/packages/npm/:_authToken=${stub_secret}-auto-tok-1" \
		"$user_npmrc"
	expect 'PTY auto-login wrote cargo credentials' grep -qxF \
		"token = \"Bearer ${stub_secret}-auto-tok-1\"" \
		"$user_cargo/credentials.toml"

	make_autologin_host missing-sudo
	rm -f -- "$host_bin/sudo"
	mkdir -p "$host/no-sudo-bin" || exit 1
	for util in awk basename cat chmod cmp dirname flock grep id mkdir mktemp mv \
		python3 readlink rm sed stat tail tr; do
		ln -s "$(command -v "$util")" "$host/no-sudo-bin/$util" || exit 1
	done
	expect_status 0 'missing sudo prints pending and exits 0' \
		env "PATH=$host_bin:$host/no-sudo-bin" "AEGIS_FORGEJO_TEST_ROOT=$host_root" \
		"HOME=$user_home" "XDG_CONFIG_HOME=$user_xdg" \
		"NPM_CONFIG_USERCONFIG=$user_npmrc" "CARGO_HOME=$user_cargo" \
		"$host_root/usr/local/bin/aegis-forgejo-client" apply --auto-login </dev/null
	expect 'missing sudo prints manual command' \
		output_has 'pending: run sudo aegis-forgejo token publish | aegis-forgejo-client login'

	make_autologin_host pending-admin
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		ADMIN_NAME= ADMIN_EMAIL= "BACKUP_DIR=$host/backup"
	expect_status 0 'cleared ADMIN_NAME and ADMIN_EMAIL print pending and exit 0' \
		run_client apply --auto-login </dev/null
	expect 'cleared ADMIN_NAME names instance.local.env' \
		output_has "pending: set ADMIN_NAME in $host_root/etc/aegis-forgejo/instance.local.env"
	expect 'cleared ADMIN_EMAIL names instance.local.env' \
		output_has "pending: set ADMIN_EMAIL in $host_root/etc/aegis-forgejo/instance.local.env"
	expect 'cleared admin keys make zero sudo calls' \
		not_logged_regex '^sudo '

	make_autologin_host pending-keys
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		PACKAGE_OWNER= CARGO_REGISTRY= NPM_SCOPE= "BACKUP_DIR=$host/backup"
	expect_status 0 'auto-login skips cleanly when client keys are unset' \
		run_client apply --auto-login </dev/null
	expect 'pending keys auto-login makes zero sudo calls' \
		not_logged_regex '^sudo '

	make_autologin_host token-failure
	set_stub token-gen-status 1
	expect_status 1 'auto-login fails when token publish exits non-zero' \
		run_client apply --auto-login </dev/null
	expect 'token publish failure reports sudo error' \
		output_has 'cannot mint publish token via sudo'

	expect_status 2 'apply rejects unknown flag' run_client apply --bogus
	expect_status 2 'apply rejects extra arg after --auto-login' \
		run_client apply --auto-login extra
	expect_status 2 'login rejects --auto-login flag' \
		run_client login --auto-login
	expect_status 2 'remove rejects --auto-login flag' \
		run_client remove --auto-login
	expect_status 2 'check rejects --auto-login flag' \
		run_client check --auto-login
}

test_autologin_initial_and_idempotent
test_autologin_partial_and_legacy_cargo
test_autologin_modes_pending_and_usage
finish_tests
