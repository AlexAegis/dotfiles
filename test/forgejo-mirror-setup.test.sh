#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-mirror-helpers.sh
. "$(dirname -- "$0")/forgejo-mirror-helpers.sh"

two_days=172800
token_prompt_re='GitHub token [(]Enter to skip[)]: '
entered_token="${stub_secret}-entered"

make_tokenless_host() {
	make_mirror_host "$1"
	github_cred=$host_root/etc/credstore.encrypted/aegis-forgejo-github
	rm -f -- "$github_cred"
	set_stub github-expected-token "$entered_token"
}

run_setup_pty() {
	pty_mode=$1
	pty_inputs=$2
	shift 2
	run_in_host env "TMPDIR=$host/tmp" \
		python3 -I "$repo_root/test/forgejo-pty.py" \
		--mode "$pty_mode" --inputs "$pty_inputs" \
		--prompt-regex "$token_prompt_re" --timeout 10 -- "$@"
}

setup_command() {
	printf '%s\n' "$host_root/usr/local/bin/aegis-forgejo"
}

github_request_count() {
	cat "$host/stubs/github-calls.log" 2>/dev/null | grep -c . || true
}

test_token_prompt() {
	make_tokenless_host enter-token
	expect_status 0 'setup stores the GitHub token entered on a terminal' \
		run_setup_pty normal "$entered_token" "$(setup_command)" setup
	expect 'setup prints the created GitHub credential' \
		output_has "Created GitHub credential: $github_cred"
	expect 'setup completes after the token' output_has 'Setup complete.'
	expect 'setup never echoes the GitHub token' output_lacks "$entered_token"
	expect 'setup leaves no temporary file' no_temporary_files
	expect 'GitHub credential has mode 400' test \
		"$(stat -c %a "$github_cred")" = 400
	expect 'GitHub credential is encrypted under its own name' test \
		"$(cat "$github_cred")" = "ENC:forgejo-github:$entered_token"
	expect 'token is checked with one request before it is stored' test \
		"$(github_request_count)" -eq 1

	stored_credential=$(cat "$github_cred")
	expect_status 0 'repeat setup with a valid GitHub credential succeeds' \
		run_setup_pty normal '' "$(setup_command)" setup
	expect 'valid GitHub credential causes no prompt' \
		output_lacks 'GitHub token (Enter'
	expect 'valid GitHub credential stays unchanged' test \
		"$(cat "$github_cred")" = "$stored_credential"

	make_tokenless_host retry-token
	expect_status 0 'setup asks again after a rejected and a malformed token' \
		run_setup_pty normal "wrong-token|two words|$entered_token" \
		"$(setup_command)" setup
	expect 'rejected token prints a retry hint' \
		output_has 'GitHub token rejected.'
	expect 'accepted token is stored after the retries' test \
		"$(cat "$github_cred")" = "ENC:forgejo-github:$entered_token"
	expect 'malformed token is not sent to GitHub' test \
		"$(github_request_count)" -eq 2

	make_tokenless_host skip-token
	expect_status 0 'empty Enter skips the GitHub token' \
		run_setup_pty normal '|' "$(setup_command)" setup
	expect 'skipped GitHub token stays pending' output_has 'pending: GitHub token'
	expect 'skipped GitHub token prints the continuation' \
		output_has 'Continue with: sudo aegis-forgejo setup'
	expect 'skipped GitHub token stores nothing' test ! -e "$github_cred"

	make_tokenless_host interrupted-token
	expect_status 1 'SIGINT at the GitHub token prompt exits 1' \
		run_setup_pty sigint '' "$(setup_command)" setup
	expect 'SIGINT at the GitHub token prompt restores ECHO' output_has 'ECHO=1'
	expect 'SIGINT stores no GitHub credential' test ! -e "$github_cred"
	expect 'interrupted setup leaves no temporary file' no_temporary_files

	make_tokenless_host closed-token
	expect_status 1 'EOF at the GitHub token prompt exits 1' \
		run_setup_pty eof '' "$(setup_command)" setup
	expect 'EOF stores no GitHub credential' test ! -e "$github_cred"

	make_tokenless_host unknown-token
	set_stub github-user-code 500
	expect_status 1 'HTTP 500 for the entered token exits 1' \
		run_setup_pty normal "$entered_token" "$(setup_command)" setup
	expect 'unverified token is not stored' test ! -e "$github_cred"

	make_tokenless_host garbled-credential
	set_stub creds-encrypt-other 1
	expect_status 1 'GitHub credential that decrypts to another value exits 1' \
		run_setup_pty normal "$entered_token" "$(setup_command)" setup
	expect 'failed check of the stored credential is reported' \
		output_has 'GitHub credential verification failed'
}

