#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-release-helpers.sh
. "$(dirname -- "$0")/forgejo-release-helpers.sh"

edit_manifest() {
	edited_manifest=$host/author/$repository/packages/$1/package.json
	sed "$2" "$edited_manifest" >"$edited_manifest.new" || exit 1
	! cmp -s "$edited_manifest" "$edited_manifest.new" || exit 1
	mv -- "$edited_manifest.new" "$edited_manifest" || exit 1
}

test_packages() {
	make_repository different
	push_release
	write_package different-more 3.0.0
	push_change 'feat: another version'
	expect_refused 'a repository with two versions' \
		'packages with different versions: packages/different-more/package.json 3.0.0, packages/different/package.json 1.1.0'

	make_repository unmarked
	edit_manifest unmarked 's/"files"/"private": true, "files"/'
	push_change 'fix: private'
	expect_refused 'a repository without a package for the registry' \
		"no npm package for $npm_url"

	make_repository owner
	edit_manifest owner 's#/packages/npm/#/other/npm/#'
	push_change 'fix: owner'
	expect_refused 'a registry of another owner' \
		"packages/owner/package.json: publishConfig.registry is not $npm_url"

	make_repository scope
	edit_manifest scope 's#@priv/scope#@public/scope#'
	push_release
	expect_refused 'a package outside the scope' \
		'@public/scope is outside the scope @priv'

	make_repository unscoped
	edit_manifest unscoped 's#@priv/unscoped#unscoped#'
	push_release
	expect_refused 'a package without a scope' 'not a package name with a scope'

	make_repository malformed
	push_release_as 1.1.0+build
	expect_refused 'a version with build metadata' \
		'not a version for a release: 1.1.0+build'

	make_repository broken
	printf '{ "publishConfig": "%s"\n' "$npm_url" \
		>"$host/author/broken/packages/broken/package.json"
	push_change 'fix: broken'
	expect_refused 'a manifest that is no JSON' \
		'cannot read packages/broken/package.json'
}

test_github() {
	make_repository public
	push_release
	for visibility in false null ''; do
		set_stub private-public "$visibility"
		expect_refused "a repository with private: '$visibility'" \
			'not a private repository: octo/public'
	done
	set_stub private-public true
	set_stub gh-status 1
	expect_refused 'a repository that gh cannot read' 'status 1: gh'
	set_stub gh-status 0
	expect 'no check runs for a public repository' test "$(checks_run)" -eq 0

	for other_origin in git@gitlab.com:octo/public.git \
		git@github.com.example:octo/public.git \
		git@notgithub.com:octo/public.git; do
		git_clone remote set-url origin "$other_origin" || exit 1
		expect_refused "the origin $other_origin" \
			'origin is not a GitHub repository'
	done
	git_clone remote set-url origin git@github.com:octo/public.git || exit 1
	git_clone remote set-url --push origin git@github.com:octo/other.git ||
		exit 1
	expect_refused 'an origin that pushes to another repository' \
		'origin pushes to another repository'
	for second_address in git@github.com:octo/other.git \
		git@gitlab.com:octo/other.git git@github.com:octo/public.git; do
		git_clone config --unset-all remote.origin.pushurl
		git_clone remote set-url --push origin git@github.com:octo/public.git ||
			exit 1
		git_clone remote set-url --add --push origin "$second_address" || exit 1
		expect_refused "a second push address $second_address" \
			'origin pushes to another repository'
	done
	expect 'no check runs for a refused repository' test "$(checks_run)" -eq 0
}

github_repository_of() {
	as_user sh -c 'aegis_forgejo_library_dir=$1 xdg_config_home=x env_file=x
		. "$1/library.sh"
		. "$1/release.sh"
		github_repository "$2"' sh "$forgejo_resources" "$1"
}

test_github_addresses() {
	for address in https://github.com/octo/some.repo.git \
		https://github.com/octo/some.repo https://github.com/octo/some.repo/ \
		https://user@github.com/octo/some.repo.git \
		git@github.com:octo/some.repo.git \
		ssh://git@github.com/octo/some.repo.git; do
		expect "GitHub address: $address" test \
			"$(github_repository_of "$address")" = octo/some.repo
	done
	for address in https://github.com.example/octo/repo \
		https://example.test/github.com/octo/repo \
		https://github.com@example.test/octo/repo \
		git@example.test:github.com/octo/repo /srv/github.com/octo/repo \
		https://github.com/octo/repo/more; do
		expect "not a GitHub address: $address" test \
			-z "$(github_repository_of "$address")"
	done
}

test_release_commit() {
	make_repository workflow
	mkdir -p "$host/author/workflow/.github/workflows" || exit 1
	printf 'on: push\n' >"$host/author/workflow/.github/workflows/publish.yml"
	push_release
	git_author rm -q -r .github || exit 1
	push_change 'ci: remove the workflow'
	expect_refused 'a release commit with a workflow' \
		'the release commit has .github/workflows, which v1.1.0 could start'

	make_repository moved-tag
	tag_release v1.1.0
	push_release_as 1.1.0
	expect_refused 'a tag on another commit' 'v1.1.0 is on another commit'
}

