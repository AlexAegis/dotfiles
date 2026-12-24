#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-release-helpers.sh
. "$(dirname -- "$0")/forgejo-release-helpers.sh"

replace_clone() {
	rm -rf -- "${clone:?}"
	as_user git clone -q "$@" "git@github.com:octo/$repository.git" "$clone" ||
		exit 1
}

test_shallow_clone() {
	make_repository shallow
	push_release
	push_change 'docs: after the release'
	replace_clone --depth 1
	expect_refused 'a shallow clone' 'git fetch --unshallow'
	expect 'a shallow clone: step' output_has 'step "fetch from origin"'
	as_user git -C "$clone" fetch -q --unshallow || exit 1
	expect_status 0 'the clone with its history succeeds' release
	expect_released 'clone with its history' '1.1.0 latest' \
		"v1.1.0 $release_commit"

	tag_release v2.0.0
	push_change 'feat!: breaking'
	push_release_as 1.1.1
	replace_clone --depth 1
	expect_refused 'a shallow clone with a version that is too low' \
		'git fetch --unshallow'
}

merge_topic() {
	git_author merge -q --no-ff -X theirs -m 'merge topic' topic \
		>/dev/null || exit 1
	git_author push -q origin main || exit 1
}

test_merged_release() {
	make_repository merged
	git_author switch -q -c topic || exit 1
	select_version ''
	git_author commit -q -a -m 'chore(release): next version' || exit 1
	release_commit=$(git_author rev-parse HEAD) || exit 1
	git_author switch -q main || exit 1
	sed 's/"scripts"/"license": "UNLICENSED", "scripts"/' \
		"$author/packages/merged/package.json" >"$host/manifest" || exit 1
	mv -- "$host/manifest" "$author/packages/merged/package.json" || exit 1
	push_change 'chore: license'
	merge_topic
	expect_status 0 'a release that a merge commit brings succeeds' release
	expect_released 'merged release' '1.1.0 latest' "v1.1.0 $release_commit"
}

make_partial_clone() {
	git_origin config uploadpack.allowFilter true || exit 1
	git_origin repack -q -a -d -b || exit 1
	rm -f -- "$host/stubs/failing-connection"
	replace_clone --filter=blob:none --no-checkout
	: >"$host_log"
}

test_failed_connections() {
	make_repository connections
	push_release
	sed 's/"scripts"/"license": "UNLICENSED", "scripts"/' \
		"$author/packages/connections/package.json" >"$host/manifest" || exit 1
	mv -- "$host/manifest" "$author/packages/connections/package.json" || exit 1
	push_change 'chore: license'
	failing=0
	wrong_answers=0
	while [ "$failing" -lt 40 ]; do
		failing=$((failing + 1))
		make_partial_clone
		set_stub failing-connection "$failing"
		failed_status=0
		release >"$command_output" 2>&1 || failed_status=$?
		[ "$failed_status" -ne 0 ] || break
		if output_has 'is lower than' || ! output_has 'Repeat with: ' ||
			! output_has 'fatal: '; then
			wrong_answers=$((wrong_answers + 1))
			sed "s/^/    connection $failing: /" "$command_output"
		fi
	done
	rm -f -- "$host/stubs/failing-connection"
	expect 'the release fails for some connections, then succeeds' test \
		"$failing" -gt 5 -a "$failing" -lt 40
	expect 'each failed connection is reported as such' test \
		"$wrong_answers" -eq 0
	expect_released 'after failed connections' '1.1.0 latest' \
		"v1.1.0 $release_commit"
}

test_connections_of_a_partial_clone() {
	make_repository many
	file_number=0
	while [ "$file_number" -lt 30 ]; do
		file_number=$((file_number + 1))
		printf 'old %s\n' "$file_number" >"$author/file-$file_number"
	done
	push_change 'feat: files'
	push_release
	make_partial_clone
	expect_status 0 'a partial clone with many missing files succeeds' release
	expect_released 'partial clone with many files' '1.1.0 latest' \
		"v1.1.0 $release_commit"
	connections=$(grep -c '^git-ssh .*git-upload-pack' "$host_log")
	expect "missing files share a connection ($connections in total)" test \
		"$connections" -le 12

	make_repository complete
	push_release
	: >"$host_log"
	expect_status 0 'a complete clone succeeds' release
	expect 'a complete clone fetches no missing files' test \
		"$(grep -c '^git-ssh .*git-upload-pack' "$host_log")" -eq 2
}

test_borrowed_objects() {
	make_repository borrowed
	push_release
	mv -- "$clone" "$clone-lender" || exit 1
	run_isolated_git clone -q --shared "$clone-lender" "$clone" || exit 1
	git_clone remote set-url origin git@github.com:octo/borrowed.git || exit 1
	expect_status 0 'a clone with borrowed objects succeeds' release
	expect_released 'borrowed objects' '1.1.0 latest' "v1.1.0 $release_commit"
}

test_replaced_commit() {
	make_repository replaced
	push_release
	as_user git -C "$clone" fetch -q || exit 1
	git_clone switch -q --detach "$release_commit" || exit 1
	printf 'export const name = "replacement";\n' \
		>"$clone/packages/replaced/index.js"
	git_clone commit -q -a -m replacement || exit 1
	git_clone replace "$release_commit" HEAD || exit 1
	expect_status 0 'a clone with a replaced commit succeeds' release
	expect_released 'replaced commit' '1.1.0 latest' "v1.1.0 $release_commit"
	expect 'the package has the original files' test \
		"$(packed_file 1.1.0 index.js)" = 'export const name = "replaced";'
}

make_release_host history
test_shallow_clone
test_merged_release
test_failed_connections
test_connections_of_a_partial_clone
test_borrowed_objects
test_replaced_commit
finish_tests
