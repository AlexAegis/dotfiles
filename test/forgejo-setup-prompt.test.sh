#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

make_prompt_host() {
	make_host "$1"
	mkdir -p "$host/backup" || exit 1
	write_instance_env INSTANCE_URL=http://forge.test:3300 ADMIN_NAME=forge-admin \
		ADMIN_EMAIL=admin@mail.test PACKAGE_OWNER=packages MIRROR_OWNER=mirrors \
		CARGO_REGISTRY=private NPM_SCOPE=@private "BACKUP_DIR=$host/backup"
	seed_github_credential
	aegis_forgejo configure >/dev/null || exit 1
	set_stub generated-token "${stub_secret}-api-prompt"
	set_stub api-expected-token "${stub_secret}-api-prompt"
	set_stub api-user-body '{"login":"forge-admin","is_admin":true}'
	: >"$host_log"
	rm -f -- "$host/stubs/api-calls.log" "$host/stubs/last-request-body"
}

pw_prompt_re='(?:New|Confirm) password for [^:\r\n]*: '

no_patch_sent() {
	[ ! -f "$host/stubs/api-calls.log" ] ||
		! grep -q '^PATCH ' "$host/stubs/api-calls.log"
}

run_setup_pty() {
	pty_mode=$1
	pty_inputs=$2
	shift 2
	run_in_host python3 -I "$repo_root/test/forgejo-pty.py" \
		--mode "$pty_mode" --inputs "$pty_inputs" \
		--prompt-regex "$pw_prompt_re" --timeout 10 -- \
		"$host_root/usr/local/bin/aegis-forgejo" setup "$@"
}

test_setup_interactive_password() {
	make_prompt_host enter-keeps-random
	expect_status 0 'interactive setup keeps random password on empty Enter' \
		run_setup_pty normal '|'
	expect 'empty Enter prints keep-random guidance' \
		output_has 'Keeping random password for forge-admin'
	expect 'empty Enter sends no PATCH request' no_patch_sent
	expect 'empty Enter finishes setup cleanly' output_has 'Setup complete.'

	make_prompt_host mismatch-then-set
	pw_ok="${stub_secret}-InitPass!9"
	expect_status 0 'interactive setup retries after mismatch then updates password' \
		run_setup_pty normal "bad1|bad2|$pw_ok|$pw_ok"
	expect 'mismatch prints retry hint' output_has 'Passwords do not match.'
	expect 'interactive setup prints Updated password line' \
		output_has 'Updated password for forge-admin.'
	expect 'interactive setup never echoes password' output_lacks "$pw_ok"
	expect 'interactive setup sends PATCH to admin user endpoint' \
		grep -qxF 'PATCH api/v1/admin/users/forge-admin' \
		"$host/stubs/api-calls.log"
	expect 'PATCH body contains exact JSON password' test \
		"$(jq -r '.password' "$host/stubs/last-request-body")" = "$pw_ok"

	rm -f -- "$host/stubs/last-request-body" "$host/stubs/api-calls.log"
	expect_status 0 'repeat interactive setup does not prompt when admin exists' \
		run_setup_pty normal ''
	expect 'repeat interactive setup skips password prompt' \
		output_lacks 'New password for'
	expect 'repeat interactive setup sends no PATCH request' no_patch_sent

	make_prompt_host flag-no-prompt
	expect_status 0 'setup --no-prompt skips password prompt on PTY' \
		run_setup_pty normal '' --no-prompt
	expect '--no-prompt prints no password prompt' output_lacks 'New password for'
	expect '--no-prompt sends no PATCH request' no_patch_sent

	make_prompt_host env-no-prompt
	expect_status 0 'AEGIS_FORGEJO_NO_PROMPT=1 skips password prompt on PTY' \
		run_in_host env AEGIS_FORGEJO_NO_PROMPT=1 \
		python3 -I "$repo_root/test/forgejo-pty.py" \
		--mode normal --inputs '' --prompt-regex "$pw_prompt_re" --timeout 10 -- \
		"$host_root/usr/local/bin/aegis-forgejo" setup
	expect 'AEGIS_FORGEJO_NO_PROMPT=1 prints no password prompt' \
		output_lacks 'New password for'
	expect 'AEGIS_FORGEJO_NO_PROMPT=1 sends no PATCH request' no_patch_sent

	make_prompt_host sigint-echo
	expect_status 1 'interactive setup exits 1 on SIGINT at password prompt' \
		run_setup_pty sigint ''
	expect 'SIGINT during setup password prompt restores PTY ECHO flag' \
		output_has 'ECHO=1'
	expect 'SIGINT sends no PATCH request' no_patch_sent

	make_prompt_host eof-abort
	expect_status 1 'interactive setup exits 1 on EOF at password prompt' \
		run_setup_pty eof ''
	expect 'EOF sends no PATCH request' no_patch_sent

	make_prompt_host eof-confirm
	expect_status 1 'interactive setup exits 1 on EOF at confirm prompt' \
		run_setup_pty eof "${stub_secret}-FirstOnly"
	expect 'confirm EOF reports confirmation abort' \
		output_has 'aborted reading password confirmation'
	expect 'confirm EOF sends no PATCH request' no_patch_sent

	make_prompt_host mismatch-then-enter
	expect_status 0 'mismatch followed by empty Enter keeps random password' \
		run_setup_pty normal 'one|two|'
	expect 'mismatch then Enter prints retry hint' \
		output_has 'Passwords do not match.'
	expect 'mismatch then Enter prints keep-random guidance' \
		output_has 'Keeping random password for forge-admin'
	expect 'mismatch then Enter sends no PATCH request' no_patch_sent

	make_prompt_host policy-reject-retry
	set_stub api-patch-once-code 400
	set_stub api-patch-once-body '{"message":"Password length must be at least 8 characters"}'
	pw_good="${stub_secret}-LongPass9!"
	expect_status 0 'HTTP 400 password rejection prints reason and retries cleanly' \
		run_setup_pty normal "1234|1234|$pw_good|$pw_good"
	expect 'HTTP 400 prints Forgejo rejection message' \
		output_has 'Password length must be at least 8 characters'
	expect 'HTTP 400 prints retry hint' \
		output_has 'Try another password, or press Enter to keep random password.'
	expect 'retry after HTTP 400 updates password' \
		output_has 'Updated password for forge-admin.'
	expect 'retry PATCH body contains accepted password' test \
		"$(jq -r '.password' "$host/stubs/last-request-body")" = "$pw_good"

	make_prompt_host patch-500
	set_stub api-patch-user-code 500
	expect_status 1 'HTTP 500 during setup password update exits 1' \
		run_setup_pty normal "$pw_good|$pw_good"
	expect 'HTTP 500 prints fallback password command' \
		output_has 'sudo aegis-forgejo password'
}

test_setup_interactive_password
finish_tests
