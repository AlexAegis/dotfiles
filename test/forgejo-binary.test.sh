#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-binary-helpers.sh
. "$(dirname -- "$0")/forgejo-binary-helpers.sh"

forgejo_binary=$(command -v forgejo) || {
	if [ -n "${CI:-}" ]; then
		printf 'FAIL: forgejo binary missing (required in CI)\n'
		exit 1
	fi
	printf 'skipped: no forgejo binary\n'
	exit 0
}

trap 'trap "" HUP INT TERM; stop_server; rm -rf -- "${scratch:?}"' EXIT

seed_npm_cargo_and_git() {
	admin_pass=LivePass9876!
	expect_status 0 'password sets admin web password over PTY' \
		run_in_host python3 -I "$repo_root/test/forgejo-pty.py" \
		--inputs "$admin_pass|$admin_pass" --timeout 15 -- \
		"$host_root/usr/local/bin/aegis-forgejo" password

	(umask 077 && printf 'user = "%s:%s"\n' forge_admin "$admin_pass" \
		>"$host/curl-basic") || exit 1
	basic_code=$(curl --silent --noproxy '*' -K "$host/curl-basic" \
		-o /dev/null -w '%{http_code}' \
		"http://127.0.0.1:$http_port/api/v1/user") || basic_code=
	expect 'new admin password authenticates via HTTP Basic Auth' \
		test "$basic_code" = 200

	orgs_json=$(curl --silent --fail --noproxy '*' -K "$host/curl-basic" \
		"http://127.0.0.1:$http_port/api/v1/user/orgs") || orgs_json=
	expect 'live Forgejo has exactly two private organizations: mirrors and packages' \
		test "$(printf '%s' "$orgs_json" |
			jq -r 'map(select(.visibility == "private") | .username) | sort | join(",")')" = \
		'mirrors,packages'
	expect 'total live organization count is 2' test \
		"$(printf '%s' "$orgs_json" | jq 'length')" -eq 2

	cat >"$host/git-askpass.sh" <<EOF || exit 1
#!/bin/sh
case \$1 in
	*Username* | *username*) printf '%s\n' forge_admin ;;
	*) printf '%s\n' "$admin_pass" ;;
esac
EOF
	chmod 700 "$host/git-askpass.sh" || exit 1

	expect_status 0 'creates private repository through Forgejo API' \
		curl --silent --fail --noproxy '*' -K "$host/curl-basic" \
		-H 'Content-Type: application/json' \
		-d '{"name":"sample","private":true}' \
		"http://127.0.0.1:$http_port/api/v1/user/repos"

	mkdir -p "$host/seed-work" || exit 1
	run_isolated_git -C "$host/seed-work" init -q -b main || exit 1
	printf 'hello-restored\n' >"$host/seed-work/README.md"
	run_isolated_git -C "$host/seed-work" add README.md || exit 1
	run_isolated_git -C "$host/seed-work" commit -q -m 'init' || exit 1
	expected_head=$(run_isolated_git -C "$host/seed-work" rev-parse main)
	repo_url=http://127.0.0.1:$http_port/forge_admin/sample.git
	expect_status 0 'pushes git repository to live Forgejo over HTTP' \
		run_git_http -C "$host/seed-work" push -q "$repo_url" main

	pub_tok=$(aegis_forgejo token publish) || exit 1
	read_tok=$(aegis_forgejo token read) || exit 1
	read_tok2=$(aegis_forgejo token read) || exit 1
	expect 'back-to-back same-second token read produces distinct tokens' \
		test -n "$read_tok2" -a "$read_tok" != "$read_tok2"
	printf '%s\n' "$pub_tok" >"$host/pub-tok"
	printf '%s\n' "$read_tok" >"$host/read-tok"

	cargo_usable=0
	if command -v cargo >/dev/null 2>&1 && cargo --version >/dev/null 2>&1; then
		cargo_usable=1
	elif [ -n "${CI:-}" ]; then
		fail 'cargo is unavailable in CI'
	else
		printf 'skipped: cargo toolchain unavailable in this environment\n'
		write_stub "$host_bin/cargo" <<'EOF'
