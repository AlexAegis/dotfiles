#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

make_setup_host() {
	make_host "$1"
	mkdir -p "$host/backup" || exit 1
	write_instance_env INSTANCE_URL=http://forge.test:3300 ADMIN_NAME=forge-admin \
		ADMIN_EMAIL=admin@mail.test PACKAGE_OWNER=packages MIRROR_OWNER=mirrors \
		CARGO_REGISTRY=private NPM_SCOPE=@private "BACKUP_DIR=$host/backup"
	seed_github_credential
	aegis_forgejo configure >/dev/null || exit 1
	: >"$host_log"
}

test_setup_guards() {
	make_host no-config
	expect_status 1 'setup refuses before configure' aegis_forgejo setup
	expect 'setup reports invalid configuration' \
		output_has 'invalid configuration: run aegis-forgejo configure first'
	expect 'refused setup invokes no forgejo CLI' \
		not_logged_regex '^forgejo .* admin '

	make_setup_host unhealthy
	set_stub curl-status 7
	expect_status 1 'setup refuses when /api/healthz does not answer' \
		aegis_forgejo setup
	expect 'unhealthy setup creates no admin user via CLI' \
		not_logged_regex '^forgejo .* admin user create'
	expect 'unhealthy setup writes no admin user record' \
		test ! -e "$host/stubs/admin-users"
}

test_setup_pending_states() {
	make_host unset-names
	write_instance_env ADMIN_NAME= ADMIN_EMAIL= PACKAGE_OWNER= \
		MIRROR_OWNER= CARGO_REGISTRY= NPM_SCOPE= BACKUP_DIR=
	aegis_forgejo configure >/dev/null || exit 1
	: >"$host_log"
	expect_status 0 'setup --no-prompt exits 0 when instance keys are unset' \
		aegis_forgejo setup --no-prompt
	if output_has "pending: set ADMIN_NAME in $host_root/etc/aegis-forgejo/instance.local.env" &&
		output_has "pending: set ADMIN_EMAIL in $host_root/etc/aegis-forgejo/instance.local.env" &&
		output_has "pending: set BACKUP_DIR in $host_root/etc/aegis-forgejo/instance.local.env" &&
		output_has "pending: set PACKAGE_OWNER in $host_root/etc/aegis-forgejo/instance.local.env" &&
		output_has "pending: set MIRROR_OWNER in $host_root/etc/aegis-forgejo/instance.local.env" &&
		output_has 'Continue with: sudo aegis-forgejo setup'; then
		pass 'setup reports all missing keys as pending and prints continuation hint'
	else
		fail 'setup reports all missing keys as pending and prints continuation hint'
	fi
	expect 'pending setup creates no admin user or credential' test \
		! -e "$host_root/etc/credstore.encrypted/aegis-forgejo-api"

	make_setup_host no-backup-dir
	write_instance_env INSTANCE_URL=http://forge.test:3300 ADMIN_NAME=forge-admin \
		ADMIN_EMAIL=admin@mail.test PACKAGE_OWNER=packages MIRROR_OWNER=mirrors \
		BACKUP_DIR=
	set_stub generated-token "${stub_secret}-api-1"
	set_stub api-expected-token "${stub_secret}-api-1"
	set_stub api-user-body '{"login":"forge-admin"}'
	expect_status 0 'setup creates admin and API credential while BACKUP_DIR is unset' \
		aegis_forgejo setup </dev/null
	expect 'setup leaves organizations pending while BACKUP_DIR is unset' \
		output_has 'pending: set BACKUP_DIR in '
	expect 'setup creates no package owner while BACKUP_DIR is unset' \
		test ! -e "$host/stubs/org-packages"

	make_setup_host disabled-backup-timer
	set_stub enabled-aegis-forgejo-backup.timer 1
	set_stub generated-token "${stub_secret}-api-2"
	set_stub api-expected-token "${stub_secret}-api-2"
	set_stub api-user-body '{"login":"forge-admin"}'
	expect_status 0 'setup leaves organizations pending when backup timer is disabled' \
		aegis_forgejo setup </dev/null
	expect 'setup reports disabled backup timer as pending' \
		output_has 'pending: enable aegis-forgejo-backup.timer'
	expect 'setup creates no package owner while backup timer is disabled' \
		test ! -e "$host/stubs/org-packages"
}

