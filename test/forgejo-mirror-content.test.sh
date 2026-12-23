#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-mirror-helpers.sh
. "$(dirname -- "$0")/forgejo-mirror-helpers.sh"

two_days=172800
eleven_hours=39600
thirteen_hours=46800

test_content_check() {
	make_mirror_host behind
	add_github_repository lagging "$two_days" new1
	add_github_repository recent "$eleven_hours" new2
	add_github_repository emptied "$two_days" new3
	add_github_repository current "$two_days" same4
	add_github_repository blank "$two_days" none
	add_github_repository thirteen "$thirteen_hours" new5
	add_github_repository unpushed "$two_days" new6
	update_stub_json github-repositories '.[-1].pushed_at = null'
	add_forgejo_repository thirteen true 8h0m0s old5
	add_forgejo_repository unpushed true 8h0m0s old6
	add_forgejo_repository lagging true 8h0m0s old1
	add_forgejo_repository recent true 8h0m0s old2
	add_forgejo_repository emptied true 8h0m0s none
	add_forgejo_repository current true 8h0m0s same4
	add_forgejo_repository blank true 8h0m0s none
	expect_status 1 'mirror sync exits 1 when mirrors are behind' run_mirror_sync
	expect 'mirror with another head is behind' \
		output_has 'behind: mirrors/lagging'
	expect 'mirror without the head is behind' \
		output_has 'behind: mirrors/emptied'
	expect 'mirror sync requests a sync before it reports a mirror' api_called \
		'POST api/v1/repos/mirrors/lagging/mirror-sync'
	expect 'mirror of a repository pushed 13 hours ago is judged' \
		output_has 'behind: mirrors/thirteen'
	expect 'mirror of a repository that was never pushed to is judged' \
		output_has 'behind: mirrors/unpushed'
	expect 'mirror of a repository pushed within 12 hours is not judged' \
		output_lacks 'mirrors/recent'
	expect 'mirror with the same head is not reported' \
		output_lacks 'mirrors/current'
	expect 'mirror of an empty repository is not reported' \
		output_lacks 'mirrors/blank'

	set_stub sync-updates-head 1
	expect_status 0 'mirror that catches up after the requested sync passes' \
		run_mirror_sync
	expect 'caught up mirror is not reported behind' output_lacks 'behind:'

	make_mirror_host request-count
	add_github_repository widget "$two_days" new1
	add_forgejo_repository widget true 8h0m0s old1
	expect_status 1 'mirror that stays behind causes exit 1' run_mirror_sync
	expect 'wait for a sync reads the GitHub head only twice' test \
		"$(grep -c '/branches/' "$host/stubs/github-calls.log")" -eq 2
	expect 'wait for a sync reads the mirror head repeatedly' test \
		"$(grep -c '^GET .*/branches/' "$host/stubs/api-calls.log")" -ge 3

	make_mirror_host slow-sync
	add_github_repository widget "$two_days" new1
	add_forgejo_repository widget true 8h0m0s old1
	write_stub "$host_bin/sleep" <<'EOF'
[ "$(grep -c '^sleep ' "$stub_host/commands.log")" -lt 2 ] ||
	cp -- "$stub_host/stubs/github-heads" "$stub_host/stubs/mirror-heads"
EOF
	mirror_wait_seconds=60
	expect_status 0 'mirror that catches up at the second comparison passes' \
		run_mirror_sync
	mirror_wait_seconds=1
	expect 'wait ends when the mirror has caught up' test \
		"$(grep -c '^sleep ' "$host_log")" -eq 2

	make_mirror_host sha256-heads
	add_github_repository widget "$two_days" none
	add_forgejo_repository widget true 8h0m0s none
	sha256_head=$(commit_id aaa1)$(commit_id bbb2 | cut -c1-24)
	set_stub_head github widget:main "$sha256_head"
	set_stub_head mirror widget:main "$sha256_head"
	expect_status 0 'mirror sync compares SHA-256 commit IDs' run_mirror_sync

	make_mirror_host refused-sync
	add_github_repository widget "$two_days" new1
	add_forgejo_repository widget true 8h0m0s old1
	set_stub sync-code 500
	set_stub sync-updates-head 1
	expect_status 1 'refused sync request causes exit 1' run_mirror_sync
	expect 'refused sync request is the only fault' output_lacks 'behind:'
	expect 'refused sync request names repository and status' \
		output_has 'cannot request sync of mirrors/widget (HTTP 500)'

	make_mirror_host head-errors
	add_github_repository widget "$two_days" aaa1
	add_forgejo_repository widget true 8h0m0s aaa1
	set_stub github-head-code 403
	expect_status 1 'unreadable GitHub head causes exit 1' run_mirror_sync
	expect 'unreadable GitHub head is not reported behind' output_lacks 'behind:'
	expect 'unreadable GitHub head names repository and status' \
		output_has 'cannot read GitHub head of octo/widget (HTTP 403)'
	set_stub github-head-code 200
	set_stub mirror-head-code 500
	expect_status 1 'unreadable mirror head causes exit 1' run_mirror_sync
	expect 'unreadable mirror head names repository and status' \
		output_has 'cannot read mirror head of mirrors/widget (HTTP 500)'

	make_mirror_host branch-name
	add_github_repository widget "$two_days" none
	add_forgejo_repository widget true 8h0m0s none
	update_stub_json github-repositories '.[0].default_branch = "release/1 #x"'
	set_stub_head github 'widget:release%2F1%20%23x' "$(commit_id aaa1)"
	set_stub_head mirror 'widget:release%2F1%20%23x' "$(commit_id bbb2)"
	expect_status 1 'percent-encoded branch name reaches both servers' \
		run_mirror_sync
	expect 'heads of a percent-encoded branch name are compared' \
		output_has 'behind: mirrors/widget'
}