[ "${1:-}" = login ] && cat >/dev/null
EOF
	fi

	client_home=$host/client-home
	client_xdg=$host/client-xdg
	client_npmrc=$client_xdg/node/npmrc
	client_cargo_home=$host/cargo-pub
	read_cargo_home=$host/cargo-read
	mkdir -p "$client_home" "$client_xdg" "$client_cargo_home" \
		"$read_cargo_home" "$host/npm-cache" || exit 1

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
[ "${1:-}" != true ] || exit 0
exec "$@"
EOF
	expect_status 0 'aegis-forgejo-client apply --auto-login configures client and publish token' \
		run_client_env "$host_root/usr/local/bin/aegis-forgejo-client" apply --auto-login </dev/null
	expect_status 0 'repeat apply --auto-login keeps existing live credentials' \
		run_client_env "$host_root/usr/local/bin/aegis-forgejo-client" apply --auto-login </dev/null

	published_tgz_sha=
	published_crate_sha=
	expected_exports=0
	if command -v npm >/dev/null 2>&1; then
		mkdir -p "$host/npm-pkg" "$host/npm-packed" "$host/npm-cons" \
			"$host/npm-noauth" || exit 1
		printf '{"name":"@priv/hello","version":"1.0.0","main":"index.js","license":"UNLICENSED"}\n' \
			>"$host/npm-pkg/package.json"
		printf 'module.exports = () => "hello-private-npm";\n' \
			>"$host/npm-pkg/index.js"
		run_in_dir "$host/npm-pkg" run_client_env npm pack --silent \
			--pack-destination "$host/npm-packed" >/dev/null || exit 1
		published_tgz=$host/npm-packed/priv-hello-1.0.0.tgz
		published_tgz_sha=$(sha256sum "$published_tgz" | awk '{print $1}')
		expect_status 0 'npm publish uploads @priv/hello to private org' \
			run_client_env npm publish "$published_tgz"
		expected_exports=$((expected_exports + 1))

		saved_npmrc=$client_npmrc
		saved_cargo=$client_cargo_home
		client_npmrc=$host/read-npmrc
		client_cargo_home=$read_cargo_home
		run_client_env "$host_root/usr/local/bin/aegis-forgejo-client" apply \
			>/dev/null || exit 1
		run_client_env "$host_root/usr/local/bin/aegis-forgejo-client" login \
			<"$host/read-tok" >/dev/null || exit 1
		printf '{"name":"cons","version":"1.0.0","dependencies":{"@priv/hello":"1.0.0"}}\n' \
			>"$host/npm-cons/package.json"
		expect_status 0 'npm install succeeds with read token' \
			run_in_dir "$host/npm-cons" run_client_env npm install --offline=false
		client_npmrc=$saved_npmrc
		client_cargo_home=$saved_cargo

		printf '@priv:registry=http://127.0.0.1:%s/api/packages/packages/npm/\n' \
			"$http_port" >"$host/noauth-npmrc"
		printf '{"name":"noauth","version":"1.0.0","dependencies":{"@priv/hello":"1.0.0"}}\n' \
			>"$host/npm-noauth/package.json"
		expect_status 1 'npm install without token fails under REQUIRE_SIGNIN_VIEW' \
			run_in_dir "$host/npm-noauth" env "HOME=$client_home" \
			"NPM_CONFIG_USERCONFIG=$host/noauth-npmrc" \
			"NPM_CONFIG_CACHE=$host/npm-cache-noauth" \
			NO_PROXY=127.0.0.1,localhost no_proxy=127.0.0.1,localhost \
			npm install --offline=false
	elif [ -n "${CI:-}" ]; then
		fail 'npm is unavailable in CI'
	else
		printf 'skipped: npm unavailable in this environment\n'
	fi

	if [ "$cargo_usable" -eq 1 ]; then
		mkdir -p "$host/crate-a/src" "$host/crate-cons/src" || exit 1
		printf '[package]\nname = "priv-hello"\nversion = "0.1.0"\nedition = "2021"\ndescription = "test"\nlicense = "MIT"\npublish = ["private"]\n' \
			>"$host/crate-a/Cargo.toml"
		printf 'pub fn hi() -> &'\''static str { "hi" }\n' >"$host/crate-a/src/lib.rs"
		expect_status 0 'cargo publish uploads crate using applied environment.d' \
			run_in_dir "$host/crate-a" run_with_applied_env \
			cargo publish --registry private --allow-dirty
		published_crate=$(find "$host/crate-a/target/package" -type f \
			-name 'priv-hello-0.1.0.crate' | head -n 1)
		expect 'cargo publish produced .crate archive in target/package' \
			test -f "$published_crate"
		published_crate_sha=$(sha256sum "$published_crate" | awk '{print $1}')
		expect 'published .crate SHA-256 is non-empty' test -n "$published_crate_sha"
		expected_exports=$((expected_exports + 1))

		printf '[package]\nname = "cons"\nversion = "0.1.0"\nedition = "2021"\npublish = false\n[dependencies]\npriv-hello = { version = "0.1", registry = "private" }\n' \
			>"$host/crate-cons/Cargo.toml"
		printf 'fn main() { println!("{}", priv_hello::hi()); }\n' \
			>"$host/crate-cons/src/main.rs"
		client_cargo_home=$host/cargo-noauth
		mkdir -p "$client_cargo_home" || exit 1
		expect_status 101 'cargo build without token fails' \
			run_in_dir "$host/crate-cons" run_with_applied_env cargo build
		client_cargo_home=$read_cargo_home
		run_client_env "$host_root/usr/local/bin/aegis-forgejo-client" login \
			<"$host/read-tok" >/dev/null || exit 1
		expect_status 0 'cargo run succeeds with read token' \
			run_in_dir "$host/crate-cons" run_with_applied_env cargo run --quiet
	fi

	expect_status 0 'aegis-forgejo export downloads published packages' \
		aegis_forgejo export "$host/exported"
	expect 'export manifest.json records expected package count' test \
		"$(jq 'length' "$host/exported/manifest.json")" -eq "$expected_exports"
	if [ -n "$published_tgz_sha" ]; then
		exported_tgz=$(find "$host/exported/npm" -type f -name '*.tgz' | head -n 1)
		expect 'exported npm tarball exists' test -f "$exported_tgz"
		expect 'exported npm tarball matches published SHA-256' test \
			"$(sha256sum "$exported_tgz" | awk '{print $1}')" = "$published_tgz_sha"
	fi
	if [ "$cargo_usable" -eq 1 ]; then
		exported_crate=$(find "$host/exported/cargo" -type f -name '*.crate' | head -n 1)
		expect 'exported cargo crate exists' test -f "$exported_crate"
		expect 'exported cargo crate matches published SHA-256' test \
			"$(sha256sum "$exported_crate" | awk '{print $1}')" = "$published_crate_sha"
	fi
}