test_setup_creates_and_rechecks_artifacts() {
	make_setup_host full
	set_stub generated-token "${stub_secret}-api-full"
	set_stub api-expected-token "${stub_secret}-api-full"
	set_stub api-user-body '{"login":"forge-admin"}'
	expect_status 0 'first setup creates admin, credential and both private orgs' \
		aegis_forgejo setup </dev/null
	if output_has 'Created admin user: forge-admin' &&
		output_has "Created API credential: $host_root/etc/credstore.encrypted/aegis-forgejo-api" &&
		output_has 'Created private organization: packages' &&
		output_has 'Created private organization: mirrors' &&
		output_has 'Setup complete.'; then
		pass 'first setup prints created artifacts and completion line'
	else
		fail 'first setup prints created artifacts and completion line'
	fi
	expect 'API credential has mode 400' test \
		"$(stat -c %a "$host_root/etc/credstore.encrypted/aegis-forgejo-api")" = 400
	expect 'API token scope includes admin, org, repo, package and user' \
		grep -qF -- '--scopes write:organization,write:repository,read:package,read:user,write:admin' \
		"$host_log"

	: >"$host_log"
	expect_status 0 'second setup is idempotent' aegis_forgejo setup </dev/null
	expect 'second setup does not recreate admin user' \
		not_logged_regex '^forgejo .* admin user create'
	expect 'second setup does not mint a new API token' \
		not_logged_regex '^forgejo .* generate-access-token'

	make_setup_host same-owners
	write_instance_env INSTANCE_URL=http://forge.test:3300 ADMIN_NAME=forge-admin \
		ADMIN_EMAIL=admin@mail.test PACKAGE_OWNER=shared MIRROR_OWNER=shared \
		"BACKUP_DIR=$host/backup"
	seed_valid_setup_stubs forge-admin shared shared
	rm -f -- "$host/stubs/org-shared" "$host/stubs/api-calls.log"
	expect_status 0 'setup deduplicates identical PACKAGE_OWNER and MIRROR_OWNER' \
		aegis_forgejo setup
	expect 'identical owners issue only one POST /api/v1/orgs' test \
		"$(grep -cxF 'POST api/v1/orgs' "$host/stubs/api-calls.log")" -eq 1

	make_setup_host rotate-401-403-500-and-decrypt
	seed_valid_setup_stubs forge-admin packages mirrors
	write_stub "$host_bin/date" <<'EOF'
case "${1:-}" in
	+%s) printf '1700000000\n' ;;
	*) printf '20261221T033000Z\n' ;;
