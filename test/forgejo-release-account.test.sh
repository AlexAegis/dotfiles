#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-release-account-helpers.sh
. "$(dirname -- "$0")/forgejo-release-account-helpers.sh"

test_first_and_second_setup() {
	expect_status 0 'the first setup makes the release account' setup_account
	expect 'the first setup names the account' \
		output_has "Created release account: $release_user"
	expect 'the first setup names the team' \
		output_has 'Created team releases of packages'
	for role in read publish; do
		expect "the first setup names the file of the $role token" \
			output_has "Created release token: $(release_file "$role")"
	done
	expect 'the first setup is complete' output_has 'Setup complete.'
	expect 'the first setup prints no token and no password' \
		output_lacks "$stub_secret"
	expect 'the account is restricted and has the release mail address' \
		test "$(jq -r --arg user "$release_user" \
			'.users[$user] | "\(.email) \(.restricted)"' \
			"$account_api/state.json")" = "$release_mail true"
	expect 'the team can write packages and nothing else' test \
		"$(jq -c '.teams[0] | [.name, .units_map, .can_create_org_repo,
			.includes_all_repositories]' "$account_api/state.json")" = \
		'["releases",{"repo.packages":"write"},false,false]'
	expect 'the account is the only member of the team' test \
		"$(jq -r '.teams[0].members | join(" ")' \
			"$account_api/state.json")" = "$release_user"
	expect 'each role has one token with its own scope' test \
		"$(jq -r '.tokens | map(.scopes[0]) | join(" ")' \
			"$account_api/state.json")" = 'read:package write:package'
	for role in read publish; do
		case $role in
			read) token_index=0 ;;
			publish) token_index=1 ;;
		esac
		expect "the file of the $role token has this token" test \
			"$(cat "$(release_file "$role")")" = "$(jq -r \
				--argjson index "$token_index" '.tokens[$index].token' \
				"$account_api/state.json")"
		expect "the $role token is readable for the group only" test \
			"$(stat -c '%a %u:%g' "$(release_file "$role")")" = \
			"640 $(id -u):$(id -g)"
		expect "the folder of the $role token is open for the group only" test \
			"$(stat -c '%a %u:%g' "$(dirname "$(release_file "$role")")")" = \
			"750 $(id -u):$(id -g)"
	done
	expect 'no other file has a token of the account' test -z \
		"$(grep -rlE -- "$stub_secret-[0-9]" "$host_root/var" \
			"$host_root/etc" "$host_root/run" |
			grep -v "/release-\(read\|publish\)/token$")"
	expect 'status names the account as valid' test \
		"$(account_status_line)" = "valid: release account $release_user"

	files_before=$(snapshot_release_files)
	: >"$account_api/requests"
	: >"$host_log"
	expect_status 0 'the second setup succeeds' setup_account
	expect 'the second setup changes nothing in Forgejo' sent_no_change
	expect 'the second setup reads the account' grep -qxF \
		"GET /api/v1/users/$release_user" "$account_api/requests"
	expect 'the second setup leaves the token files unchanged' test \
		"$(snapshot_release_files)" = "$files_before"
	expect 'the second setup says nothing about the account' \
		output_lacks "$release_user"
}

no_release_file() {
	[ -z "$(find "$host_root/var/lib/aegis-forgejo" -name '*release-*')" ]
}

snapshot_release_files() {
	find "$host_root/var/lib/aegis-forgejo" -path '*release-*' \
		-printf '%p %y %m %U:%G %s %i %T@ %C@\n' | LC_ALL=C sort
}