test_tag_without_the_package() {
	make_repository deleted
	push_release
	expect_status 0 'a release before its deletion succeeds' release
	stop_registries
	mv -- "$host/registry" "$host/registry-with-deleted" || exit 1
	start_registry_at registry "$registry_port"
	push_change 'docs: after the deletion'
	: >"$host_log"
	expect_refused 'a version that was deleted in the registry' \
		'v1.1.0 exists, but the registry does not have @priv/deleted 1.1.0. Release the next version'
	expect 'a deleted version runs no check' test "$(checks_run)" -eq 0
	push_change 'fix: next'
	push_release
	expect_status 0 'the version after a deleted one succeeds' release
	expect 'the version after a deleted one is uploaded' test "$(uploads)" = \
		'1.1.1 latest'
}

test_rebased_release() {
	make_repository rebased
	: >"$host_log"
	tag_release v1.0.0
	git_author switch -q -c topic || exit 1
	printf 'fixed\n' >"$host/author/rebased/fixed"
	git_author add fixed || exit 1
	git_author commit -q -m 'fix: topic' || exit 1
	select_version ''
	git_author commit -q -a -m 'chore(release): next version' || exit 1
	git_author switch -q main || exit 1
	push_change 'feat!: breaking'
	git_author rebase -q main topic || exit 1
	git_author switch -q main || exit 1
	git_author merge -q --ff-only topic || exit 1
	git_author push -q origin main || exit 1
	expect_refused 'a release rebased over a breaking change' \
		'version 1.0.1 is lower than 2.0.0'
	expect 'no check runs for a version that is too low' \
		not_logged_regex '^aegis-full-check commit'

	push_release
	expect_status 0 'the next version of the tool succeeds' release
	expect_released 'next version of the tool' '2.0.0 latest' \
		"v1.0.0 $(git_origin rev-parse 'v1.0.0^{commit}'),v2.0.0 $release_commit"
}

test_order_of_versions() {
	while read -r refused lower_version selected_version; do
		expect_status "$refused" \
			"$lower_version against the selected $selected_version" \
			python3 -I "$forgejo_resources/release-files.py" refuse-lower \
			"$lower_version" "$selected_version"
	done <<'EOF'
0 1.4.0 1.4.0
0 1.10.0 1.9.3
0 1.4.0 1.4.0-beta.2
0 1.4.0-beta.2 1.4.0
0 2.0.0-beta.1 1.4.0
1 1.9.3 1.10.0
1 1.3.9 1.4.0
1 1.4.0-beta.2 1.4.1
1 1.4.0-beta.2 2.0.0
EOF
	while read -r highest_version first_version second_version; do
		mkdir -p "$host/versions/first" "$host/versions/second" || exit 1
		printf '{"version": "%s"}\n' "$first_version" \
			>"$host/versions/first/package.json"
		printf '{"version": "%s"}\n' "$second_version" \
			>"$host/versions/second/package.json"
		expect "the highest of $first_version and $second_version" test \
			"$(python3 -I "$forgejo_resources/release-files.py" \
				highest-version "$host/versions" first/package.json \
				second/package.json missing/package.json)" = "$highest_version"
	done <<'EOF'
1.10.0 1.10.0 1.9.0
1.0.0 1.0.0 1.0.0-rc.1
1.0.0-rc.10 1.0.0-rc.9 1.0.0-rc.10
1.0.0-rc.1 1.0.0-beta.2 1.0.0-rc.1
1.0.0-rc 1.0.0-1 1.0.0-rc
EOF
}

test_late_tag() {
	make_repository late
	tag_release v1.0.0
	push_change 'feat: one'
	push_release
	earlier_release=$release_commit
	push_change 'fix: two'
	push_release
	git_author tag -a -m v1.1.0 v1.1.0 "$earlier_release" || exit 1
	git_author push -q origin v1.1.0 || exit 1
	expect_status 0 'a version above the selected one succeeds' release
	expect 'the higher version is uploaded' test "$(uploads)" = '1.2.0 latest'
}

test_tool_that_fails() {
	make_repository tool
	printf 'echo tool-output; exit 3\n' >"$host/author/tool/scripts/next-version.sh"
	push_change 'fix: tool'
	write_version_tool "$host/author/tool/scripts/next-version.sh"
	push_release
	expect_refused 'a version tool that fails' tool-output
}

test_failed_check() {
	make_repository checked
	push_release
	set_stub check-status 1
	expect_refused 'a failed check' \
		"aegis-full-check commit $release_commit: status 1"
	set_stub check-status 0
	push_change 'fix: check'
	push_release
	expect_status 0 'the version after a failed check succeeds' release
	expect_released 'version after a failed check' '1.2.0 latest' \
		"v1.2.0 $release_commit"
}

