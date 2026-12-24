#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-release-helpers.sh
. "$(dirname -- "$0")/forgejo-release-helpers.sh"

record_calls_of() {
	recorded_program=$(command -v "$1") || exit 1
	cat >"$host_bin/$1" <<EOF || exit 1
#!/bin/sh
{
	printf '%s' "$1"
	printf ' %s' "\$@"
	printf '\n'
} >>"$host/arguments"
env >>"$host/environments"
grep -rlF -f "$token_file" "$host/tmp" >>"$host/files-with-token"
exec "$recorded_program" "\$@"
EOF
	chmod +x "$host_bin/$1" || exit 1
}

look_for_token() {
	cat <<EOF
env >"$host/$1-environment"
grep -rlF -f "$token_file" "$host/tmp" >"$host/$1-found" || true
EOF
}

test_token_stays_private() {
	make_repository private
	{
		printf 'cp index.js built.js\n'
		look_for_token build
	} >"$host/author/private/scripts/build.sh" || exit 1
	push_release
	look_for_token check >"$host/stubs/check-script" || exit 1
	for program in setsid git python3 bun npm; do
		record_calls_of "$program"
	done
	expect_status 0 'a release under a terminal without input succeeds' \
		run_in_dir "$clone" as_user python3 -I "$repo_root/test/forgejo-pty.py" \
		--inputs '' --timeout 60 -- \
		"$host_root/usr/local/bin/aegis-forgejo-client" release
	rm -f -- "$host/stubs/check-script"
	expect_released 'release under a terminal' '1.1.0 latest' \
		"v1.1.0 $release_commit"
	expect 'no program reads from a terminal' \
		not_logged_regex 'has a terminal or input'
	expect 'no program asks in a window' test \
		"$(grep -c '^GIT_ASKPASS=false$\|^SSH_ASKPASS_REQUIRE=never$' \
			"$host/check-environment")" -eq 2
	expect 'no program calls sudo' not_logged_regex '^sudo '
	expect 'the token is not in the output' output_lacks "$publish_token"

	expect 'the upload is recorded' grep -q '^npm publish .*--ignore-scripts' \
		"$host/arguments"
	expect 'the version tool is recorded' grep -qx 'bun run release' \
		"$host/arguments"
	expect 'the token is in no argument' \
		file_lacks "$publish_token" "$host/arguments"
	expect 'the token is in no environment' \
		file_lacks "$publish_token" "$host/environments"
	expect 'no program finds a temporary file with the token' test \
		! -s "$host/files-with-token"
	for script in check build; do
		expect "the $script has an environment" test \
			-s "$host/$script-environment"
		expect "the token is not in the environment of the $script" \
			file_lacks "$publish_token" "$host/$script-environment"
		expect "the $script finds no temporary file with the token" test \
			! -s "$host/$script-found"
	done
}

file_lacks() {
	[ -s "$2" ] && ! grep -qF -- "$1" "$2"
}

test_answer_with_the_token() {
	make_repository echo
	push_release
	printf 'echo\n' >"$host/registry/mode"
	cat >"$host_bin/rm" <<EOF || exit 1
#!/bin/sh
for removed_folder in "\$@"; do :; done
(cd "\$removed_folder" 2>/dev/null && grep -rlF -f "$token_file" -- .) \
	>>"$host/removed-with-token"
exec $(command -v rm) "\$@"
EOF
	chmod +x "$host_bin/rm" || exit 1
	expect_refused 'a registry that answers with the token' 'step "upload"'
	expect 'the token of the answer is not printed' \
		output_lacks "$publish_token"
	expect 'only the captured output of npm has the token of the answer' test \
		"$(cat "$host/removed-with-token")" = ./errors
	rm -f -- "$host_bin/rm"
	rm -f -- "$host/registry/mode"
}

test_token_file_with_two_lines() {
	make_repository lines
	push_release
	printf '%s\nmore\n' "$publish_token" >"$token_file" || exit 1
	expect_status 0 'a token file with a second line succeeds' release
	expect 'the token of the first line is not printed' \
		output_lacks "$publish_token"
	printf '%s\n' "$publish_token" >"$token_file" || exit 1
}

test_other_registry() {
	make_repository target
	first_registry=$registry
	first_port=$registry_port
	start_registry other-registry
	other_url=http://localhost:$registry_port/api/packages/packages/npm/
	printf '@priv:registry=%s\nregistry=%s\n//localhost:%s/:_authToken=other\n' \
		"$other_url" "$other_url" "$registry_port" >"$host/other-npmrc"
	cp -- "$host/other-npmrc" "$host/author/target/.npmrc" || exit 1
	cp -- "$host/other-npmrc" "$host/author/target/packages/target/.npmrc" ||
		exit 1
	sed 's#"publishConfig": {#&"@priv:registry": "'"$other_url"'",#' \
		"$host/author/target/packages/target/package.json" >"$host/manifest" ||
		exit 1
	mv -- "$host/manifest" "$host/author/target/packages/target/package.json" ||
		exit 1
	push_release
	cp -- "$host/other-npmrc" "$clone/.npmrc" || exit 1
	cp -- "$user_npmrc" "$host/user-npmrc-away" || exit 1
	cp -- "$host/other-npmrc" "$user_npmrc" || exit 1
	cp -- "$host/other-npmrc" "$user_home/.npmrc" || exit 1
	registry=$first_registry
	registry_port=$first_port
	expect_status 0 'a release with other registries in each npmrc succeeds' \
		run_release_in "$clone" "npm_config_registry=$other_url" \
		"npm_config_@priv:registry=$other_url" npm_config_tag=wrong
	expect_released 'release with other registries' '1.1.0 latest' \
		"v1.1.0 $release_commit"
	expect 'the other registry gets no request' test \
		! -e "$host/other-registry/requests"
	mv -- "$host/user-npmrc-away" "$user_npmrc" || exit 1
	rm -f -- "$user_home/.npmrc"
}

test_proxy() {
	make_repository proxy
	push_release
	closed_proxy=http://127.0.0.1:1
	expect_status 0 'a release with a proxy that fails succeeds' \
		run_release_in "$clone" "HTTP_PROXY=$closed_proxy" \
		"http_proxy=$closed_proxy" "HTTPS_PROXY=$closed_proxy" \
		"https_proxy=$closed_proxy" "ALL_PROXY=$closed_proxy" \
		"npm_config_proxy=$closed_proxy" NO_PROXY=other.test no_proxy=
	expect_released 'release with a proxy' '1.1.0 latest' \
		"v1.1.0 $release_commit"
	expect 'the check reaches the instance without the proxy' test \
		"$(sed -n 's/^NO_PROXY=//p; s/^no_proxy=//p' \
			"$host/check-environment" | LC_ALL=C sort | paste -sd ' ')" = \
		'localhost other.test,localhost'
}

make_release_host token
test_answer_with_the_token
test_token_file_with_two_lines
test_other_registry
test_proxy
test_token_stays_private
finish_tests