test_pending_without_prompt() {
	make_tokenless_host pending-flag
	expect_status 0 'setup --no-prompt leaves the GitHub token pending' \
		run_setup_pty normal '' "$(setup_command)" setup --no-prompt
	expect 'setup --no-prompt prints pending line' \
		output_has 'pending: GitHub token'
	expect 'setup --no-prompt does not ask' output_lacks 'GitHub token (Enter'

	expect_status 0 'AEGIS_FORGEJO_NO_PROMPT=1 leaves the GitHub token pending' \
		run_setup_pty normal '' env AEGIS_FORGEJO_NO_PROMPT=1 \
		"$(setup_command)" setup
	expect 'AEGIS_FORGEJO_NO_PROMPT=1 does not ask' \
		output_lacks 'GitHub token (Enter'

	expect_status 0 'setup without a terminal leaves the GitHub token pending' \
		aegis_forgejo setup </dev/null
	expect 'setup without a terminal prints pending line' \
		output_has 'pending: GitHub token'
	expect 'missing GitHub credential sends no GitHub request' test \
		"$(github_request_count)" -eq 0
}

test_existing_credential_states() {
	for stored_state in '401 other-token' '403 403' 'corrupt corrupt'; do
		make_mirror_host "existing-${stored_state%% *}"
		github_cred=$host_root/etc/credstore.encrypted/aegis-forgejo-github
		case ${stored_state%% *} in
			401) set_stub github-expected-token other-token ;;
			403) set_stub github-user-code 403 ;;
			corrupt)
				chmod 600 "$github_cred" || exit 1
				printf 'other host\n' >"$github_cred"
				chmod 400 "$github_cred" || exit 1
				;;
		esac
		stored_credential=$(cat "$github_cred")
		expect_status 0 "${stored_state%% *} GitHub credential is pending without a terminal" \
			aegis_forgejo setup </dev/null
		expect "${stored_state%% *} GitHub credential prints pending line" \
			output_has 'pending: GitHub token'
		expect "${stored_state%% *} GitHub credential is not deleted" test \
			"$(cat "$github_cred")" = "$stored_credential"
	done

	make_mirror_host existing-replaced
	github_cred=$host_root/etc/credstore.encrypted/aegis-forgejo-github
	set_stub github-expected-token "$entered_token"
	expect_status 0 'setup replaces a rejected GitHub credential on a terminal' \
		run_setup_pty normal "$entered_token" "$(setup_command)" setup
	expect 'replaced GitHub credential contains the entered token' test \
		"$(cat "$github_cred")" = "ENC:forgejo-github:$entered_token"

	for unknown_state in transport http-500; do
		make_mirror_host "existing-$unknown_state"
		github_cred=$host_root/etc/credstore.encrypted/aegis-forgejo-github
		if [ "$unknown_state" = transport ]; then
			set_stub github-transport-status 1
		else
			set_stub github-user-code 500
		fi
		snapshot_before=$(snapshot_host)
		expect_status 1 "GitHub check with $unknown_state exits 1 on a terminal" \
			run_setup_pty normal '' "$(setup_command)" setup
		expect "GitHub check with $unknown_state does not ask" \
			output_lacks 'GitHub token (Enter'
		expect "GitHub check with $unknown_state changes no file" test \
			"$(snapshot_host)" = "$snapshot_before"
	done
}