test_local_dependency() {
	make_repository local
	mkdir -p "$host/author/local/packages/local/vendor" || exit 1
	printf '{"name":"vendored","version":"1.0.0"}\n' \
		>"$host/author/local/packages/local/vendor/package.json"
	edit_manifest local \
		's#"files"#"dependencies": { "vendored": "file:./vendor" }, "files"#'
	push_release
	expect_refused 'a package with a file: dependency' \
		'@priv/local: dependencies has a local dependency: vendored file:'

	integrity_folder=$host/integrity
	mkdir -p "$integrity_folder/package" || exit 1
	for table in dependencies devDependencies optionalDependencies \
		peerDependencies; do
		for spec in link:other file:../other workspace:^ ../other; do
			printf '{"name":"@priv/x","version":"1.0.0","%s":{"other":"%s"}}\n' \
				"$table" "$spec" >"$integrity_folder/package/package.json"
			tar -czf "$integrity_folder/x.tgz" -C "$integrity_folder" package ||
				exit 1
			expect_status 1 "$table with $spec is refused" \
				python3 -I "$forgejo_resources/release-files.py" integrity \
				"$integrity_folder/x.tgz" @priv/x 1.0.0
			expect "$table with $spec: reason" output_has 'local dependency'
		done
	done
}

test_changed_package_name() {
	make_repository renamed
	printf '%s\n' 'cp index.js built.js' \
		"sed 's#@priv/renamed#@priv/other#' package.json >new" \
		'mv new package.json' >"$host/author/renamed/scripts/build.sh"
	push_release
	expect_refused 'a build that changes the name' \
		'packed manifest is @priv/other 1.1.0, expected @priv/renamed 1.1.0'
}

test_registry() {
	make_repository bytes
	push_release
	printf 'swap\n' >"$host/registry/mode"
	expect_status 1 'an upload that arrives with other bytes fails' release
	expect 'other bytes: reason' \
		output_has 'the registry has other bytes for @priv/bytes 1.1.0'
	expect 'other bytes: no tag' test -z "$(origin_tags)"
	rm -f -- "$host/registry/mode"
	expect_refused 'a version with other bytes in the registry' \
		'the registry has other bytes for @priv/bytes 1.1.0'

	make_repository redirect
	push_release
	git_author tag -a -m v1.1.0 v1.1.0 || exit 1
	git_author push -q origin v1.1.0 || exit 1
	printf 'redirect\n' >"$host/registry/mode"
	expect_refused 'a registry that redirects' 'refused HTTP 302 redirect'
	rm -f -- "$host/registry/mode"
}

test_setup() {
	make_repository setup
	push_release
	mv -- "$host_bin/aegis-full-check" "$host/full-check-away" || exit 1
	path_of_machine=$PATH
	PATH=/usr/bin:/bin
	expect_refused 'a machine without the full check' \
		'missing command: aegis-full-check'
	PATH=$path_of_machine
	mv -- "$host/full-check-away" "$host_bin/aegis-full-check" || exit 1

	set_stub fetch-status 1
	expect_refused 'a failed fetch' 'fetch from origin'
	set_stub fetch-status 0

	chmod 644 "$token_file" || exit 1
	expect_refused 'a token file that others can read' \
		'token file is not private'
	chmod 600 "$token_file" || exit 1
	mv -- "$token_file" "$token_file.away" || exit 1
	expect_refused 'a missing token file' 'missing token file'
	ln -s "$token_file.away" "$token_file" || exit 1
	expect_refused 'a link as token file' 'missing token file'
	rm -f -- "$token_file"
	mv -- "$token_file.away" "$token_file" || exit 1

	environment_file=$user_xdg/environment.d/60-aegis-forgejo.conf
	mv -- "$environment_file" "$environment_file.away" || exit 1
	expect_refused 'a client without the environment file' \
		'run aegis-forgejo-client apply first'
	sed 's/^AEGIS_FORGEJO_URL=.*/AEGIS_FORGEJO_URL=http:\/\/old.test/' \
		"$environment_file.away" >"$environment_file" || exit 1
	expect_refused 'an outdated environment file' \
		'environment file is outdated'
	mv -- "$environment_file.away" "$environment_file" || exit 1

	expect_status 1 'a folder without a repository is refused' \
		run_release_in "$host/tmp"
	expect 'folder without a repository: reason' \
		output_has 'not in a Git repository'
	expect_status 2 'an unknown option is refused' run_in_dir "$clone" \
		as_user "$host_root/usr/local/bin/aegis-forgejo-client" release --now
	expect_status 0 'the repaired setup releases' release
}

make_release_host refusals
test_packages
test_github
test_github_addresses
test_release_commit
test_tag_without_the_package
test_rebased_release
test_order_of_versions
test_late_tag
test_tool_that_fails
test_failed_check
test_local_dependency
test_changed_package_name
test_registry
test_setup
finish_tests