test_end_to_end_live_forgejo() {
	make_host binary
	rm -f -- "$host_bin/curl"
	ln -sf "$forgejo_binary" "$host_root/usr/bin/forgejo" || exit 1
	mkdir -p "$host_root/var/lib/forgejo" "$host_root/var/log/forgejo" \
		"$host/backup" || exit 1
	http_port=$(pick_free_port 0) || exit 1
	first_port=$http_port
	other_port=$(pick_free_port 1) || exit 1
	while [ "$other_port" -eq "$first_port" ]; do
		other_port=$(pick_free_port 1) || exit 1
	done
	write_instance_env "INSTANCE_URL=http://localhost:$http_port" "HTTP_PORT=$http_port" \
		ADMIN_NAME=forge_admin ADMIN_EMAIL=admin@example.invalid \
		PACKAGE_OWNER=packages MIRROR_OWNER=mirrors \
		CARGO_REGISTRY=private NPM_SCOPE=@priv "BACKUP_DIR=$host/backup"
	expect_status 0 'configure succeeds with real forgejo secret generator' \
		aegis_forgejo configure
	checksums_before=$(secret_checksums)
	rendered_before=$(cat "$host_root/etc/forgejo/app.ini")

	work_before_start=$(snapshot_forgejo_work)
	expect_status 1 'status before first server start exits 1' \
		aegis_forgejo status
	expect 'status before first start leaves var/lib/forgejo untouched' test \
		"$(snapshot_forgejo_work)" = "$work_before_start"

	if start_real_forgejo; then
		pass 'Forgejo starts with rendered app.ini and passes /api/healthz'
	else
		fail 'Forgejo starts with rendered app.ini and passes /api/healthz'
		print_server_logs
	fi

	init_pass=InitSetupPass12!
	setup_pw_re='(?:(?:New|Confirm) password for [^:\r\n]*|GitHub token [(]Enter to skip[)]): '
	expect_status 0 'first interactive setup creates admin, credential, orgs and password' \
		run_in_host python3 -I "$repo_root/test/forgejo-pty.py" \
		--inputs "$init_pass|$init_pass|" --prompt-regex "$setup_pw_re" \
		--timeout 20 -- "$host_root/usr/local/bin/aegis-forgejo" setup
	expect 'first interactive setup never echoes password' \
		output_lacks "$init_pass"
	(umask 077 && printf 'user = "%s:%s"\n' forge_admin "$init_pass" \
		>"$host/curl-init") || exit 1
	init_basic_code=$(curl --silent --noproxy '*' -K "$host/curl-init" \
		-o /dev/null -w '%{http_code}' \
		"http://127.0.0.1:$http_port/api/v1/user") || init_basic_code=
	expect 'initial setup password authenticates via HTTP Basic Auth' \
		test "$init_basic_code" = 200
	expect 'first interactive setup leaves the skipped GitHub token pending' \
		output_has 'pending: GitHub token'
	cred_first=$(cat "$host_root/etc/credstore.encrypted/aegis-forgejo-api")
	use_api_token_as_github_token
	expect_status 0 'second interactive setup is idempotent without prompting' \
		run_in_host python3 -I "$repo_root/test/forgejo-pty.py" \
		--inputs '' --prompt-regex "$setup_pw_re" --timeout 15 -- \
		"$host_root/usr/local/bin/aegis-forgejo" setup
	expect 'second setup reports Setup complete' output_has 'Setup complete.'
	expect 'second setup keeps existing API credential unchanged' test \
		"$(cat "$host_root/etc/credstore.encrypted/aegis-forgejo-api")" = "$cred_first"
	admin_rows=$(env -u GITEA_WORK_DIR -u GITEA_CUSTOM -u FORGEJO_WORK_DIR \
		-u FORGEJO_CUSTOM "$host_root/usr/bin/forgejo" \
		--work-path "$host_root/var/lib/forgejo" \
		--config "$host_root/etc/forgejo/app.ini" admin user list --admin |
		awk '$1 ~ /^[0-9]+$/ { count++ } END { print count + 0 }')
	expect 'live Forgejo has exactly one admin user after two setups' \
		test "$admin_rows" -eq 1

	seed_npm_cargo_and_git
	stop_server

	work_after_stop=$(snapshot_forgejo_work)
	expect_status 1 'status while server is stopped exits 1' \
		aegis_forgejo status
	expect 'status while stopped still reports valid admin user from DB copy' \
		grep -qxF 'valid: admin user forge_admin' "$command_output"
	expect 'status while stopped leaves var/lib/forgejo completely untouched' test \
		"$(snapshot_forgejo_work)" = "$work_after_stop"

	expect_status 0 'app.ini matches rendered template after startup and setup' \
		run_job render-app-ini.sh --check
	expect 'Forgejo leaves app.ini unmodified after startup and setup' test \
		"$(cat "$host_root/etc/forgejo/app.ini")" = "$rendered_before"
	expect 'Forgejo leaves secret files unchanged' test "$(secret_checksums)" = \
		"$checksums_before"

	expect_status 0 'backup.sh creates archive of live Forgejo instance' \
		run_job backup.sh
	archive=$(find "$host/backup" -maxdepth 1 -type f -name 'forgejo-*.tar.zst')
	expect 'backup archive exists' test -f "$archive"
	expect_status 0 'restore --verify passes on real Forgejo backup' \
		aegis_forgejo restore --verify "$archive"

	rm -rf -- "$host_root/var/lib/forgejo" "$host_root/etc/forgejo" \
		"$host_root/etc/credstore.encrypted/aegis-forgejo-api"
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

	write_stub "$host_bin/curl" <<'EOF'
exit 0
EOF
	expect_status 0 'restore replaces second instance from archive' \
		aegis_forgejo restore "$archive"
	rm -f -- "$host_bin/curl"
	expect 'restored secrets match original instance' test \
		"$(secret_checksums)" = "$checksums_before"

	if start_real_forgejo; then
		pass 'restored Forgejo instance starts cleanly and passes /api/healthz'
	else
		fail 'restored Forgejo instance starts cleanly and passes /api/healthz'
		print_server_logs
	fi

	expect_status 0 'post-restore setup mints new API credential when missing' \
		aegis_forgejo setup --no-prompt
	expect 'new API credential differs from pre-restore credential' test \
		"$(cat "$host_root/etc/credstore.encrypted/aegis-forgejo-api")" != "$cred_first"

	if [ -n "$published_tgz_sha" ]; then
		npm_meta_url=http://127.0.0.1:$http_port/api/packages/packages/npm/@priv/hello
		anon_code=$(curl --silent --noproxy '*' -o /dev/null -w '%{http_code}' \
			"$npm_meta_url") || anon_code=
		expect 'restored Forgejo requires authentication for npm package reads' \
			test "$anon_code" = 401
		auth_code=$(curl --silent --noproxy '*' -K "$host/curl-basic" \
			-o "$host/restored-npm-meta.json" -w '%{http_code}' "$npm_meta_url") ||
			auth_code=
		expect 'restored Forgejo serves published npm metadata to authenticated user' \
			test "$auth_code" = 200
		npm_tgz_url=$(jq -r '.versions["1.0.0"].dist.tarball' \
			"$host/restored-npm-meta.json")
		expect_status 0 'restored Forgejo downloads published npm tarball bytes' \
			curl --silent --fail --noproxy '*' -K "$host/curl-basic" \
			-o "$host/restored-npm.tgz" "$npm_tgz_url"
		expect 'restored npm tarball SHA-256 matches original published digest' test \
			"$(sha256sum "$host/restored-npm.tgz" | awk '{print $1}')" = \
			"$published_tgz_sha"
	fi
	if [ -n "$published_crate_sha" ]; then
		crate_dl_url=http://127.0.0.1:$http_port/api/packages/packages/cargo/api/v1/crates/priv-hello/0.1.0/download
		anon_crate=$(curl --silent --noproxy '*' -o /dev/null -w '%{http_code}' \
			"$crate_dl_url") || anon_crate=
		expect 'restored Forgejo requires authentication for cargo crate reads' \
			test "$anon_crate" = 401
		auth_crate=$(curl --silent --noproxy '*' -K "$host/curl-basic" \
			-o "$host/restored.crate" -w '%{http_code}' "$crate_dl_url") ||
			auth_crate=
		expect 'restored Forgejo serves published cargo crate to authenticated user' \
			test "$auth_crate" = 200
		expect 'restored cargo crate SHA-256 matches original published digest' test \
			"$(sha256sum "$host/restored.crate" | awk '{print $1}')" = \
			"$published_crate_sha"
	fi
	expect_status 0 'restored Forgejo serves git clone over HTTP' \
		run_git_http clone -q "$repo_url" "$host/restored-clone"
	expect 'cloned repository head matches original commit' test \
		"$(run_isolated_git -C "$host/restored-clone" rev-parse HEAD)" = "$expected_head"
	expect 'cloned repository content matches original file' test \
		"$(cat "$host/restored-clone/README.md")" = hello-restored
	stop_server
}

test_end_to_end_live_forgejo
finish_tests
