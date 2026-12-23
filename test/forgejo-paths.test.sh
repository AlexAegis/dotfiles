#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

test_root=$scratch/test-root
root_bin=$scratch/root-bin
path_names='^aegis_forgejo_[a-z_]*_(dir|file|bin|binary|manifest|ini)='
mkdir -p "$root_bin" || exit 1
cat >"$root_bin/id" <<'EOF' || exit 1
#!/bin/sh
[ "$*" != -u ] || {
	printf '0\n'
	exit 0
}
exec /usr/bin/id "$@"
EOF
chmod +x "$root_bin/id" || exit 1

cat >"$scratch/print-paths.sh" <<'EOF' || exit 1
. "$1"
set | grep '^aegis_forgejo_'
EOF

print_paths() {
	env "$@" sh "$scratch/print-paths.sh" "$forgejo_resources/paths.sh"
}

value_of() {
	printf '%s\n' "$1" | sed -n "s/^aegis_forgejo_$2=//p" | tr -d "'"
}

mirror_overrides() {
	printf '%s %s %s %s %s %s\n' "$(value_of "$1" page_size)" \
		"$(value_of "$1" github_api_url)" "$(value_of "$1" github_page_size)" \
		"$(value_of "$1" migrate_service)" "$(value_of "$1" mirror_wait_seconds)" \
		"$(value_of "$1" github_wait_seconds)"
}

test_non_root_honors_test_root() {
	paths=$(print_paths "AEGIS_FORGEJO_TEST_ROOT=$test_root" \
		AEGIS_FORGEJO_TEST_HEALTH_WAIT_SECONDS=7 \
		AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS=5 \
		AEGIS_FORGEJO_TEST_STAMP_MAX_AGE_SECONDS=60 \
		AEGIS_FORGEJO_TEST_API_TIMEOUT_SECONDS=4 \
		AEGIS_FORGEJO_TEST_API_URL=http://127.0.0.1:4999 \
		AEGIS_FORGEJO_TEST_PAGE_SIZE=2 \
		AEGIS_FORGEJO_TEST_GITHUB_API_URL=http://127.0.0.1:4998 \
		AEGIS_FORGEJO_TEST_GITHUB_PAGE_SIZE=3 \
		AEGIS_FORGEJO_TEST_MIGRATE_SERVICE=git \
		AEGIS_FORGEJO_TEST_MIRROR_WAIT_SECONDS=6 \
		AEGIS_FORGEJO_TEST_GITHUB_WAIT_SECONDS=8) || exit 1
	prefixed_paths=$(printf '%s\n' "$paths" | grep -E "$path_names" |
		grep -v '^aegis_forgejo_root_dir=')
	path_count=$(printf '%s\n' "$prefixed_paths" | grep -c . || true)
	outside_count=$(printf '%s\n' "$prefixed_paths" |
		grep -cvF -- "$test_root/" || true)
	if [ "$path_count" -ge 20 ] && [ "$outside_count" -eq 0 ] &&
		[ "$(value_of "$paths" root_dir)" = "$test_root" ]; then
		pass "all $path_count managed paths are prefixed under AEGIS_FORGEJO_TEST_ROOT"
	else
		fail "all managed paths are prefixed under AEGIS_FORGEJO_TEST_ROOT \
($outside_count of $path_count outside)"
	fi
	expect 'non-root test root uses current user as admin and service owner' test \
		"$(value_of "$paths" admin_user):$(value_of "$paths" service_user)" = \
		"$(id -un):$(id -un)"
	expect 'non-root test root honors AEGIS_FORGEJO_TEST_HEALTH_WAIT_SECONDS' test \
		"$(value_of "$paths" health_wait_seconds)" = 7
	expect 'non-root test root honors AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS' test \
		"$(value_of "$paths" lock_wait_seconds)" = 5
	expect 'non-root test root honors client lock wait override' test \
		"$(value_of "$paths" client_lock_wait_seconds)" = 5
	expect 'non-root test root honors AEGIS_FORGEJO_TEST_STAMP_MAX_AGE_SECONDS' test \
		"$(value_of "$paths" stamp_max_age_seconds)" = 60
	expect 'non-root test root honors AEGIS_FORGEJO_TEST_API_TIMEOUT_SECONDS' test \
		"$(value_of "$paths" api_timeout_seconds)" = 4
	expect 'non-root test root honors AEGIS_FORGEJO_TEST_API_URL' test \
		"$(value_of "$paths" api_url_override)" = http://127.0.0.1:4999
	expect 'non-root test root honors mirror sync overrides' test \
		"$(mirror_overrides "$paths")" = '2 http://127.0.0.1:4998 3 git 6 8'
}