esac
EOF
	orig_cred=$(cat "$host_root/etc/credstore.encrypted/aegis-forgejo-api")
	set_stub api-user-code 500
	: >"$host_log"
	expect_status 1 'HTTP 500 on existing valid credential exits 1' \
		aegis_forgejo setup
	expect 'HTTP 500 mints no new token' \
		not_logged_regex 'generate-access-token'
	expect 'HTTP 500 leaves existing credential unchanged' test \
		"$(cat "$host_root/etc/credstore.encrypted/aegis-forgejo-api")" = "$orig_cred"

	set_stub api-user-code 200
	set_stub api-transport-status 1
	: >"$host_log"
	expect_status 1 'transport error on existing valid credential exits 1' \
		aegis_forgejo setup
	expect 'transport error mints no new token' \
		not_logged_regex 'generate-access-token'
	expect 'transport error leaves existing credential unchanged' test \
		"$(cat "$host_root/etc/credstore.encrypted/aegis-forgejo-api")" = "$orig_cred"
	set_stub api-transport-status 0

	set_stub api-expected-token "${stub_secret}-api-401-new"
	set_stub generated-token "${stub_secret}-api-401-new"
	: >"$host_log"
	expect_status 0 'HTTP 401 rotates existing credential to fresh token' \
		aegis_forgejo setup
	expect 'HTTP 401 triggered generate-access-token' \
		grep -qF -- 'generate-access-token' "$host_log"
	expect 'HTTP 401 replaced stored encrypted credential' test \
		"$(cat "$host_root/etc/credstore.encrypted/aegis-forgejo-api")" != "$orig_cred"

	set_stub api-user-code 403
	set_stub generated-token "${stub_secret}-api-403"
	expect_status 1 '403 triggers token regeneration and fails if new check still fails' \
		aegis_forgejo setup
	setup_tok_names=$(grep 'generate-access-token' "$host_log" |
		sed -n 's/.*--token-name \([^ ]*\).*/\1/p' | sort -u | wc -l)
	expect 'two same-second setup rotations use distinct random token names' \
		test "$setup_tok_names" -eq 2
	rm -f -- "$host_bin/date"

	set_stub api-user-code 200
	set_stub api-expected-token "${stub_secret}-api-newkey"
	set_stub generated-token "${stub_secret}-api-newkey"
	rm -f -- "$host_root/etc/credstore.encrypted/aegis-forgejo-api"
	printf 'WRONG-HOST-CIPHERTEXT\n' \
		>"$host_root/etc/credstore.encrypted/aegis-forgejo-api" || exit 1
	chmod 400 "$host_root/etc/credstore.encrypted/aegis-forgejo-api" || exit 1
	mkdir -p "$host/stale-creds" || exit 1
	printf 'stale-token\n' >"$host/stale-creds/forgejo-api"
	expect_status 0 'setup rotates corrupt credential even when stale CREDENTIALS_DIRECTORY is set' \
		run_in_host env "CREDENTIALS_DIRECTORY=$host/stale-creds" \
		"$host_root/usr/local/bin/aegis-forgejo" setup

	make_setup_host unknown-and-json-edge
	seed_valid_setup_stubs forge-admin packages mirrors
	set_stub api-user-body '{"login":"","username":"forge-admin"}'
	: >"$host_log"
	expect_status 0 'empty login falls back to username as valid' aegis_forgejo setup
	expect 'valid username fallback mints no new token' \
		not_logged_regex 'generate-access-token'

	set_stub api-user-body '{"login":""}'
	: >"$host_log"
	expect_status 1 'empty login without username is treated as unknown' \
		aegis_forgejo setup
	expect 'empty login unknown result mints no new token' \
		not_logged_regex 'generate-access-token'

	set_stub api-user-body 'not-json'
	: >"$host_log"
	expect_status 1 'non-JSON 200 on /api/v1/user is treated as unknown' \
		aegis_forgejo setup
	expect 'non-JSON unknown result mints no new token' \
		not_logged_regex 'generate-access-token'

	set_stub api-user-body '{"login":"forge-admin"}'
	set_stub api-org-packages-code 500
	rm -f -- "$host/stubs/api-calls.log"
	expect_status 1 'HTTP 500 on org check is unknown and creates no org' \
		aegis_forgejo setup
	expect '500 org check sends no POST /api/v1/orgs' test \
		"$(grep -cxF 'POST api/v1/orgs' "$host/stubs/api-calls.log" || true)" -eq 0

	set_stub api-org-packages-code 200
	set_stub api-org-packages-body '{"visibility":""}'
	expect_status 1 'empty org visibility is treated as unknown' aegis_forgejo setup

	rm -f -- "$host/stubs/api-org-packages-code" "$host/stubs/api-org-packages-body"
	set_stub org-packages public
	expect_status 1 'setup refuses existing non-private organization' \
		aegis_forgejo setup
	expect 'non-private org error explains visibility mismatch' \
		output_has 'organization packages exists but is not private'

	make_setup_host cred-dir-and-multiline
	seed_valid_setup_stubs forge-admin packages mirrors
	mkdir -p "$host/unit-creds" || exit 1
	printf '%s\n' "${stub_secret}-api-token" >"$host/unit-creds/forgejo-api"
	rm -f -- "$host_root/etc/credstore.encrypted/aegis-forgejo-api" "$host_bin/systemd-creds"
	cat >"$scratch/cred-probe.sh" <<'EOF' || exit 1
aegis_forgejo_library_dir=$1
. "$aegis_forgejo_library_dir/library.sh"
aegis_forgejo_load_instance || exit 1
aegis_forgejo_check_api_credential forge-admin "$2/tok" "$2/resp" "${3:-credstore}"
EOF
	expect_status 0 'unit source check returns valid from CREDENTIALS_DIRECTORY without systemd-creds' \
		run_in_host env "CREDENTIALS_DIRECTORY=$host/unit-creds" \
		sh "$scratch/cred-probe.sh" "$host_root/usr/local/libexec/aegis-forgejo" "$host" unit
	expect 'unit source probe printed exact line valid' \
		grep -qxF valid "$command_output"

	printf 'tok-a\ntok-b\n' >"$host/unit-creds/forgejo-api"
	expect_status 0 'multi-line unit credential check runs cleanly' \
		run_in_host env "CREDENTIALS_DIRECTORY=$host/unit-creds" \
		sh "$scratch/cred-probe.sh" "$host_root/usr/local/libexec/aegis-forgejo" "$host" unit
	expect 'multi-line unit credential prints exact line invalid' \
		grep -qxF invalid "$command_output"

	rm -rf -- "$host/unit-creds"
	printf 'ENC:dummy\n' >"$host_root/etc/credstore.encrypted/aegis-forgejo-api"
	chmod 400 "$host_root/etc/credstore.encrypted/aegis-forgejo-api" || exit 1
	mkdir -p "$host/no-creds-bin" || exit 1
	for util in awk cat dirname grep id readlink rm sed stat tr; do
		ln -s "$(command -v "$util")" "$host/no-creds-bin/$util" || exit 1
	done
	expect_status 0 'missing systemd-creds probe exits 0 with unknown' \
		env "PATH=$host/no-creds-bin" "AEGIS_FORGEJO_TEST_ROOT=$host_root" \
		/bin/sh "$scratch/cred-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" "$host" credstore
	expect 'missing systemd-creds prints exact line unknown' \
		grep -qxF unknown "$command_output"

	make_setup_host numeric-admin-names
	printf '1    10e1 a@mail.test true\n2    001 b@mail.test true\n' \
		>"$host/stubs/admin-users"
	cat >"$scratch/admin-probe.sh" <<'EOF' || exit 1
