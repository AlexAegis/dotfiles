#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

install_edge_stubs() {
	write_stub "$host_bin/bun" <<'EOF'
exit 0
EOF
	write_stub "$host_bin/cargo" <<'EOF'
if [ "${1:-}" = login ] && [ "${2:-}" = --registry ]; then
	reg=$3
	tok=$(cat)
	ch=${CARGO_HOME:-$HOME/.cargo}
	mkdir -p "$ch"
	printf '[registries.%s]\ntoken = "%s"\n' "$reg" "$tok" \
		>"$ch/credentials.toml"
	exit 0
fi
exit 2
EOF
	write_stub "$host_bin/sudo" <<'EOF'
while [ "$#" -gt 0 ]; do
	case $1 in
		-n) shift ;;
		--)
			shift
			break
			;;
		*) break ;;
	esac
done
if [ -f "$stub_host/stubs/sudo-hook" ]; then
	sh "$stub_host/stubs/sudo-hook" || exit 1
fi
exec "$@"
EOF
}

make_restricted_path() {
	mkdir -p "$host/sys-bin" || exit 1
	for util in awk basename cat chmod cmp date dirname env flock grep id install \
		jq mkdir mktemp mv od python3 readlink rm sed sh stat tail tr uname; do
		ln -sf "$(command -v "$util")" "$host/sys-bin/$util" || exit 1
	done
	restricted_path=$host_bin:$host/sys-bin
}

make_edge_host() {
	make_host "$1"
	install_edge_stubs
	make_restricted_path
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
	set_stub generated-token "${stub_secret}-edge-tok"
	: >"$host_log"
}

run_edge_client() {
	env "PATH=$restricted_path" "AEGIS_FORGEJO_TEST_ROOT=$host_root" \
		AEGIS_FORGEJO_TEST_HEALTH_WAIT_SECONDS=1 \
		AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS=2 \
		"HOME=$user_home" "XDG_CONFIG_HOME=$user_xdg" \
		"NPM_CONFIG_USERCONFIG=$user_npmrc" "CARGO_HOME=$user_cargo" \
		"$host_root/usr/local/bin/aegis-forgejo-client" "$@"
}

test_cargo_fail_closed_and_absent_js_tools() {
	make_edge_host unreadable-cargo
	chmod 000 "$user_cargo" || exit 1
	expect_status 1 'auto-login fails closed on mode 000 CARGO_HOME' \
		run_edge_client apply --auto-login </dev/null
	chmod 700 "$user_cargo" || exit 1
	expect 'mode 000 CARGO_HOME reports Cargo inspection failure' \
		output_has 'cannot inspect Cargo credentials'
	expect 'mode 000 CARGO_HOME makes zero sudo calls' \
		not_logged_regex '^sudo '

	make_edge_host bad-cargo-schemas
	for bad_toml in 'not valid toml ===' 'registries = "bad"' \
		'[registries]
aegis = "bad"' \
		'[registries.aegis]
token = 123'; do
		: >"$host_log"
		printf '%s\n' "$bad_toml" >"$user_cargo/credentials.toml"
		expect_status 1 'auto-login fails closed on malformed Cargo credentials' \
			run_edge_client apply --auto-login </dev/null
		expect 'malformed Cargo credentials makes zero sudo calls' \
			not_logged_regex '^sudo '
	done

	make_edge_host symlink-cargo
	printf '[registries.aegis]\ntoken = "x"\n' >"$host/real-creds"
	ln -s "$host/real-creds" "$user_cargo/credentials.toml" || exit 1
	expect_status 1 'auto-login fails closed on symlink credentials.toml' \
		run_edge_client apply --auto-login </dev/null
	expect 'symlink credentials.toml makes zero sudo calls' \
		not_logged_regex '^sudo '

	make_edge_host no-js-tools
	rm -f -- "$host_bin/bun"
	printf '[registries.aegis]\ntoken = "Bearer %s"\n' \
		"${stub_secret}-cargo-only" >"$user_cargo/credentials.toml"
	expect_status 0 'auto-login skips npm auth when npm, pnpm and bun are absent' \
		run_edge_client apply --auto-login </dev/null
	expect 'absent JS tools with existing cargo token makes zero sudo calls' \
		not_logged_regex '^sudo '
	expect 'absent JS tools writes no orphan npmrc' test ! -e "$user_npmrc"
}

