#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

seed_valid_archive() {
	mkdir -p "$host/backup" || exit 1
	chmod 700 "$host/backup" || exit 1
	archive_file=$host/backup/forgejo-20261221T033000Z.tar.zst
	printf 'archive-bytes\n' >"$archive_file"
	chmod 600 "$archive_file" || exit 1
}

make_status_host() {
	make_host "$1"
	seed_valid_archive
	seed_valid_setup_stubs forge-admin packages mirrors
	set_stub service-active-status 0
	printf '%s\n' '10.0.0.7 printer' >"$host_root/etc/hosts"
	write_instance_env INSTANCE_URL=http://forge.test:3300 ADMIN_NAME=forge-admin \
		ADMIN_EMAIL=admin@mail.test PACKAGE_OWNER=packages MIRROR_OWNER=mirrors \
		CARGO_REGISTRY=private NPM_SCOPE=@private "BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	run_job write-stamp.sh backup >/dev/null || exit 1
	run_job write-stamp.sh mirror-sync >/dev/null || exit 1
}

status_stdout=$scratch/status-stdout
status_stderr=$scratch/status-stderr

expect_status_run() {
	wanted_status=$1
	expectation=$2
	actual_status=0
	aegis_forgejo status >"$status_stdout" 2>"$status_stderr" || actual_status=$?
	if [ "$actual_status" -eq "$wanted_status" ]; then
		pass "$expectation"
	else
		fail "$expectation (status $actual_status, expected $wanted_status)"
		sed 's/^/    /' "$status_stdout" "$status_stderr"
	fi
}

expect_only_fault() {
	fault_name=$1
	fault_line=$2
	snapshot_before=$(snapshot_host)
	expect_status_run 1 "status exits 1 for $fault_name"
	if [ "$(grep -vc '^valid: ' "$status_stdout")" -eq 1 ] &&
		[ "$(wc -l <"$status_stdout")" -eq 19 ] &&
		grep -qxF -- "$fault_line" "$status_stdout"; then
		pass "status reports only $fault_name"
	else
		fail "status reports only $fault_name"
		sed 's/^/    /' "$status_stdout"
	fi
	expect "status leaves files unchanged on $fault_name" test \
		"$(snapshot_host)" = "$snapshot_before"
}