aegis_forgejo_library_dir=$1
. "$aegis_forgejo_library_dir/library.sh"
aegis_forgejo_check_admin_user "$2"
EOF
	expect_status 0 'numeric check for 100 runs cleanly' \
		run_in_host sh "$scratch/admin-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" 100
	expect '100 does not match existing admin 10e1' \
		grep -qxF invalid "$command_output"
	expect_status 0 'numeric check for 1 runs cleanly' \
		run_in_host sh "$scratch/admin-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" 1
	expect '1 does not match existing admin 001' \
		grep -qxF invalid "$command_output"
	expect_status 0 'exact check for 10e1 runs cleanly' \
		run_in_host sh "$scratch/admin-probe.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" 10e1
	expect '10e1 matches 10e1 exactly' grep -qxF valid "$command_output"
}

test_token_command_and_step5() {
	make_setup_host tokens
	expect_status 1 'token publish fails before admin account exists' \
		aegis_forgejo token publish
	expect 'token error reports invalid admin user' \
		output_has 'admin user is not valid: forge-admin'

	seed_valid_setup_stubs forge-admin packages mirrors
	write_stub "$host_bin/date" <<'EOF'
case "${1:-}" in
	+%s) printf '1700000000\n' ;;
	*) printf '20261221T033000Z\n' ;;
esac
EOF
	set_stub generated-token "${stub_secret}-pub-tok"
	: >"$host_log"
	expect_status 0 'first token publish succeeds with fixed date' \
		aegis_forgejo token publish
	expect 'token publish prints only raw token on stdout' test \
		"$(cat "$command_output")" = "${stub_secret}-pub-tok"
	expect 'token publish requests write:package scope' \
		grep -qF -- '--scopes write:package --raw' "$host_log"
	expect_status 0 'second token publish in same second succeeds' \
		aegis_forgejo token publish
	tok_names=$(grep 'generate-access-token' "$host_log" |
		sed -n 's/.*--token-name \([^ ]*\).*/\1/p' | sort -u | wc -l)
	expect 'same-second token calls use distinct random-suffixed names' \
		test "$tok_names" -eq 2
	rm -f -- "$host_bin/date"

	set_stub generated-token "${stub_secret}-read-tok"
	: >"$host_log"
	expect_status 0 'token read succeeds for valid admin user' \
		aegis_forgejo token read
	expect 'token read requests read:package scope' \
		grep -qF -- '--scopes read:package --raw' "$host_log"

	set_stub generated-token 'bad token with spaces'
	expect_status 1 'token fails on malformed token output' \
		aegis_forgejo token read
	set_stub token-gen-status 1
	expect_status 1 'token fails when forgejo CLI exits non-zero' \
		aegis_forgejo token read
	set_stub token-gen-status 0
	write_instance_env INSTANCE_URL=http://forge.test:3300 ADMIN_NAME= "BACKUP_DIR=$host/backup"
	expect_status 1 'token fails when ADMIN_NAME is unset' \
		aegis_forgejo token read
	expect 'unset ADMIN_NAME token error names instance.local.env' \
		output_has "$host_root/etc/aegis-forgejo/instance.local.env: ADMIN_NAME is not set"

	write_instance_env INSTANCE_URL=http://forge.test:3300 ADMIN_NAME=forge-admin \
		"BACKUP_DIR=$host/backup"
	printf 'INSTANCE_URL=http://drifted.test:3300\n' >"$host_root/etc/aegis-forgejo/instance.env"
	expect_status 1 'direct token.sh refuses drifted instance.env' \
		run_job token.sh publish
	expect 'direct token.sh reports invalid configuration' \
		output_has 'invalid configuration: run aegis-forgejo configure first'

	make_setup_host step5
	seed_valid_setup_stubs forge-admin packages mirrors
	expect_status 0 'step 5 runs aegis-forgejo setup cleanly' \
		run_in_host "$host_root/usr/local/bin/aegis-forgejo" setup </dev/null
}

test_setup_guards
test_setup_pending_states
test_setup_creates_and_rechecks_artifacts
test_token_command_and_step5
finish_tests
