#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

install_client_tool_stubs() {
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
if [ "${1:-}" = config ] && [ "${2:-}" = get ]; then
	[ -f "$rc" ] || exit 0
	awk -v k="$3=" 'index($0, k) == 1 { v = substr($0, length(k) + 1) } END { print v }' <"$rc"
	exit 0
fi
exit 2
EOF
	write_stub "$host_bin/pnpm" <<'EOF'
rc=${NPM_CONFIG_USERCONFIG:-$HOME/.npmrc}
if [ "${1:-}" = config ] && [ "${2:-}" = get ]; then
	[ -f "$rc" ] || exit 0
	awk -v k="$3=" 'index($0, k) == 1 { v = substr($0, length(k) + 1) } END { print v }' <"$rc"
	exit 0
fi
exit 2
EOF
	write_stub "$host_bin/bun" <<'EOF'
exit 0
EOF
	write_stub "$host_bin/cargo" <<'EOF'
if [ "${1:-}" = login ] && [ "${2:-}" = --registry ]; then
	reg=$3
	tok=$(cat)
	env_key=$(printf '%s' "$reg" | LC_ALL=C tr '[:lower:]-' '[:upper:]_')
	eval "idx=\${CARGO_REGISTRIES_${env_key}_INDEX:-}"
	eval "prov=\${CARGO_REGISTRIES_${env_key}_CREDENTIAL_PROVIDER:-}"
	[ -n "$idx" ] && [ "$prov" = cargo:token ] || exit 1
	printf '%s|%s|%s|%s\n' "$reg" "$idx" "$prov" "$tok" \
		>"$stub_host/stubs/cargo-login-record"
	exit "$(stub_value cargo-login-status 0)"
fi
exit 2
EOF
}

make_client_host() {
	make_host "$1"
	install_client_tool_stubs
	user_home=$host/home
	user_xdg=$host/xdg
	user_npmrc=$user_xdg/node/npmrc
	mkdir -p "$user_home" "$user_xdg" || exit 1
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		PACKAGE_OWNER=packages CARGO_REGISTRY=my-priv NPM_SCOPE=@priv \
		"BACKUP_DIR=$host/missing-root-only-dir"
}

run_client() {
	run_in_host env "HOME=$user_home" "XDG_CONFIG_HOME=$user_xdg" \
		"NPM_CONFIG_USERCONFIG=$user_npmrc" \
		"$host_root/usr/local/bin/aegis-forgejo-client" "$@"
}

