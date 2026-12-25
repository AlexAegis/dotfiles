#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-release-helpers.sh
. "$(dirname -- "$0")/forgejo-release-helpers.sh"

test_first_release() {
	make_repository first
	push_release
	first_commit=$release_commit
	push_change 'docs: after the release'
	printf 'export const name = "later";\n' \
		>"$host/author/first/packages/first/index.js"
	push_change 'fix: later change'
	expect_status 0 'first release succeeds' release
	expect 'first release: names the package' \
		output_has 'Released 1.1.0: @priv/first (latest)'
	expect_released 'first release' '1.1.0 latest' "v1.1.0 $first_commit"
	expect 'later commits are not in the package' test \
		"$(packed_file 1.1.0 index.js)" = 'export const name = "first";'
	expect 'the package has the built file' test "$(packed_files 1.1.0)" = \
		'package/built.js package/index.js package/package.json'
	expect 'the full check runs on the release commit' \
		logged "aegis-full-check commit $first_commit"
	expect 'the check has the settings of the environment file' test \
		"$(grep -c "^AEGIS_FORGEJO_URL=http://localhost:\|^CARGO_REGISTRIES_MY_PRIV_INDEX=" \
			"$host/check-environment")" -eq 2
	expect 'the clone gets no local tag' test -z "$(git_clone tag)"

	: >"$host_log"
	expect_status 0 'a repeated release succeeds' release
	expect 'a repeated release names the tag and the later commits' output_has \
		"1.1.0 is already released: @priv/first (v1.1.0 on $first_commit, 2 later commits on main)"
	expect 'a repeated release runs no check' test "$(checks_run)" -eq 0
	expect_released 'repeated release' '1.1.0 latest' "v1.1.0 $first_commit"
}

test_next_versions() {
	make_repository versions
	push_release
	push_change 'fix: one'
	push_release
	push_change 'feat: two'
	push_release
	expect_status 0 'two releases in one pull succeed' release
	expect_released 'only the newer release' '1.3.0 latest' \
		"v1.3.0 $release_commit"
	tags_so_far="v1.3.0 $release_commit"

	push_change 'feat: three'
	push_release_as 1.4.0-beta.2
	expect_status 0 'a prerelease succeeds' release
	expect_released 'prerelease' '1.3.0 latest,1.4.0-beta.2 next' \
		"$tags_so_far,v1.4.0-beta.2 $release_commit"
}

test_first_commit_is_the_release() {
	make_repository root
	release_commit=$(git_author rev-parse HEAD) || exit 1
	expect_status 0 'a release of the first commit succeeds' release
	expect_released 'release of the first commit' '1.0.0 latest' \
		"v1.0.0 $release_commit"
}

test_new_package_waits_for_a_version() {
	make_repository several
	write_package several-more 1.0.0
	run_in_dir "$host/author/several" as_user bun install --lockfile-only \
		>/dev/null 2>&1 || exit 1
	push_change 'feat: second package'
	push_release
	write_package several-late 1.1.0
	push_change 'feat: third package'
	expect_status 0 'a release of two packages succeeds' release
	expect 'both packages are uploaded' test \
		"$(uploads several) $(uploads several-more)" = \
		'1.1.0 latest 1.1.0 latest'
	expect 'a package after the release commit is not uploaded' test \
		-z "$(uploads several-late)"
	expect_status 0 'the late package does not repeat the release' release
	expect 'the release has nothing to do' \
		output_has '1.1.0 is already released'
}

test_state_of_the_clone() {
	make_repository state
	push_release
	printf 'dirty\n' >>"$clone/packages/state/index.js"
	printf 'untracked\n' >"$clone/packages/state/built.js"
	printf '* export-ignore\n' >"$clone/.gitattributes"
	git_clone switch -q -c other || exit 1
	git_clone update-ref refs/remotes/origin/main \
		"$(git_clone commit-tree -m wrong 'HEAD^{tree}')" || exit 1
	git_clone tag v1.1.0 HEAD || exit 1
	expect_status 0 'a clone with edits on another branch releases' release
	expect_released 'clone with edits' '1.1.0 latest' "v1.1.0 $release_commit"
	expect 'local edits are not in the package' test \
		"$(packed_scripts 1.1.0)" = \
		'export const name = "state";
export const name = "state";'
	expect 'the clone keeps its branch' test \
		"$(git_clone symbolic-ref --short HEAD)" = other
	expect 'the clone keeps its edits' grep -qx dirty \
		"$clone/packages/state/index.js"
	expect 'the clone keeps its tag' test "$(git_clone rev-parse v1.1.0)" = \
		"$(git_clone rev-parse HEAD)"

	push_change 'fix: more'
	push_release
	git_clone worktree add -q "$host/clones/state-linked" -b linked || exit 1
	expect_status 0 'a subfolder of a linked worktree releases' \
		run_release_in "$host/clones/state-linked/packages/state"
	expect 'linked worktree: uploaded' test "$(uploads)" = \
		'1.1.0 latest,1.1.1 latest'
}

test_git_variables_of_the_caller() {
	make_repository variables
	push_release
	index_before=$(cksum <"$clone/.git/index") || exit 1
	expect_status 0 'a release with the Git variables of a hook succeeds' \
		run_release_in "$clone" "GIT_DIR=$clone/.git" "GIT_WORK_TREE=$clone" \
		"GIT_INDEX_FILE=$clone/.git/index"
	expect_released 'Git variables of a hook' '1.1.0 latest' \
		"v1.1.0 $release_commit"
	expect 'the index of the clone stays' test \
		"$(cksum <"$clone/.git/index")" = "$index_before"
}