test_status_admin_and_api_artifacts() {
	make_status_host missing-admin
	seed_admin_db ''
	set_stub api-user-body '{"login":"forge-admin","is_admin":false}'
	expect_only_fault 'missing admin user' 'invalid: admin user forge-admin'

	make_status_host missing-db
	rm -f -- "$host_root/var/lib/forgejo/data/forgejo.db"
	set_stub api-user-body '{"login":"forge-admin","is_admin":false}'
	expect_only_fault 'missing sqlite database' 'invalid: admin user forge-admin'
	expect 'missing database check creates no forgejo.db' test \
		! -e "$host_root/var/lib/forgejo/data/forgejo.db"

	make_status_host corrupt-db
	printf 'not-a-sqlite-db\n' >"$host_root/var/lib/forgejo/data/forgejo.db"
	set_stub api-user-body '{"login":"forge-admin","is_admin":false}'
	expect_only_fault 'corrupt sqlite database' 'unknown: admin user forge-admin'

	make_status_host bad-api-cred
	rm -f -- "$host_root/etc/credstore.encrypted/aegis-forgejo-api"
	snapshot_before=$(snapshot_host)
	expect_status_run 1 'status exits 1 on missing api credential'
	if [ "$(grep -vc '^valid: ' "$status_stdout")" -eq 3 ] &&
		grep -qxF 'valid: admin user forge-admin' "$status_stdout" &&
		grep -qxF "invalid: api credential $host_root/etc/credstore.encrypted/aegis-forgejo-api" \
			"$status_stdout" &&
		grep -qxF 'unknown: package owner packages' "$status_stdout" &&
		grep -qxF 'unknown: mirror owner mirrors' "$status_stdout"; then
		pass 'missing api credential marks credential invalid, owners unknown and admin valid via DB'
	else
		fail 'missing api credential marks credential invalid, owners unknown and admin valid via DB'
		sed 's/^/    /' "$status_stdout"
	fi
	expect 'missing api credential status leaves files unchanged' test \
		"$(snapshot_host)" = "$snapshot_before"

	make_status_host bad-api-cred-mode
	chmod 644 "$host_root/etc/credstore.encrypted/aegis-forgejo-api" || exit 1
	expect_status_run 1 'status exits 1 on mode 644 api credential'
	expect 'mode 644 api credential is reported invalid' grep -qxF \
		"invalid: api credential $host_root/etc/credstore.encrypted/aegis-forgejo-api" \
		"$status_stdout"

	make_status_host stale-cred-dir
	mkdir -p "$host/stale-creds" || exit 1
	printf 'stale-unit-token\n' >"$host/stale-creds/forgejo-api"
	actual_status=0
	run_in_host env "CREDENTIALS_DIRECTORY=$host/stale-creds" \
		"$host_root/usr/local/bin/aegis-forgejo" status \
		>"$status_stdout" 2>"$status_stderr" || actual_status=$?
	expect 'status ignores stale CREDENTIALS_DIRECTORY and exits 0' \
		test "$actual_status" -eq 0
	expect 'status reports valid api credential despite stale CREDENTIALS_DIRECTORY' \
		grep -qxF \
		"valid: api credential $host_root/etc/credstore.encrypted/aegis-forgejo-api" \
		"$status_stdout"

	make_status_host api-down
	set_stub api-transport-status 1
	: >"$host_log"
	snapshot_before=$(snapshot_host)
	expect_status_run 1 'status exits 1 when Forgejo API is unreachable'
	if grep -qxF 'valid: admin user forge-admin' "$status_stdout" &&
		grep -qxF "unknown: api credential $host_root/etc/credstore.encrypted/aegis-forgejo-api" \
			"$status_stdout" &&
		grep -qxF 'unknown: package owner packages' "$status_stdout" &&
		grep -qxF 'unknown: mirror owner mirrors' "$status_stdout"; then
		pass 'unreachable API marks api credential and owners unknown while reading admin from DB'
	else
		fail 'unreachable API marks api credential and owners unknown while reading admin from DB'
		sed 's/^/    /' "$status_stdout"
	fi
	expect 'unreachable API status leaves files unchanged' test \
		"$(snapshot_host)" = "$snapshot_before"
	expect 'status never calls forgejo CLI' not_logged_regex '^forgejo '

	make_status_host missing-pkg-owner
	rm -f -- "$host/stubs/org-packages"
	expect_only_fault 'missing package owner' 'invalid: package owner packages'

	make_status_host public-mirror-owner
	set_stub org-mirrors public
	expect_only_fault 'public mirror owner' 'invalid: mirror owner mirrors'

	make_status_host org-500-unknown
	set_stub api-org-packages-code 500
	expect_only_fault 'HTTP 500 on package owner check' \
		'unknown: package owner packages'

	make_status_host org-empty-vis
	set_stub api-org-packages-code 200
	set_stub api-org-packages-body '{"visibility":""}'
	expect_only_fault 'empty visibility JSON on package owner check' \
		'unknown: package owner packages'
}

test_status_github_credential() {
	make_status_host missing-github-cred
	github_cred=$host_root/etc/credstore.encrypted/aegis-forgejo-github
	rm -f -- "$github_cred"
	expect_only_fault 'missing GitHub credential' \
		"invalid: github credential $github_cred"
	expect 'missing GitHub credential sends no GitHub request' test \
		! -e "$host/stubs/github-calls.log"

	make_status_host rejected-github-cred
	github_cred=$host_root/etc/credstore.encrypted/aegis-forgejo-github
	set_stub github-expected-token other-token
	expect_only_fault 'rejected GitHub credential' \
		"invalid: github credential $github_cred"

	make_status_host github-server-error
	github_cred=$host_root/etc/credstore.encrypted/aegis-forgejo-github
	set_stub github-user-code 500
	expect_only_fault 'HTTP 500 from GitHub' \
		"unknown: github credential $github_cred"

	make_status_host github-unreachable
	github_cred=$host_root/etc/credstore.encrypted/aegis-forgejo-github
	set_stub github-transport-status 1
	expect_only_fault 'unreachable GitHub' \
		"unknown: github credential $github_cred"
}

test_status_admin_and_api_artifacts
test_status_github_credential
finish_tests