test_apply_reapply_and_pending() {
	make_client_host pending
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		PACKAGE_OWNER= CARGO_REGISTRY= NPM_SCOPE=
	expect_status 0 'apply exits 0 with pending notices when client keys are unset' \
		run_client apply
	if output_has "pending: set PACKAGE_OWNER in $host_root/etc/aegis-forgejo/instance.local.env" &&
		output_has "pending: set NPM_SCOPE in $host_root/etc/aegis-forgejo/instance.local.env" &&
		output_has "pending: set CARGO_REGISTRY in $host_root/etc/aegis-forgejo/instance.local.env"; then
		pass 'apply prints pending notices for unset client keys'
	else
		fail 'apply prints pending notices for unset client keys'
	fi
	expect 'pending apply writes base AEGIS_FORGEJO_URL only' test \
		"$(cat "$user_xdg/environment.d/60-aegis-forgejo.conf")" = \
		'AEGIS_FORGEJO_URL=http://forge.test:3411'

	make_client_host apply-full
	mkdir -p "$user_xdg/node" || exit 1
	printf '%s\n' '@public:registry=https://registry.npmjs.org/' \
		'@stale:registry=http://forge.test:3411/api/packages/old/npm/' \
		>"$user_npmrc"
	chmod 600 "$user_npmrc" || exit 1
	expect_status 0 'apply succeeds with full client config and unreadable BACKUP_DIR' \
		run_client apply
	expect 'apply prints updated npm config path' \
		output_has "Updated npm config: $user_npmrc"
	expect 'apply preserves mode 600 on existing npmrc' test \
		"$(stat -c %a "$user_npmrc")" = 600
	expect 'apply strips stale scope for current URL even without prior env file' \
		test "$(grep -c '^@stale:registry=' "$user_npmrc" || true)" -eq 0
	expect 'apply writes scoped registry line to npmrc' grep -qxF \
		'@priv:registry=http://forge.test:3411/api/packages/packages/npm/' \
		"$user_npmrc"
	expect 'apply preserves unrelated npm scopes' grep -qxF \
		'@public:registry=https://registry.npmjs.org/' "$user_npmrc"
	env_conf=$user_xdg/environment.d/60-aegis-forgejo.conf
	if [ "$(stat -c %a "$env_conf")" = 644 ] &&
		grep -qxF 'AEGIS_FORGEJO_URL=http://forge.test:3411' "$env_conf" &&
		grep -qxF 'AEGIS_FORGEJO_CARGO_REGISTRY=my-priv' "$env_conf" &&
		grep -qxF \
			'CARGO_REGISTRIES_MY_PRIV_INDEX=sparse+http://forge.test:3411/api/packages/packages/cargo/' \
			"$env_conf" &&
		grep -qxF 'CARGO_REGISTRIES_MY_PRIV_CREDENTIAL_PROVIDER=cargo:token' \
			"$env_conf"; then
		pass 'apply writes environment.d file with normalized Cargo vars and credential provider'
	else
		fail 'apply writes environment.d file with normalized Cargo vars and credential provider'
	fi

	write_instance_env INSTANCE_URL=http://forge2.test:3422 HTTP_PORT=3422 \
		PACKAGE_OWNER=pkgs2 CARGO_REGISTRY=newreg NPM_SCOPE=@newpriv
	expect_status 0 'second apply updates scope and URL cleanly' run_client apply
	expect 'second apply removes previous scope line' test \
		"$(grep -c '^@priv:registry=' "$user_npmrc" || true)" -eq 0
	expect 'second apply writes new scope and URL' grep -qxF \
		'@newpriv:registry=http://forge2.test:3422/api/packages/pkgs2/npm/' \
		"$user_npmrc"
	expect 'second apply keeps unrelated scope line' grep -qxF \
		'@public:registry=https://registry.npmjs.org/' "$user_npmrc"

	make_client_host scope-change
	mkdir -p "$user_xdg/node" || exit 1
	printf '%s\n' '@public:registry=https://registry.npmjs.org/' \
		'//forge.test:3411/api/packages/packages/npm/:_authToken=kept-token' \
		>"$user_npmrc"
	expect_status 0 'apply with the first scope succeeds' run_client apply
	expect 'apply writes the first scope next to the token' grep -qxF \
		'@priv:registry=http://forge.test:3411/api/packages/packages/npm/' \
		"$user_npmrc"
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		PACKAGE_OWNER=packages CARGO_REGISTRY=my-priv NPM_SCOPE=@owner-private
	expect_status 0 'apply with a changed scope on the same URL succeeds' \
		run_client apply
	expect 'scope change keeps the token and unrelated scopes and drops the old scope' \
		test "$(LC_ALL=C sort "$user_npmrc")" = \
		"$(printf '%s\n' \
			'//forge.test:3411/api/packages/packages/npm/:_authToken=kept-token' \
			'@owner-private:registry=http://forge.test:3411/api/packages/packages/npm/' \
			'@public:registry=https://registry.npmjs.org/')"

	make_client_host no-npm-only-pnpm-bun
	rm -f -- "$host_bin/npm"
	mkdir -p "$host/no-npm-bin" || exit 1
	for util in awk basename cat chmod cmp dirname flock grep id mkdir mktemp mv \
		python3 readlink rm sed stat tail tr; do
		ln -s "$(command -v "$util")" "$host/no-npm-bin/$util" || exit 1
	done
	no_npm_path=$host_bin:$host/no-npm-bin
	expect 'restricted PATH really omits npm' test \
		-z "$(env "PATH=$no_npm_path" /bin/sh -c 'command -v npm 2>/dev/null' || true)"
	expect_status 0 'apply configures npmrc directly when npm is absent and pnpm/bun exist' \
		env "PATH=$no_npm_path" "AEGIS_FORGEJO_TEST_ROOT=$host_root" \
		"HOME=$user_home" "XDG_CONFIG_HOME=$user_xdg" \
		"NPM_CONFIG_USERCONFIG=$user_npmrc" \
		"$host_root/usr/local/bin/aegis-forgejo-client" apply
	expect_status 0 'check passes for pnpm and bun when npm is absent' \
		env "PATH=$no_npm_path" "AEGIS_FORGEJO_TEST_ROOT=$host_root" \
		"HOME=$user_home" "XDG_CONFIG_HOME=$user_xdg" \
		"NPM_CONFIG_USERCONFIG=$user_npmrc" \
		"$host_root/usr/local/bin/aegis-forgejo-client" check

	mkdir -p "$host/proj-override" || exit 1
	printf '@priv:registry=https://wrong-proj.example/\n' \
		>"$host/proj-override/.npmrc"
	rm -f -- "$host_bin/pnpm" "$host_bin/cargo"
	expect_status 1 'bun-only check rejects conflicting project .npmrc' \
		run_in_dir "$host/proj-override" \
		env "PATH=$no_npm_path" "AEGIS_FORGEJO_TEST_ROOT=$host_root" \
		"HOME=$user_home" "XDG_CONFIG_HOME=$user_xdg" \
		"NPM_CONFIG_USERCONFIG=$user_npmrc" \
		"$host_root/usr/local/bin/aegis-forgejo-client" check
	expect 'bun-only project .npmrc conflict reports invalid bun' \
		output_has 'invalid: bun @priv -> https://wrong-proj.example/'
	printf '[install.scopes]\n"@priv" = "http://forge.test:3411/api/packages/packages/npm/"\n' \
		>"$host/proj-override/bunfig.toml"
	expect_status 0 'project bunfig.toml overrides project .npmrc for bun check' \
		run_in_dir "$host/proj-override" \
		env "PATH=$no_npm_path" "AEGIS_FORGEJO_TEST_ROOT=$host_root" \
		"HOME=$user_home" "XDG_CONFIG_HOME=$user_xdg" \
		"NPM_CONFIG_USERCONFIG=$user_npmrc" \
		"$host_root/usr/local/bin/aegis-forgejo-client" check
}

