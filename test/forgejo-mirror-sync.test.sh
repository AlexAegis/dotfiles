#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-mirror-helpers.sh
. "$(dirname -- "$0")/forgejo-mirror-helpers.sh"

two_days=172800
eleven_hours=39600

test_creates_missing_mirrors_across_pages() {
	make_mirror_host create
	add_github_repository widget "$two_days" aaa1
	add_github_repository Gadget "$eleven_hours" bbb2
	add_github_repository .github "$two_days" none
	add_github_repository present "$two_days" ccc3
	add_forgejo_repository Present true 8h0m0s ccc3
	add_forgejo_repository retired true 8h0m0s ddd4
	expect_status 0 'mirror sync creates missing mirrors' run_mirror_sync
	expect 'mirror sync reads every GitHub page until an empty one' test \
		"$(grep -c '^GET /user/repos?affiliation=owner&' \
			"$host/stubs/github-calls.log")" -eq 5
	expect 'mirror sync reads every Forgejo page until an empty one' api_called \
		'GET api/v1/orgs/mirrors/repos?limit=1&page=3'
	expect 'mirror sync creates each missing repository once' test \
		"$(jq -r .repo_name "$host/stubs/migrate-bodies" | LC_ALL=C sort |
			tr '\n' ' ')" = '.github Gadget widget '
	expect 'migrate request asks for a private pull mirror with wiki and LFS' test \
		"$(jq -cS 'select(.repo_name == "widget") | del(.auth_token)' \
			"$host/stubs/migrate-bodies")" = \
		'{"clone_addr":"https://github.com/octo/widget.git","lfs":true,"mirror":true,"private":true,"repo_name":"widget","repo_owner":"mirrors","service":"github","wiki":true}'
	expect 'migrate request contains the GitHub token' test \
		"$(jq -r 'select(.repo_name == "widget") | .auth_token' \
			"$host/stubs/migrate-bodies")" = "${stub_secret}-github-token"
	expect 'mirror sync names a created mirror' \
		output_has 'Created mirror: mirrors/Gadget'
	expect 'mirror sync numbers the missing repositories' test \
		"$(grep -cE '^Mirroring [1-3]/3: ([.]github|Gadget|widget)$' \
			"$command_output")" -eq 3
	expect 'mirror sync announces the comparison' \
		output_has 'Comparing mirrors: 3'
	expect 'mirror sync reports a mirror whose source is gone' \
		output_has 'Source gone: mirrors/retired'
	expect 'mirror sync matches names without regard to case' \
		output_lacks 'mirrors/Present'
	expect 'mirror sync prints both totals' \
		output_has 'GitHub repositories: 4, mirrors: 5'
	expect 'mirror sync never sends DELETE' api_not_called '^DELETE '
	expect 'unit credentials need no systemd-creds' \
		not_logged_regex '^systemd-creds '
	expect 'mirror sync output contains no token' output_lacks "$stub_secret"
	expect 'successful mirror sync leaves no temporary file' no_temporary_files
	expect 'migrate request may take one hour' test \
		"$(grep '^curl .*/repos/migrate$' "$host_log" |
			grep -c -- ' --max-time 3600 ')" -eq 3
	expect 'every other request keeps the short timeout' test \
		"$(grep '^curl .*--config' "$host_log" | grep -v '/repos/migrate$' |
			grep -cv -- ' --max-time 15 ')" -eq 0
	expect 'GitHub requests limit the time for retries' test \
		"$(grep '^curl .*https://api.github.com/' "$host_log" |
			grep -cv -- ' --retry 2 --retry-max-time 30 ')" -eq 0

	rm -f -- "$host/stubs/migrate-bodies"
	expect_status 0 'repeat mirror sync succeeds' run_mirror_sync
	expect 'repeat mirror sync creates nothing' test \
		! -e "$host/stubs/migrate-bodies"
}

