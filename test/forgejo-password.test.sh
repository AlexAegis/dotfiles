#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

process_gone() {
	! kill -0 "$1" 2>/dev/null
}

run_password_pty() {
	pty_mode=$1
	pty_inputs=$2
	run_in_host python3 -I "$repo_root/test/forgejo-pty.py" \
		--mode "$pty_mode" --inputs "$pty_inputs" --timeout 10 -- \
		"$host_root/usr/local/bin/aegis-forgejo" password
}

make_password_host() {
	make_host "$1"
	mkdir -p "$host/backup" || exit 1
	write_instance_env INSTANCE_URL=http://forge.test:3300 ADMIN_NAME=forge-admin \
		ADMIN_EMAIL=admin@mail.test PACKAGE_OWNER=packages MIRROR_OWNER=mirrors \
		"BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	seed_valid_setup_stubs forge-admin packages mirrors
	: >"$host_log"
	rm -f -- "$host/stubs/api-calls.log" "$host/stubs/last-request-body"
}

test_password_refusals_and_success() {
	make_password_host no-tty
	expect_status 1 'password refuses non-terminal stdin' \
		aegis_forgejo password </dev/null
	expect 'non-terminal refusal explains terminal requirement' \
		output_has 'password requires a terminal'
	expect 'non-terminal refusal sends no API request' \
		test ! -e "$host/stubs/api-calls.log"

	make_password_host bad-cred
	rm -f -- "$host_root/etc/credstore.encrypted/aegis-forgejo-api"
	expect_status 1 'password refuses when API credential is invalid' \
		run_password_pty normal "${stub_secret}-pw1|${stub_secret}-pw1"
	expect 'invalid credential refusal stops before prompting' \
		output_lacks 'New password for'
	expect 'invalid credential refusal sends no PATCH request' \
		test ! -e "$host/stubs/last-request-body"

	make_password_host mismatch
	expect_status 1 'password refuses mismatched entries over PTY' \
		run_password_pty normal "${stub_secret}-pw1|${stub_secret}-pw2"
	expect 'mismatched entries report mismatch' \
		output_has 'passwords do not match'
	expect 'mismatched entries do not echo password' \
		output_lacks "${stub_secret}-pw1"
	expect 'mismatched entries send no PATCH request' \
		test ! -e "$host/stubs/last-request-body"

	make_password_host empty-pw
	expect_status 1 'password refuses empty password over PTY' \
		run_password_pty normal '|'
	expect 'empty password reports error' \
		output_has 'password must not be empty'
	expect 'empty password sends no PATCH request' \
		test ! -e "$host/stubs/last-request-body"

	make_password_host eof-first
	expect_status 1 'password exits 1 on EOF at first prompt' \
		run_password_pty eof ''
	expect 'first prompt EOF sends no PATCH request' \
		test ! -e "$host/stubs/last-request-body"

	make_password_host eof-second
	expect_status 1 'password exits 1 on EOF at confirmation prompt' \
		run_password_pty eof "${stub_secret}-pw1"
	expect 'second prompt EOF sends no PATCH request' \
		test ! -e "$host/stubs/last-request-body"

	make_password_host sigint-echo
	expect_status 1 'password exits 1 on SIGINT during prompt' \
		run_password_pty sigint ''
	expect 'SIGINT restores PTY ECHO flag' output_has 'ECHO=1'

	make_password_host ok
	pw_val="${stub_secret}-NewPass!42"
	expect_status 0 'password updates admin user via PATCH over PTY' \
		run_password_pty normal "$pw_val|$pw_val"
	expect 'password prints success message' \
		output_has 'Updated password for forge-admin.'
	expect 'password does not echo password to terminal output' \
		output_lacks "$pw_val"
	expect 'password sent PATCH to admin user endpoint' \
		grep -qxF 'PATCH api/v1/admin/users/forge-admin' \
		"$host/stubs/api-calls.log"
	expect 'PATCH body contains exact JSON password' test \
		"$(jq -r '.password' "$host/stubs/last-request-body")" = "$pw_val"

	make_password_host special-chars
	special_pw='-n "a\b" '"$stub_secret"' '\''d'\'''
	expect_status 0 'password preserves leading dash, quotes, backslash and spaces' \
		run_password_pty normal "$special_pw|$special_pw"
	expect 'special-character password JSON matches verbatim' test \
		"$(jq -r '.password' "$host/stubs/last-request-body")" = "$special_pw"
	expect 'special-character password is not echoed' output_lacks "$special_pw"

	make_password_host stale-cred-dir
	mkdir -p "$host/stale-creds" || exit 1
	printf 'stale-unit-token\n' >"$host/stale-creds/forgejo-api"
	expect_status 0 'password ignores stale CREDENTIALS_DIRECTORY' \
		run_in_host env "CREDENTIALS_DIRECTORY=$host/stale-creds" \
		python3 -I "$repo_root/test/forgejo-pty.py" \
		--inputs "$pw_val|$pw_val" --timeout 10 -- \
		"$host_root/usr/local/bin/aegis-forgejo" password

	make_password_host patch-500
	set_stub api-patch-user-code 500
	expect_status 1 'password fails when PATCH returns HTTP 500' \
		run_password_pty normal "$pw_val|$pw_val"
	expect 'HTTP 500 error reports status without leaking password' \
		output_has '(HTTP 500)'
	expect 'HTTP 500 output never prints password' output_lacks "$pw_val"

	make_password_host patch-400
	set_stub api-patch-user-code 400
	set_stub api-patch-user-body '{"message":"Password too weak"}'
	expect_status 1 'password normalizes HTTP 400 rejection to exit status 1' \
		run_password_pty normal "$pw_val|$pw_val"
	expect 'HTTP 400 error prints Forgejo rejection message' \
		output_has 'Password too weak'
	expect 'HTTP 400 output never prints password' output_lacks "$pw_val"

	cat >"$scratch/sleep-child.sh" <<'EOF' || exit 1
printf '%s\n' "$$" >"$1"
sleep 20
EOF
	pid_file=$host/sleep-child.pid
	t_start=$(date +%s)
	expect_status 124 'shared PTY helper stops hung child at timeout' \
		python3 -I "$repo_root/test/forgejo-pty.py" --timeout 0.5 -- \
		/bin/sh "$scratch/sleep-child.sh" "$pid_file"
	t_elapsed=$(($(date +%s) - t_start))
	expect 'PTY timeout prints timeout diagnostic' output_has 'pty timeout'
	expect 'PTY timeout completes within bounded time (< 5s)' \
		test "$t_elapsed" -lt 5
	child_pid=$(cat "$pid_file" 2>/dev/null || true)
	expect 'hung child recorded its PID before timeout' test -n "$child_pid"
	expect 'hung child process was stopped and reaped' \
		process_gone "$child_pid"
}

test_password_refusals_and_success
finish_tests