test_npmrc_guards_and_unreadable_preservation() {
	make_client_host unset-userconfig
	run_client apply >/dev/null || exit 1
	for guarded_cmd in apply login remove check; do
		expect_status 1 "$guarded_cmd refuses when NPM_CONFIG_USERCONFIG unset and XDG npmrc exists" \
			run_in_host env -u NPM_CONFIG_USERCONFIG "HOME=$user_home" \
			"XDG_CONFIG_HOME=$user_xdg" \
			"$host_root/usr/local/bin/aegis-forgejo-client" "$guarded_cmd" </dev/null
		expect "$guarded_cmd refusal names NPM_CONFIG_USERCONFIG" \
			output_has "NPM_CONFIG_USERCONFIG is unset while $user_npmrc exists"
	done
	expect 'refusal writes no home .npmrc' test ! -e "$user_home/.npmrc"

	make_client_host symlink-npmrc
	run_client apply >/dev/null || exit 1
	rm -f -- "$user_npmrc"
	printf 'real\n' >"$host/real-npmrc"
	ln -s "$host/real-npmrc" "$user_npmrc" || exit 1
	for sym_cmd in apply login remove check; do
		expect_status 1 "$sym_cmd refuses symlink npmrc" run_client "$sym_cmd" </dev/null
		expect "$sym_cmd symlink refusal names symlink npmrc" \
			output_has "refusing symlink npmrc: $user_npmrc"
	done

	make_client_host unreadable-npmrc
	run_client apply >/dev/null || exit 1
	printf '//other/:_authToken=KEEPME\n' >>"$user_npmrc"
	before_npmrc=$(cat "$user_npmrc")
	chmod 000 "$user_npmrc" || exit 1
	rm -f -- "$host/stubs/cargo-login-record"
	printf '%s\n' "${stub_secret}-unreadable" >"$host/tok"
	expect_status 1 'login fails without wiping unreadable npmrc' \
		run_client login <"$host/tok"
	chmod 600 "$user_npmrc" || exit 1
	expect 'unreadable npmrc fails before mutating cargo credentials' \
		test ! -e "$host/stubs/cargo-login-record"
	expect 'unreadable npmrc retains all original lines after failed login' test \
		"$(cat "$user_npmrc")" = "$before_npmrc"

	make_client_host dir-destinations
	run_client apply >/dev/null || exit 1
	rm -f -- "$user_npmrc"
	mkdir -p "$user_npmrc" || exit 1
	printf 'keep\n' >"$user_npmrc/existing"
	printf '%s\n' "${stub_secret}-dir" >"$host/tok"
	expect_status 1 'login refuses directory npmrc destination' \
		run_client login <"$host/tok"
	expect 'directory npmrc contains no temp credential file after failed login' \
		test "$(find "$user_npmrc" -mindepth 1 | wc -l)" -eq 1
	expect_status 1 'apply refuses directory npmrc destination' run_client apply
	rm -rf -- "$user_npmrc"
	rm -f -- "$user_xdg/environment.d/60-aegis-forgejo.conf"
	mkdir -p "$user_xdg/environment.d/60-aegis-forgejo.conf" || exit 1
	printf 'keep\n' >"$user_xdg/environment.d/60-aegis-forgejo.conf/existing"
	expect_status 1 'apply refuses directory environment.d destination' \
		run_client apply
	expect 'directory environment.d target contains no temp file' test \
		"$(find "$user_xdg/environment.d/60-aegis-forgejo.conf" -mindepth 1 | wc -l)" -eq 1

	make_client_host sigterm-cleanup
	run_client apply >/dev/null || exit 1
	real_awk=$(command -v awk)
	{
		printf '#!/bin/sh\nreal_awk="%s"\n' "$real_awk"
		cat <<'EOF'
kill -TERM "$PPID"
sleep 1
exec "$real_awk" "$@"
EOF
	} >"$host_bin/awk" || exit 1
	chmod +x "$host_bin/awk" || exit 1
	printf '%s\n' "${stub_secret}-term" >"$host/tok"
	run_client login <"$host/tok" >/dev/null 2>&1 || true
	rm -f -- "$host_bin/awk"
	expect 'SIGTERM during login leaves no temporary dotfile in npmrc directory' \
		test -z "$(find "$user_xdg/node" -maxdepth 1 -name '.npmrc.*')"
}