test_list_errors_stop_before_changes() {
	make_mirror_host list-errors
	add_github_repository first "$two_days" aaa1
	add_github_repository second "$two_days" bbb2
	set_stub github-repos-fail-page 2
	expect_status 1 'mirror sync fails when the second GitHub page fails' \
		run_mirror_sync
	expect 'failed GitHub page names page and status' \
		output_has '&page=2 (HTTP 502)'
	expect 'failed GitHub page sends no migrate request' api_not_called migrate
	expect 'failed mirror sync leaves no temporary file' no_temporary_files

	name_index=0
	for refused_name in 'two words' '../evil' '..' 'a/b' 'line
break'; do
		name_index=$((name_index + 1))
		make_mirror_host "refused-name-$name_index"
		add_github_repository good "$two_days" aaa1
		add_github_repository "$refused_name" "$two_days" bbb2
		expect_status 1 "mirror sync refuses repository name $name_index" \
			run_mirror_sync
		expect "refused repository name $name_index is reported" \
			output_has 'unexpected repository entry'
		expect "refused repository name $name_index sends no migrate request" \
			api_not_called migrate
	done

	for refused_field in '.full_name = "octo/other"' \
		'.owner.login = "octo/x" | .[0].full_name = "octo/x/good"' \
		'.clone_url = "https://github.com/octo/x y.git"' \
		'.clone_url = "ssh://github.com/octo/good.git"' '.default_branch = null'; do
		name_index=$((name_index + 1))
		make_mirror_host "refused-field-$name_index"
		add_github_repository good "$two_days" aaa1
		update_stub_json github-repositories ".[0]$refused_field"
		expect_status 1 "mirror sync refuses entry with $refused_field" \
			run_mirror_sync
		expect "entry with $refused_field sends no migrate request" \
			api_not_called migrate
	done

	for list_body in '{}' ''; do
		name_index=$((name_index + 1))
		make_mirror_host "list-body-$name_index"
		set_stub github-repos-body "$list_body"
		expect_status 1 "mirror sync refuses the list body \"$list_body\"" \
			run_mirror_sync
		expect "list body \"$list_body\" is reported" \
			output_has 'cannot read GitHub repositories'
	done

	make_mirror_host endless-list
	add_github_repository widget "$two_days" aaa1
	set_stub github-repos-body \
		"$(jq -c . "$host/stubs/github-repositories")"
	expect_status 1 'mirror sync stops a list that never ends' run_mirror_sync
	expect 'endless list is reported' output_has 'list exceeds 100 pages'

	make_mirror_host organization-error
	add_github_repository widget "$two_days" aaa1
	set_stub github-organizations-code 403
	expect_status 1 'mirror sync fails when the organization call fails' \
		run_mirror_sync
	expect 'failed organization call is reported' \
		output_has 'cannot read GitHub organization memberships'
	expect 'failed organization call sends no migrate request' \
		api_not_called migrate

	make_mirror_host second-list-error
	add_github_repository widget "$two_days" aaa1
	set_stub mirror-list-fails-after-migrate 1
	expect_status 1 'mirror sync fails when the list after migrations fails' \
		run_mirror_sync
	expect 'failed list after migrations is reported' \
		output_has 'cannot read Forgejo repositories of mirrors'

	make_mirror_host forgejo-list-error
	add_github_repository first "$two_days" aaa1
	set_stub mirror-list-code 500
	expect_status 1 'mirror sync fails when the Forgejo list fails' \
		run_mirror_sync
	expect 'failed Forgejo list is reported' \
		output_has 'cannot read Forgejo repositories of mirrors'
	expect 'failed Forgejo list sends no migrate request' \
		api_not_called migrate
}

test_credential_checks() {
	make_mirror_host credentials
	add_github_repository widget "$two_days" aaa1
	set_stub github-expected-token other
	expect_status 1 'mirror sync refuses a rejected GitHub credential' \
		run_mirror_sync
	expect 'rejected GitHub credential is reported invalid' \
		output_has 'GitHub credential is invalid: '
	set_stub github-transport-status 1
	expect_status 1 'mirror sync stops when GitHub does not answer' \
		run_mirror_sync
	expect 'unreachable GitHub is reported unknown' \
		output_has 'GitHub credential is unknown: '
	set_stub api-user-code 401
	expect_status 1 'mirror sync refuses a rejected API credential' \
		run_mirror_sync
	expect 'rejected API credential is reported invalid' \
		output_has 'API credential is invalid: '
	expect 'credential failures send no migrate request' api_not_called migrate

	make_mirror_host late-github
	add_github_repository widget "$two_days" aaa1
	set_stub github-transport-status 1
	write_stub "$host_bin/sleep" <<'EOF'
[ "$(grep -c '^sleep ' "$stub_host/commands.log")" -lt 2 ] ||
	rm -f -- "$stub_host/stubs/github-transport-status"
EOF
	github_wait_seconds=60
	expect_status 0 'mirror sync waits until GitHub answers' run_mirror_sync
	expect 'wait for GitHub is announced once' test \
		"$(grep -c '^Waiting for GitHub$' "$command_output")" -eq 1
	expect 'wait for GitHub ends with its first answer' test \
		"$(grep -c '^sleep ' "$host_log")" -eq 2
	: >"$host_log"
	set_stub github-expected-token other
	expect_status 1 'mirror sync does not wait after a rejected credential' \
		run_mirror_sync
	expect 'rejected credential causes no wait' not_logged_regex '^sleep '
	github_wait_seconds=5
	set_stub github-transport-status 1
	expect_status 1 'mirror sync stops when GitHub returns and rejects the token' \
		run_mirror_sync
	expect 'wait for GitHub ends with a rejection' test \
		"$(grep -c '^sleep ' "$host_log")" -eq 2
	github_wait_seconds=0

	make_mirror_host unit-source
	expect_status 1 'full mirror sync fails without unit credentials' \
		run_job mirror-sync.sh
	expect 'full mirror sync does not read the credential store' \
		not_logged_regex '^systemd-creds '

	make_mirror_host unhealthy
	set_stub curl-status 7
	expect_status 1 'mirror sync fails when /api/healthz does not answer' \
		run_mirror_sync
	expect 'unhealthy Forgejo gets no API request' test \
		! -e "$host/stubs/api-calls.log"

	make_mirror_host unreadable-backup-dir
	write_instance_env ADMIN_NAME=forge-admin MIRROR_OWNER=mirrors \
		"BACKUP_DIR=$host/absent/backup"
	expect_status 0 'mirror sync does not need access to BACKUP_DIR' \
		run_mirror_sync

	make_mirror_host unset-owner
	write_instance_env ADMIN_NAME=forge-admin MIRROR_OWNER= \
		"BACKUP_DIR=$host/backup"
	expect_status 1 'mirror sync fails while MIRROR_OWNER is unset' \
		run_mirror_sync
	expect 'unset MIRROR_OWNER is named' output_has 'MIRROR_OWNER is not set'
}