test_refuses_malformed_heads() {
	head_index=0
	for refused_head in "$(commit_id aaa1) " none abc123 \
		"$(commit_id aaa1)
../../admin/users octo/x main $(commit_id bbb2)"; do
		head_index=$((head_index + 1))
		make_mirror_host "refused-head-$head_index"
		add_github_repository widget "$two_days" aaa1
		add_forgejo_repository widget true 8h0m0s aaa1
		set_stub_head github widget:main "$refused_head"
		expect_status 1 "mirror sync refuses malformed GitHub head $head_index" \
			run_mirror_sync
		expect "malformed GitHub head $head_index is reported" \
			output_has 'cannot read GitHub head of octo/widget (HTTP 200)'
		expect "malformed GitHub head $head_index reaches no Forgejo URL" \
			api_not_called '/mirror-sync$\|admin/users'
	done

	make_mirror_host repeated-head-body
	add_github_repository widget "$two_days" aaa1
	add_forgejo_repository widget true 8h0m0s aaa1
	set_stub github-head-body "$(printf '{"commit":{"sha":"%s"}} ' \
		"$(commit_id aaa1)" "$(commit_id bbb2)")"
	expect_status 1 'mirror sync refuses a head answer with two documents' \
		run_mirror_sync
	expect 'head answer with two documents is reported' \
		output_has 'cannot read GitHub head of octo/widget (HTTP 200)'
	expect 'head answer with two documents causes no sync request' \
		api_not_called '/mirror-sync$'

	make_mirror_host refused-mirror-head
	add_github_repository widget "$two_days" none
	add_forgejo_repository widget true 8h0m0s aaa1
	set_stub_head mirror widget:main none
	expect_status 1 'mirror sync refuses a malformed mirror head' run_mirror_sync
	expect 'malformed mirror head is reported' \
		output_has 'cannot read mirror head of mirrors/widget (HTTP 200)'
}

test_interrupted_sync_removes_tokens() {
	for signal_name in INT TERM; do
		make_mirror_host "interrupted-$signal_name"
		add_github_repository widget "$two_days" new1
		add_forgejo_repository widget true 8h0m0s old1
		write_stub "$host_bin/sleep" <<EOF
find '$host/tmp' -name github-token >'$host/tokens-at-signal'
kill -$signal_name "\$PPID"
EOF
		expect_status 1 "SIG$signal_name stops the mirror sync" run_mirror_sync
		expect "SIG$signal_name arrives while the token file exists" \
			test -s "$host/tokens-at-signal"
		expect "SIG$signal_name ends the mirror sync before its report" \
			output_lacks 'GitHub repositories:'
		expect "SIG$signal_name leaves no temporary file" no_temporary_files
	done
}

test_content_check
test_refuses_malformed_heads
test_interrupted_sync_removes_tokens
finish_tests