assert_real_paths() {
	if [ "$(value_of "$2" root_dir)" = '' ] &&
		[ "$(value_of "$2" app_ini)" = /etc/forgejo/app.ini ] &&
		[ "$(value_of "$2" secrets_dir)" = /etc/forgejo/secrets ] &&
		[ "$(value_of "$2" instance_file)" = /etc/aegis-forgejo/instance.env ] &&
		[ "$(value_of "$2" instance_local_file)" = /etc/aegis-forgejo/instance.local.env ] &&
		[ "$(value_of "$2" cli_bin)" = /usr/local/bin/aegis-forgejo ] &&
		[ "$(value_of "$2" lock_file)" = /run/aegis-forgejo.lock ] &&
		[ "$(value_of "$2" state_dir)" = /var/lib/aegis-forgejo ] &&
		[ "$(value_of "$2" work_dir)" = /var/lib/forgejo ] &&
		[ "$(value_of "$2" hosts_file)" = /etc/hosts ] &&
		[ "$(value_of "$2" credstore_dir)" = /etc/credstore.encrypted ] &&
		[ "$(value_of "$2" api_cred_file)" = /etc/credstore.encrypted/aegis-forgejo-api ] &&
		[ "$(value_of "$2" github_cred_file)" = /etc/credstore.encrypted/aegis-forgejo-github ] &&
		[ "$(value_of "$2" binary)" = /usr/bin/forgejo ] &&
		[ "$(value_of "$2" share_dir)" = /usr/local/share/aegis-forgejo ] &&
		[ "$(value_of "$2" user_units_dir)" = /etc/systemd/user ] &&
		[ "$(value_of "$2" admin_user)" = root ] &&
		[ "$(value_of "$2" service_user)" = forgejo ] &&
		[ "$(value_of "$2" service_group)" = forgejo ] &&
		[ "$(value_of "$2" health_wait_seconds)" = 120 ] &&
		[ "$(value_of "$2" lock_wait_seconds)" = 1800 ] &&
		[ "$(value_of "$2" client_lock_wait_seconds)" = 30 ] &&
		[ "$(value_of "$2" stamp_max_age_seconds)" = 129600 ] &&
		[ "$(value_of "$2" api_timeout_seconds)" = 15 ] &&
		[ "$(value_of "$2" api_url_override)" = '' ] &&
		[ "$(mirror_overrides "$2")" = '50 https://api.github.com 100 github 300 300' ] &&
		[ "$(value_of "$2" migrate_timeout_seconds)" = 3600 ] &&
		! printf '%s\n' "$2" | grep -qF -- "$test_root"; then
		pass "$1"
	else
		fail "$1"
		printf '%s\n' "$2" | sed 's/^/    /'
	fi
}

test_root_ignores_overrides() {
	paths=$(print_paths "PATH=$root_bin:$PATH" \
		"AEGIS_FORGEJO_TEST_ROOT=$test_root" \
		AEGIS_FORGEJO_TEST_HEALTH_WAIT_SECONDS=7 \
		AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS=5 \
		AEGIS_FORGEJO_TEST_STAMP_MAX_AGE_SECONDS=60 \
		AEGIS_FORGEJO_TEST_API_TIMEOUT_SECONDS=4 \
		AEGIS_FORGEJO_TEST_API_URL=http://127.0.0.1:4999 \
		AEGIS_FORGEJO_TEST_PAGE_SIZE=2 \
		AEGIS_FORGEJO_TEST_GITHUB_API_URL=http://127.0.0.1:4998 \
		AEGIS_FORGEJO_TEST_GITHUB_PAGE_SIZE=3 \
		AEGIS_FORGEJO_TEST_MIGRATE_SERVICE=git \
		AEGIS_FORGEJO_TEST_MIRROR_WAIT_SECONDS=6 \
		AEGIS_FORGEJO_TEST_GITHUB_WAIT_SECONDS=8) || exit 1
	expect 'stubbed id reports uid 0' test \
		"$(value_of "$paths" effective_uid)" = 0
	assert_real_paths \
		'uid 0 ignores every test override' "$paths"
}

test_non_root_without_test_root_uses_real_paths() {
	paths=$(print_paths -u AEGIS_FORGEJO_TEST_ROOT \
		AEGIS_FORGEJO_TEST_HEALTH_WAIT_SECONDS=7 \
		AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS=5 \
		AEGIS_FORGEJO_TEST_STAMP_MAX_AGE_SECONDS=60 \
		AEGIS_FORGEJO_TEST_API_TIMEOUT_SECONDS=4 \
		AEGIS_FORGEJO_TEST_API_URL=http://127.0.0.1:4999 \
		AEGIS_FORGEJO_TEST_PAGE_SIZE=2 \
		AEGIS_FORGEJO_TEST_GITHUB_API_URL=http://127.0.0.1:4998 \
		AEGIS_FORGEJO_TEST_GITHUB_PAGE_SIZE=3 \
		AEGIS_FORGEJO_TEST_MIGRATE_SERVICE=git \
		AEGIS_FORGEJO_TEST_MIRROR_WAIT_SECONDS=6 \
		AEGIS_FORGEJO_TEST_GITHUB_WAIT_SECONDS=8) || exit 1
	assert_real_paths \
		'unset AEGIS_FORGEJO_TEST_ROOT keeps real paths and default overrides' "$paths"
}

test_non_root_honors_test_root
test_root_ignores_overrides
test_non_root_without_test_root_uses_real_paths
finish_tests