test_dispatcher() {
	make_mirror_host dispatcher
	set_stub check-lock-on-start 1
	set_stub unit-output 'GitHub repositories: 3, mirrors: 3'
	expect_status 0 'aegis-forgejo mirror-sync starts its unit' \
		aegis_forgejo mirror-sync
	expect 'mirror-sync follows the output of aegis-forgejo-mirror-sync.service' \
		logged 'systemctl start --verbose aegis-forgejo-mirror-sync.service'
	expect 'mirror-sync leaves the lock free for its unit' \
		logged 'lock-free-on-start'
	expect 'mirror-sync prints the output of its unit' \
		output_has 'GitHub repositories: 3, mirrors: 3'
	set_stub start-status 1
	set_stub unit-output 'aegis-forgejo: behind: mirrors/widget'
	expect_status 1 'aegis-forgejo mirror-sync exits 1 when its unit fails' \
		aegis_forgejo mirror-sync
	expect 'failed mirror-sync prints the output of its unit' \
		output_has 'behind: mirrors/widget'
	expect 'failed mirror-sync names its unit' \
		output_has 'unit failed: aegis-forgejo-mirror-sync.service'

	for absent_credential in github api; do
		make_mirror_host "absent-$absent_credential"
		rm -f -- \
			"$host_root/etc/credstore.encrypted/aegis-forgejo-$absent_credential"
		expect_status 1 "mirror-sync without the $absent_credential credential exits 1" \
			aegis_forgejo mirror-sync
		expect "mirror-sync without the $absent_credential credential names setup" \
			output_has 'run aegis-forgejo setup first'
		expect "mirror-sync without the $absent_credential credential starts no unit" \
			not_logged_regex '^systemctl start '
	done

	expect_status 2 'mirror-sync rejects an unknown option' \
		aegis_forgejo mirror-sync --all widget
	expect_status 2 'mirror-sync --only requires a name' \
		aegis_forgejo mirror-sync --only
	expect_status 2 'mirror-sync --only rejects an empty name' \
		aegis_forgejo mirror-sync --only ''
	expect_status 2 'mirror-sync --only rejects a path' \
		aegis_forgejo mirror-sync --only ../evil
}

test_only_one_repository() {
	make_mirror_host only
	set_stub github-organizations '[{"organization":{"login":"guild"}}]'
	add_github_repository widget "$two_days" aaa1
	add_github_repository other "$two_days" bbb2
	add_github_repository stale "$two_days" new3
	add_forgejo_repository stale true 8h0m0s old3
	add_forgejo_repository plain false '' none
	expect_status 0 'mirror-sync --only creates one mirror' \
		run_in_host env "CREDENTIALS_DIRECTORY=$host/none" \
		"$host_root/usr/local/bin/aegis-forgejo" mirror-sync --only Widget
	expect '--only creates the named mirror' \
		output_has 'Created mirror: mirrors/widget'
	expect '--only creates no other mirror' test \
		"$(jq -rs 'map(.repo_name) | join(",")' "$host/stubs/migrate-bodies")" = \
		widget
	expect '--only judges no other repository' output_lacks 'mirrors/stale'
	expect '--only reads credentials from the credential store' \
		grep -q '^systemd-creds decrypt --name=forgejo-github ' "$host_log"
	expect '--only starts no unit' not_logged_regex '^systemctl start '
	: >"$host_log"
	set_stub github-transport-status 1
	expect_status 1 'mirror-sync --only fails at once without GitHub' \
		run_in_host env AEGIS_FORGEJO_TEST_GITHUB_WAIT_SECONDS=60 \
		"$host_root/usr/local/bin/aegis-forgejo" mirror-sync --only widget
	expect '--only does not wait for GitHub' not_logged_regex '^sleep '
	rm -f -- "$host/stubs/github-transport-status"
	expect_status 1 'mirror-sync --only refuses an unknown repository' \
		aegis_forgejo mirror-sync --only absent
	expect 'unknown repository is named' \
		output_has 'no owned GitHub repository named absent'
}

test_token_prompt
test_pending_without_prompt
test_existing_credential_states
test_dispatcher
test_only_one_repository
finish_tests