test_reported_faults() {
	make_mirror_host faults
	add_github_repository occupied "$two_days" aaa1
	add_github_repository killed "$eleven_hours" bbb2
	add_github_repository rejected "$two_days" ccc3
	add_github_repository zebra "$two_days" ddd4
	add_forgejo_repository occupied false '' none
	add_forgejo_repository killed true '' none
	set_stub migrate-code-rejected 422
	set_stub migrate-error '{"message":"Migration failed: no access"}'
	expect_status 1 'mirror sync exits 1 on faults' run_mirror_sync
	expect 'repository that is no mirror is reported' \
		output_has 'not a mirror: mirrors/occupied'
	expect 'incomplete migration is reported despite a recent push' \
		output_has 'behind: mirrors/killed (incomplete migration)'
	expect 'failed migration prints the Forgejo message' \
		output_has '(HTTP 422): Migration failed: no access'
	expect 'failed migration is reported as missing mirror' \
		output_has 'missing mirror: mirrors/rejected'
	expect 'failed migration does not stop later repositories' \
		output_has 'Created mirror: mirrors/zebra'
	expect 'incomplete migration gets no sync request' \
		api_not_called '/mirror-sync$'

	make_mirror_host only-not-a-mirror
	add_forgejo_repository plain false '' none
	expect_status 1 'repository that is no mirror alone causes exit 1' \
		run_mirror_sync

	make_mirror_host only-incomplete
	add_github_repository killed "$two_days" aaa1
	add_forgejo_repository killed true '' aaa1
	expect_status 1 'incomplete migration alone causes exit 1' run_mirror_sync

	make_mirror_host failed-but-listed
	add_github_repository widget "$two_days" aaa1
	set_stub migrate-code-widget 504
	set_stub migrate-lists-failed 1
	expect_status 1 'failed migrate call causes exit 1 for a listed mirror' \
		run_mirror_sync
	expect 'listed mirror is not reported missing' output_lacks 'missing mirror:'

	make_mirror_host token-in-message
	add_github_repository widget "$two_days" aaa1
	set_stub migrate-code-widget 500
	set_stub migrate-error \
		"{\"message\":\"clone of https://oauth2:${stub_secret}-github-token@github.com\"}"
	expect_status 1 'failed migration whose message contains the token exits 1' \
		run_mirror_sync
	expect 'message with the token is not printed' output_lacks "$stub_secret"

	make_mirror_host unlisted
	add_github_repository widget "$two_days" aaa1
	set_stub migrate-unlisted 1
	expect_status 1 'created mirror that Forgejo does not list causes exit 1' \
		run_mirror_sync
	expect 'unlisted mirror is reported as missing' \
		output_has 'missing mirror: mirrors/widget'

	make_mirror_host organizations
	set_stub github-organizations \
		'[{"organization":{"login":"guild"}},{"organization":{"login":"club"}}]'
	add_github_repository widget "$two_days" aaa1
	expect_status 1 'organization membership causes exit 1' run_mirror_sync
	expect 'every organization page is reported' output_has \
		'organization repositories are not mirrored: club'
	expect 'organization membership does not stop the sync' \
		output_has 'Created mirror: mirrors/widget'
}

test_creates_missing_mirrors_across_pages
test_list_errors_stop_before_changes
test_credential_checks
test_reported_faults
finish_tests