test_npmrc_parsing_edge_cases() {
	make_edge_host npmrc-spaced
	mkdir -p "$user_xdg/node" || exit 1
	printf '[registries.aegis]\ntoken = "Bearer %s"\n' \
		"${stub_secret}-cargo-keep" >"$user_cargo/credentials.toml"
	printf '  //forge.test:3411/api/packages/packages/npm/:_authToken = %s\n' \
		"${stub_secret}-spaced" >"$user_npmrc"
	chmod 600 "$user_npmrc" || exit 1
	expect_status 0 'spaced npmrc _authToken is detected as existing' \
		run_edge_client apply --auto-login </dev/null
	expect 'spaced npmrc _authToken makes zero sudo calls' \
		not_logged_regex '^sudo '
	expect 'spaced npmrc _authToken line stays untouched' grep -qxF \
		"  //forge.test:3411/api/packages/packages/npm/:_authToken = ${stub_secret}-spaced" \
		"$user_npmrc"

	blank_idx=0
	for blank_line in \
		'//forge.test:3411/api/packages/packages/npm/:_authToken= # comment' \
		'//forge.test:3411/api/packages/packages/npm/:_authToken="   "'; do
		blank_idx=$((blank_idx + 1))
		make_edge_host "npmrc-blank-$blank_idx"
		mkdir -p "$user_xdg/node" || exit 1
		printf '[registries.aegis]\ntoken = "Bearer %s"\n' \
			"${stub_secret}-cargo-keep" >"$user_cargo/credentials.toml"
		printf '%s\n' "$blank_line" >"$user_npmrc"
		chmod 600 "$user_npmrc" || exit 1
		expect_status 0 "blank npmrc auth line triggers auto-login: $blank_line" \
			run_edge_client apply --auto-login </dev/null
		expect 'blank npmrc auth line is replaced without duplicates' test \
			"$(grep -c ':_authToken' "$user_npmrc")" -eq 1
		expect 'blank npmrc auth line gets canonical minted token' grep -qxF \
			"//forge.test:3411/api/packages/packages/npm/:_authToken=${stub_secret}-edge-tok" \
			"$user_npmrc"
	done
}

test_concurrent_login_and_remove_during_sudo() {
	make_edge_host concurrent-login
	cat >"$host/stubs/sudo-hook" <<EOF || exit 1
printf '%s\n' '${stub_secret}-concurrent-tok' |
	"$host_root/usr/local/bin/aegis-forgejo-client" login >/dev/null
EOF
	expect_status 0 'apply --auto-login handles concurrent login during sudo cleanly' \
		run_edge_client apply --auto-login </dev/null
	expect 're-check after lock preserves concurrent npm token' grep -qxF \
		"//forge.test:3411/api/packages/packages/npm/:_authToken=${stub_secret}-concurrent-tok" \
		"$user_npmrc"
	expect 're-check after lock preserves concurrent cargo token' grep -qxF \
		"token = \"Bearer ${stub_secret}-concurrent-tok\"" \
		"$user_cargo/credentials.toml"

	make_edge_host concurrent-remove
	printf '[registries.aegis]\ntoken = "Bearer %s"\n' \
		"${stub_secret}-cargo-keep" >"$user_cargo/credentials.toml"
	cat >"$host/stubs/sudo-hook" <<EOF || exit 1
"$host_root/usr/local/bin/aegis-forgejo-client" remove >/dev/null
EOF
	expect_status 1 'apply --auto-login fails cleanly if concurrent remove deletes env file' \
		run_edge_client apply --auto-login </dev/null
	expect 'concurrent remove error explains configuration changed' \
		output_has 'configuration changed during auto-login'
	expect 'concurrent remove leaves no newly written _authToken in npmrc' \
		test "$(grep -c ':_authToken' "$user_npmrc" || true)" -eq 0

	make_edge_host concurrent-owner-change
	printf '[registries.aegis]\ntoken = "Bearer %s"\n' \
		"${stub_secret}-cargo-keep" >"$user_cargo/credentials.toml"
	cat >"$host/stubs/sudo-hook" <<EOF || exit 1
printf 'INSTANCE_URL=http://forge.test:3411\nHTTP_PORT=3411\nADMIN_NAME=forge-admin\nADMIN_EMAIL=admin@mail.test\nPACKAGE_OWNER=packages2\nMIRROR_OWNER=mirrors\nCARGO_REGISTRY=aegis\nNPM_SCOPE=@aegis\nBACKUP_DIR=%s\n' \
	"$host/backup" >"$host_root/etc/aegis-forgejo/instance.local.env"
chmod 644 "$host_root/etc/aegis-forgejo/instance.local.env"
"$host_root/usr/local/bin/aegis-forgejo-client" apply >/dev/null
EOF
	expect_status 1 'apply --auto-login fails if concurrent apply changes PACKAGE_OWNER' \
		run_edge_client apply --auto-login </dev/null
	expect 'concurrent PACKAGE_OWNER change error explains configuration changed' \
		output_has 'configuration changed during auto-login'
	expect 'concurrent PACKAGE_OWNER change writes no stale npm _authToken' \
		test "$(grep -c '/api/packages/packages/npm/:_authToken' "$user_npmrc" || true)" -eq 0
}

test_cargo_fail_closed_and_absent_js_tools
test_npmrc_parsing_edge_cases
test_concurrent_login_and_remove_during_sudo
finish_tests