test_login_check_and_remove() {
	make_client_host workflow
	expect_status 1 'login refuses before apply creates environment file' \
		run_client login </dev/null
	expect_status 0 'apply succeeds' run_client apply

	tok1="${stub_secret}-client-1"
	tok2="${stub_secret}-client-2"
	printf '%s\n' "$tok1" >"$host/tok1"
	printf '%s\n' "$tok2" >"$host/tok2"
	printf 'bad token with spaces\n' >"$host/bad-tok"
	expect_status 1 'login rejects invalid token format' \
		run_client login <"$host/bad-tok"
	set_stub cargo-login-status 1
	expect_status 1 'login aborts when cargo login fails' \
		run_client login <"$host/tok1"
	expect 'cargo login failure reports registry name' \
		output_has 'cargo login failed for registry my-priv'
	expect 'cargo login failure skips writing npm _authToken' test \
		"$(grep -c ':_authToken' "$user_npmrc" || true)" -eq 0
	set_stub cargo-login-status 0
	expect_status 0 'login configures cargo and writes mode 600 npm _authToken' \
		run_client login <"$host/tok1"
	expect 'login writes mode 600 npmrc' test "$(stat -c %a "$user_npmrc")" = 600
	expect 'login wrote npm _authToken line' grep -qxF \
		"//forge.test:3411/api/packages/packages/npm/:_authToken=$tok1" \
		"$user_npmrc"
	expect 'login passed Bearer token and env vars to cargo login' test \
		"$(cat "$host/stubs/cargo-login-record")" = \
		"my-priv|sparse+http://forge.test:3411/api/packages/packages/cargo/|cargo:token|Bearer $tok1"

	expect_status 0 'login reads token without echo over PTY' \
		run_in_host env "HOME=$user_home" "XDG_CONFIG_HOME=$user_xdg" \
		"NPM_CONFIG_USERCONFIG=$user_npmrc" \
		python3 -I "$repo_root/test/forgejo-pty.py" \
		--inputs "$tok2" --timeout 10 -- \
		"$host_root/usr/local/bin/aegis-forgejo-client" login
	expect 'PTY login does not echo token' output_lacks "$tok2"
	expect 'only one _authToken line remains after second login' test \
		"$(grep -c ':_authToken=' "$user_npmrc")" -eq 1
	expect 'npmrc contains updated _authToken' grep -qxF \
		"//forge.test:3411/api/packages/packages/npm/:_authToken=$tok2" \
		"$user_npmrc"

	expect_status 0 'check passes when npm, pnpm, bun and cargo resolve expected URLs' \
		run_client check

	printf '[install.scopes]\n"@private" = "https://other.example/"\n' \
		>"$user_xdg/.bunfig.toml"
	expect_status 0 'check ignores unrelated sibling @private scope in bunfig.toml' \
		run_client check

	for bad_bunfig in \
		'[install.scopes]
priv = "https://wrong.example/"' \
		'[install.scopes."@priv"]
url = "https://wrong.example/"' \
		'[install.scopes]
"@priv" = "http://forge.test:3411/api/packages/packages/npm/evil"'; do
		printf '%s\n' "$bad_bunfig" >"$user_xdg/.bunfig.toml"
		expect_status 1 'check fails on conflicting bunfig.toml scope override' \
			run_client check
		expect 'conflicting bunfig reports invalid bun' output_has 'invalid: bun @priv'
	done
	rm -f -- "$user_xdg/.bunfig.toml"

	env_conf=$user_xdg/environment.d/60-aegis-forgejo.conf
	printf 'AEGIS_FORGEJO_URL=http://forge.test:3411\nCARGO_REGISTRIES_MY_PRIV_INDEX=sparse+http://forge.test:3411/api/packages/packages/cargo/\nCARGO_REGISTRIES_MY_PRIV_CREDENTIAL_PROVIDER=wrong\n' \
		>"$env_conf"
	expect_status 1 'check fails on wrong Cargo credential provider' run_client check
	expect 'check reports credential provider mismatch' \
		output_has 'credential provider -> wrong'

	printf 'AEGIS_FORGEJO_URL=http://forge.test:3411\nCARGO_REGISTRIES_MY_PRIV_INDEX=sparse+http://wrong:1/\nCARGO_REGISTRIES_MY_PRIV_CREDENTIAL_PROVIDER=cargo:token\n' \
		>"$env_conf"
	expect_status 1 'check fails on wrong Cargo index URL' run_client check
	rm -f -- "$env_conf"
	expect_status 1 'check fails when environment file is missing' run_client check

	run_client apply >/dev/null || exit 1
	run_client login <"$host/tok2" >/dev/null || exit 1
	rm -f -- "$host_root/etc/aegis-forgejo/instance.env" \
		"$host_root/etc/aegis-forgejo/instance.local.env"
	expect_status 0 'remove succeeds even when instance.env is absent' \
		run_client remove
	expect 'remove deletes 60-aegis-forgejo.conf' test ! -e "$env_conf"
	expect 'remove deletes managed scope line from npmrc' test \
		"$(grep -c '^@priv:registry=' "$user_npmrc" || true)" -eq 0
	expect 'remove keeps _authToken line in npmrc' grep -qxF \
		"//forge.test:3411/api/packages/packages/npm/:_authToken=$tok2" \
		"$user_npmrc"
	expect 'remove prints cargo logout command' \
		output_has 'cargo logout --registry my-priv'
	expect 'remove names no token file that does not exist' \
		output_lacks 'token in '"$user_xdg/aegis-forgejo"
	for token_kind in publish read; do
		(umask 077 && printf '%s\n' "$stub_secret" \
			>"$user_xdg/aegis-forgejo/$token_kind-token") || exit 1
	done
	expect_status 0 'repeat remove is idempotent' run_client remove
	for token_kind in publish read; do
		expect "remove names the $token_kind token file and its end" output_has \
			"  $token_kind token in $user_xdg/aegis-forgejo/$token_kind-token (delete the token in Forgejo under Settings, Applications, then this file)"
	done
	expect 'remove prints no token' output_lacks "$stub_secret"

	make_client_host mixed-case-underscore-reg
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		PACKAGE_OWNER=packages CARGO_REGISTRY=My_Priv NPM_SCOPE=@priv
	run_client apply >/dev/null || exit 1
	rm -f -- "$host_root/etc/aegis-forgejo/instance.env" \
		"$host_root/etc/aegis-forgejo/instance.local.env"
	expect_status 0 'remove succeeds for My_Priv when instance.env is absent' \
		run_client remove
	expect 'remove prints verbatim My_Priv registry name without instance.env' \
		output_has 'cargo logout --registry My_Priv'

	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		PACKAGE_OWNER=packages CARGO_REGISTRY=My_Priv NPM_SCOPE=@priv
	run_client apply >/dev/null || exit 1
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		PACKAGE_OWNER=packages CARGO_REGISTRY=Other_Reg NPM_SCOPE=@priv
	expect_status 0 'remove uses previously applied registry when instance.env changed' \
		run_client remove
	expect 'remove prints applied My_Priv registry instead of changed Other_Reg' \
		output_has 'cargo logout --registry My_Priv'

	expect_status 2 'invalid client subcommand exits 2' run_client bogus
}

test_apply_reapply_and_pending
test_npmrc_guards_and_unreadable_preservation
test_login_check_and_remove
finish_tests