test_empty_key() {
	reset_account_host
	write_account_instance RELEASE_USER=
	expect_status 0 'setup succeeds without a release user' setup_account
	expect 'setup reports the missing release user' output_has \
		"pending: set RELEASE_USER in $host_root/etc/aegis-forgejo/instance.local.env"
	expect 'setup without a release user changes nothing' sent_no_change
	expect 'status reports the missing release user' test \
		"$(account_status_line)" = 'not set: release account'
	write_account_instance "RELEASE_USER=$release_user"

	reset_account_host
	setup_account >/dev/null || exit 1
	write_account_instance RELEASE_USER=
	expect_status 0 'setup succeeds after the release user is cleared' \
		setup_account
	expect 'setup removes the token files of the cleared release user' \
		no_release_file
	write_account_instance "RELEASE_USER=$release_user"
}

test_empty_package_owner() {
	reset_account_host
	write_account_instance "RELEASE_USER=$release_user" PACKAGE_OWNER=
	expect_status 0 'setup succeeds without a package owner' setup_account
	expect 'setup reports the missing package owner' output_has \
		'pending: set PACKAGE_OWNER'
	expect 'setup without a package owner changes nothing' sent_no_change
	write_account_instance "RELEASE_USER=$release_user"
}

test_missing_linux_user() {
	reset_account_host
	set_stub passwd 'other:x:4000:4000::/home/other:/bin/sh'
	expect_status 0 'setup succeeds without the Linux user' setup_account
	expect 'setup names the missing Linux user' output_has \
		"No release account: this machine has no Linux user $release_user"
	expect 'setup without the Linux user changes nothing' sent_no_change
	expect 'status has no line without the Linux user' test -z \
		"$(account_status_line)"

	for backup_timer_status in 0 1; do
		reset_account_host
		setup_account >/dev/null || exit 1
		set_stub passwd 'other:x:4000:4000::/home/other:/bin/sh'
		set_stub enabled-aegis-forgejo-backup.timer "$backup_timer_status"
		expect_status 0 "setup succeeds after the Linux user is gone (backup timer: $backup_timer_status)" \
			setup_account
		expect "setup removes the token files of the gone Linux user (backup timer: $backup_timer_status)" \
			no_release_file
	done
	rm -f -- "$host/stubs/enabled-aegis-forgejo-backup.timer"

	reset_account_host
	setup_account >/dev/null || exit 1
	set_stub passwd 'other:x:4000:4000::/home/other:/bin/sh'
	printf '{"GET /api/healthz": 500}\n' >"$account_api/faults.json"
	expect_status 1 'setup fails while Forgejo does not answer' setup_account
	expect 'setup removes the token files of the gone Linux user without Forgejo' \
		no_release_file
	rm -f -- "$account_api/faults.json"

	reset_account_host
	set_stub passwd "other:x:$release_user:4000::/home/other:/bin/sh"
	expect_status 0 'a user ID in place of the name is no Linux user' \
		setup_account
	expect 'a user ID in place of the name gets no account' sent_no_change
}

test_group_of_the_user() {
	for group_case in "shared:x:$(id -g):" "$release_user:x:$(id -g):other" \
		"$release_user:x:$(id -g):${release_user}2"; do
		reset_account_host
		set_stub group "$group_case"
		expect_status 1 "setup refuses the group ${group_case%%:*} with members ${group_case##*:}" \
			setup_account
		expect 'the message names the reason' \
			output_has "other users could read the tokens of $release_user"
		expect 'a refused group is the reason at the end' test \
			"$(tail -n 1 "$command_output")" = \
			"aegis-forgejo: no release account for $release_user: see the error above"
		expect 'a refused group changes nothing' sent_no_change
		expect 'a refused group makes no token file' no_release_file
		expect 'status names a refused group' test \
			"$(account_status_line)" = "invalid: release account $release_user"
	done

	reset_account_host
	set_stub passwd "$release_user:x:$(id -u):$(id -g)::/home/user:/bin/sh
other:x:4000:$(id -g)::/home/other:/bin/sh"
	expect_status 1 'setup refuses a primary group with a second user' \
		setup_account
	expect 'the message names the second user' output_has '(now also other)'
	expect 'a second user in the group changes nothing' sent_no_change

	reset_account_host
	setup_account >/dev/null || exit 1
	set_stub group "$release_user:x:$(id -g):other"
	expect_status 1 'setup refuses a user who joined the group later' \
		setup_account
	expect 'a user who joined the group later cannot read the tokens' \
		no_release_file

	reset_account_host
	set_stub getent-status 1
	expect_status 1 'setup fails when the user lookup fails' setup_account
	expect 'a failed user lookup changes nothing' sent_no_change
	expect 'status does not guess after a failed user lookup' test \
		"$(account_status_line)" = "unknown: release account $release_user"
}

