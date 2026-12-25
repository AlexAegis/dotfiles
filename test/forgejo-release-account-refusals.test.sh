#!/bin/sh
# shellcheck source-path=SCRIPTDIR disable=SC2016

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-release-account-helpers.sh
. "$(dirname -- "$0")/forgejo-release-account-helpers.sh"

no_release_folder() {
	[ -z "$(find "$host_root/var/lib/aegis-forgejo" -name '*release-*')" ]
}

add_account() {
	change_account_state '.users[$user] = {login: $user, email: $mail,
		is_admin: false, restricted: true, prohibit_login: false,
		active: true}'
}

add_team() {
	change_account_state '.teams = [{id: 40, name: "releases",
		permission: "read", units_map: {"repo.packages": "write"},
		can_create_org_repo: false, includes_all_repositories: false,
		members: []}]'
}

expect_foreign() {
	expect_status 1 "setup refuses $1" setup_account
	expect "$1: the message says that nothing changed" \
		output_has 'it stays unchanged'
	expect "$1: no change in Forgejo" sent_no_change
	expect "$1: no token file" no_release_folder
	expect "$1: status is invalid" test "$(account_status_line)" = \
		"invalid: release account $release_user"
}

test_foreign_accounts() {
	while IFS='|' read -r account_kind account_change; do
		reset_account_host
		add_account
		change_account_state "$account_change"
		expect_foreign "$account_kind"
	done <<'EOT'
an account of a person|.users[$user].email = "person@mail.test"
an administrator|.users[$user].is_admin = true
an account that is not restricted|.users[$user].restricted = false
an organization|.users[$user].email = "" | .users[$user].restricted = false
EOT
}

test_unexpected_accounts() {
	while IFS='|' read -r account_kind account_change; do
		reset_account_host
		add_account
		change_account_state "$account_change"
		expect_status 1 "setup stops at $account_kind" setup_account
		expect "$account_kind: the message names the account" output_has \
			"cannot verify the release account $release_user"
		expect "$account_kind: no change in Forgejo" sent_no_change
		expect "$account_kind: no token file" no_release_folder
		expect "$account_kind: status is unknown" test \
			"$(account_status_line)" = "unknown: release account $release_user"
	done <<'EOT'
an account without the property restricted|del(.users[$user].restricted)
an account without the property prohibit_login|del(.users[$user].prohibit_login)
an account without the property active|del(.users[$user].active)
an account without a mail address|.users[$user].email = null
an account with a text in place of a boolean|.users[$user].restricted = "true"
EOT
}

test_blocked_accounts() {
	while IFS='|' read -r account_kind account_change; do
		reset_account_host
		add_account
		change_account_state "$account_change"
		expect_status 0 "setup passes with $account_kind" setup_account
		expect "$account_kind: setup says so" output_has \
			"Release account $release_user is suspended or not active in Forgejo"
		expect "$account_kind: no change in Forgejo" sent_no_change
		expect "$account_kind: no token file" no_release_folder
		expect "$account_kind: status is invalid" test \
			"$(account_status_line)" = "invalid: release account $release_user"
	done <<'EOT'
a suspended account|.users[$user].prohibit_login = true
an inactive account|.users[$user].active = false
EOT
}

test_foreign_teams() {
	while IFS='|' read -r team_kind team_change; do
		reset_account_host
		add_account
		add_team
		change_account_state "$team_change"
		expect_foreign "a team with $team_kind"
	done <<'EOT'
another unit|.teams[0].units_map["repo.code"] = "read"
administrator rights on packages|.teams[0].units_map["repo.packages"] = "admin"
no right on packages|.teams[0].units_map = {}
the right to create repositories|.teams[0].can_create_org_repo = true
all repositories|.teams[0].includes_all_repositories = true
another spelling of its name and other rights|.teams[0].name = "Releases" | .teams[0].units_map = {}
EOT
}

test_team_with_unused_units() {
	reset_account_host
	add_account
	add_team
	change_account_state '.teams[0].units_map +=
		{"repo.code": "none", "repo.issues": "none"}'
	expect_status 0 'setup accepts a team whose other units have no access' \
		setup_account
	expect 'status accepts a team whose other units have no access' test \
		"$(account_status_line)" = "valid: release account $release_user"
}

expect_failure_then_repair() {
	expect_status 1 "setup fails after $1" setup_account
	expect "$1: the message names the part" output_has "$2"
	expect "$1: no secret in the output" output_lacks "$stub_secret"
	rm -f -- "$account_api/faults.json" "$host/stubs/account-create-status" \
		"$host/stubs/token-gen-status"
	expect_status 0 "setup repairs the state after $1" setup_account
	expect "$1: status is valid after the repair" test \
		"$(account_status_line)" = "valid: release account $release_user"
}

test_failed_requests() {
	while IFS='|' read -r failed_call failed_answer failed_part; do
		reset_account_host
		failed_call=$(printf '%s\n' "$failed_call" |
			sed "s/USER/$release_user/")
		jq -n --arg call "$failed_call" --argjson answer "$failed_answer" \
			'{($call): $answer}' >"$account_api/faults.json" || exit 1
		expect_failure_then_repair "$failed_call $failed_answer" \
			"$failed_part"
	done <<'EOT'
GET /api/v1/users/USER|500|cannot verify the release account
GET /api/v1/users/USER|"close"|cannot verify the release account
GET /api/v1/orgs/packages/teams|500|cannot verify the team releases
POST /api/v1/orgs/packages/teams|403|cannot create the team releases
GET /api/v1/teams/40/members/USER|500|cannot verify the membership
PUT /api/v1/teams/40/members/USER|500|to the team releases (HTTP 500)
GET /api/v1/users/USER/tokens|500|cannot list the tokens
EOT
}

test_failed_commands() {
	reset_account_host
	set_stub account-create-status 1
	expect_failure_then_repair 'a refused account' \
		"cannot create the Forgejo account $release_user"
	reset_account_host
	set_stub token-gen-status 1
	expect_failure_then_repair 'a refused token' \
		"cannot generate a token for $release_user"
}

test_status_without_an_answer() {
	reset_account_host
	setup_account >/dev/null || exit 1
	for silent_call in "GET /api/v1/users/$release_user" \
		"GET /api/v1/users/$release_user/tokens"; do
		printf '{"%s": 500}\n' "$silent_call" >"$account_api/faults.json"
		expect "status does not guess without an answer to $silent_call" test \
			"$(account_status_line)" = "unknown: release account $release_user"
	done
	rm -f -- "$account_api/faults.json"
	change_account_state '.teams[0].members = []'
	expect 'status names a missing membership as invalid' test \
		"$(account_status_line)" = "invalid: release account $release_user"
	expect 'status says what is missing' grep -qF \
		"missing membership of $release_user in the team releases" \
		"$host/status-errors"
}

make_account_host refusals
case ${1:-all} in
	all)
		test_foreign_accounts
		test_unexpected_accounts
		test_blocked_accounts
		test_foreign_teams
		test_team_with_unused_units
		test_failed_requests
		test_failed_commands
		test_status_without_an_answer
		;;
	*) "$1" ;;
esac
finish_tests