test_files_of_the_check() {
	make_repository written
	push_release
	cat >"$host/stubs/check-script" <<EOF || exit 1
find "$host/tmp" "$clone" -name package.json -not -path '*/node_modules/*' |
	while IFS= read -r manifest; do
		printf 'written\n' >"\$(dirname -- "\$manifest")/built.js"
		printf 'written\n' >"\$(dirname -- "\$manifest")/index.js"
	done
find "$host/tmp" -name index.js >"$host/found-by-check"
EOF
	expect_status 0 'a release after a check that writes files succeeds' release
	rm -f -- "$host/stubs/check-script"
	expect 'files of the check are not in the package' test \
		"$(packed_scripts 1.1.0)" = \
		'export const name = "written";
export const name = "written";'
	expect 'the check finds no folder of the package' test \
		! -s "$host/found-by-check"
}

test_partial_clone() {
	make_repository partial
	git_origin config uploadpack.allowFilter true || exit 1
	rm -rf -- "${clone:?}"
	as_user git clone -q --filter=blob:none --no-checkout \
		git@github.com:octo/partial.git "$clone" || exit 1
	push_release
	push_change 'docs: after the release'
	cat >"$host/stubs/check-script" <<'EOF' || exit 1
GIT_NO_LAZY_FETCH=1 git archive "$2" >/dev/null || exit 1
EOF
	expect_status 0 'a release from a partial clone succeeds' release
	rm -f -- "$host/stubs/check-script"
	expect_released 'partial clone' '1.1.0 latest' "v1.1.0 $release_commit"
}

test_hook() {
	make_repository hook
	mkdir -p "$clone/.git/hooks" || exit 1
	cat >"$clone/.git/hooks/post-merge" <<EOF || exit 1
#!/bin/sh
exec "$host_root/usr/local/bin/aegis-forgejo-client" release --after-merge
EOF
	chmod +x "$clone/.git/hooks/post-merge" || exit 1
	git_clone worktree add -q "$host/clones/hook-linked" -b linked || exit 1
	push_release
	as_user git -C "$clone" fetch -q || exit 1

	expect_status 0 'a merge in a linked worktree succeeds' \
		as_user git -C "$host/clones/hook-linked" merge -q --ff-only origin/main
	expect 'a merge in a linked worktree prints nothing' test ! -s "$command_output"
	expect 'a merge in a linked worktree releases nothing' test -z "$(uploads)"

	for other_user in other ''; do
		sed -i "s/^RELEASE_USER=.*/RELEASE_USER=$other_user/" \
			"$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
		expect_status 0 "the hook with the release user '$other_user' succeeds" \
			run_in_dir "$clone" as_user .git/hooks/post-merge
		expect "the hook with the release user '$other_user' prints nothing" \
			test ! -s "$command_output"
		expect_status 1 "a release with the release user '$other_user' is refused" \
			release
		expect "the release user '$other_user': reason" output_has \
			"${other_user:+only other releases packages on this machine}"
	done
	expect 'an empty release user: reason' output_has 'RELEASE_USER is not set'
	printf '%s\n' RELEASE_USER=other NPM_SCOPE=without-at \
		>>"$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
	expect_status 0 'the hook of another user passes with an invalid setting' \
		run_in_dir "$clone" as_user .git/hooks/post-merge
	expect 'the hook of another user says nothing about an invalid setting' \
		test ! -s "$command_output"
	sed -i "s/^RELEASE_USER=other$/RELEASE_USER=$release_user/" \
		"$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
	expect_status 1 'the hook of the release user fails with an invalid setting' \
		run_in_dir "$clone" as_user .git/hooks/post-merge
	expect 'the hook of the release user names the invalid setting' \
		output_has 'NPM_SCOPE must start with @'
	sed -i '/^NPM_SCOPE=without-at$/d' \
		"$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
	expect 'another release user releases nothing' test -z "$(uploads)"

	instance_file=$host_root/etc/aegis-forgejo/instance.env
	mv -- "$instance_file" "$instance_file.away" || exit 1
	expect_status 0 'the hook before the first configure succeeds' \
		run_in_dir "$clone" as_user .git/hooks/post-merge
	expect 'the hook before the first configure prints nothing' \
		test ! -s "$command_output"
	expect_status 1 'a release before the first configure fails' release
	expect 'a release before the first configure names the missing file' \
		output_has "missing $instance_file"
	mv -- "$instance_file.away" "$instance_file" || exit 1
	sed -i "s/^RELEASE_USER=.*/RELEASE_USER=$release_user/" \
		"$host_root/etc/aegis-forgejo/instance.local.env" || exit 1

	mv -- "$token_file" "$token_file.away" || exit 1
	expect_status 1 'the hook without the token file fails' \
		run_in_dir "$clone" as_user .git/hooks/post-merge
	expect 'the hook without the token file names it' \
		output_has "cannot read $token_file"
	mv -- "$token_file.away" "$token_file" || exit 1

	expect_status 0 'a pull in the main clone succeeds' \
		as_user git -C "$clone" pull -q --ff-only origin main
	expect_released 'pull in the main clone' '1.1.0 latest' \
		"v1.1.0 $release_commit"

	push_change 'fix: more'
	push_release
	set_stub check-status 1
	expect_status 0 'a pull with a failed release succeeds' \
		as_user git -C "$clone" pull -q --ff-only origin main
	set_stub check-status 0
	expect 'the hook names the failed step' output_has 'full check'
	expect 'the hook names the command' \
		output_has 'Repeat with: aegis-forgejo-client release'
}

make_release_host release
test_first_release
test_next_versions
test_first_commit_is_the_release
test_new_package_waits_for_a_version
test_state_of_the_clone
test_git_variables_of_the_caller
test_files_of_the_check
test_partial_clone
test_hook
finish_tests