test_failed_lookup_keeps_tokens() {
	reset_account_host
	setup_account >/dev/null || exit 1
	set_stub getent-status 1
	expect_status 1 'user lookup failure: setup fails' setup_account
	expect 'user lookup failure keeps the read token' \
		test -f "$(release_file read)"
	expect 'user lookup failure keeps the publish token' \
		test -f "$(release_file publish)"

	reset_account_host
	setup_account >/dev/null || exit 1
	set_stub group 'other:x:4000:other'
	expect_status 1 'group lookup failure: setup fails' setup_account
	expect 'group lookup failure keeps the read token' \
		test -f "$(release_file read)"
	expect 'group lookup failure keeps the publish token' \
		test -f "$(release_file publish)"
}

test_refused_group_while_setup_waits() {
	for missing_value in ADMIN_NAME= BACKUP_DIR=; do
		reset_account_host
		setup_account >/dev/null || exit 1
		write_account_instance "RELEASE_USER=$release_user" "$missing_value"
		expect_status 0 "setup waits for a value ($missing_value)" setup_account
		set_stub group "shared:x:$(id -g):"
		expect_status 1 "setup refuses a group while it waits ($missing_value)" \
			setup_account
		expect "a refused group loses its tokens while setup waits ($missing_value)" \
			no_release_file
		write_account_instance "RELEASE_USER=$release_user"
	done
}

test_backup_not_ready() {
	reset_account_host
	set_stub enabled-aegis-forgejo-backup.timer 1
	expect_status 0 'setup without the backup timer succeeds' setup_account
	expect 'setup without the backup timer makes no account' sent_no_change
	rm -f -- "$host/stubs/enabled-aegis-forgejo-backup.timer"
}

test_unreachable_github() {
	reset_account_host
	printf '{"GET /user": "close"}\n' >"$account_api/faults.json"
	expect_status 1 'setup fails when GitHub does not answer' setup_account
	expect 'the message names the GitHub credential' \
		output_has 'cannot verify GitHub credential'
	expect 'a setup without GitHub is not complete' \
		output_lacks 'Setup complete.'
	rm -f -- "$account_api/faults.json"
	expect 'a setup without GitHub makes the release account' test \
		"$(account_status_line)" = "valid: release account $release_user"

	reset_account_host
	printf '{"GET /user": "close"}\n' >"$account_api/faults.json"
	github_credential=$host_root/etc/credstore.encrypted/aegis-forgejo-github
	rm -f -- "$github_credential"
	expect_status 1 'setup fails when GitHub does not answer for an entered token' \
		run_in_host python3 -I "$repo_root/test/forgejo-pty.py" \
		--inputs "$stub_secret-github-token" \
		--prompt-regex 'GitHub token [^:]*: ' --timeout 60 -- \
		"$host_root/usr/local/bin/aegis-forgejo" setup
	expect 'the message names the entered token' \
		output_has 'cannot verify GitHub token'
	expect 'an entered token without an answer is not stored' \
		test ! -e "$github_credential"
	rm -f -- "$account_api/faults.json"
	seed_github_credential
	expect 'a setup without an answer for the entered token makes the account' \
		test "$(account_status_line)" = "valid: release account $release_user"
}

make_account_host account
test_first_and_second_setup
test_empty_key
test_empty_package_owner
test_missing_linux_user
test_group_of_the_user
test_failed_lookup_keeps_tokens
test_refused_group_while_setup_waits
test_backup_not_ready
test_unreachable_github
finish_tests
