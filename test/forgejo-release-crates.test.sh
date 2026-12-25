#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-binary-helpers.sh
. "$(dirname -- "$0")/forgejo-binary-helpers.sh"
# shellcheck source=forgejo-release-helpers.sh
. "$(dirname -- "$0")/forgejo-release-helpers.sh"
# shellcheck source=forgejo-release-account-helpers.sh
. "$(dirname -- "$0")/forgejo-release-account-helpers.sh"
# shellcheck source=forgejo-crate-helpers.sh
. "$(dirname -- "$0")/forgejo-crate-helpers.sh"
# shellcheck source=forgejo-release-instance-helpers.sh
. "$(dirname -- "$0")/forgejo-release-instance-helpers.sh"

build_consumer() {
	consumer=$host/consumer-$user_crate-$1
	mkdir -p "$consumer/src" || exit 1
	printf '%s\n' '[package]' 'name = "consumer"' 'edition = "2024"' \
		'[dependencies]' \
		"$user_crate = { version = \"$1\", registry = \"private\" }" \
		>"$consumer/Cargo.toml"
	printf 'fn main() {\n\tprintln!("{}", %s::two());\n}\n' "$user_crate" \
		>"$consumer/src/main.rs"
	write_registry_config "$consumer"
	run_in_dir "$consumer" as_user NO_PROXY=localhost no_proxy=localhost \
		cargo run --quiet
}

test_first_release() {
	make_crate_repository first
	printf 'hidden\n' >"$workspace/crates/first_base/.hidden"
	printf '\n[dev-dependencies]\nfirst_user = { path = "../first_user" }\n' \
		>>"$workspace/crates/first_base/Cargo.toml"
	lock_crates
	push_change 'feat: hidden file'
	release_commit=$(git_author rev-list --max-parents=0 HEAD) || exit 1
	push_crate_release 0.1.1
	push_change 'docs: after the release'
	expect_status 0 'the first release of crates succeeds' run_release_in \
		"$clone" "CARGO_TARGET_DIR=$host/shared/target" \
		"CARGO_BUILD_BUILD_DIR=$host/shared/build"
	expect 'the release leaves the target folder of the user alone' test \
		! -e "$host/shared"
	expect 'the first release of crates names them' grep -qx \
		'Released 0.1.1: first_base first_user' "$command_output"
	expect_crate_release 'first release of crates' 0.1.1 \
		"v0.1.1 $release_commit"
	for crate in first_base first_user; do
		download_crate "$crate" 0.1.1
		expect "$crate: the index has the checksum of the file" test \
			"$(crate_checksum "$crate" 0.1.1)" = \
			"$(sha256sum "$host/$crate-0.1.1.crate" | cut -d ' ' -f 1)"
	done
	expect 'the crate names its commit' test "$(tar -xOzf \
		"$host/first_base-0.1.1.crate" \
		first_base-0.1.1/.cargo_vcs_info.json | jq -r .git.sha1)" = \
		"$release_commit"
	expect 'the crate has its hidden file' test "$(tar -xOzf \
		"$host/first_base-0.1.1.crate" first_base-0.1.1/.hidden)" = hidden
	expect 'the crate lacks its dev-dependency on a sibling' test "$(tar -xOzf \
		"$host/first_base-0.1.1.crate" first_base-0.1.1/Cargo.toml |
		grep -c first_user)" = 0
	expect_status 0 'a consumer builds the crate with the read token' \
		build_consumer 0.1.1
	expect 'the consumer runs the crate' grep -qx 2 "$command_output"
	expect_status 0 'a repeated release of crates succeeds' release
	expect 'a repeated release of crates names them' \
		output_has '0.1.1 is already released: first_base first_user (v0.1.1 on'
}

test_next_version_in_a_linked_worktree() {
	add_function first_user three 3
	push_change 'feat: three'
	fetch_release_tags
	git_author remote set-url --push origin \
		"$host/origins/octo/first.git" || exit 1
	git_author remote set-url origin git@github.com:octo/first.git || exit 1
	linked=$host/author/first-linked
	git_author worktree add -q "$linked" -b topic || exit 1
	reflog_before=$(run_isolated_git -C "$linked" reflog HEAD)
	record_calls_of cargo
	mv -- "$host/cache/cargo/credentials.toml" "$host/login-of-cargo" || exit 1
	expect_status 0 'next-version in a subfolder of a linked worktree succeeds' \
		run_in_dir "$linked/crates/first_user" as_user env -u http_proxy \
		-u HTTP_PROXY -u all_proxy -u ALL_PROXY NO_PROXY=other.test \
		no_proxy=other.test \
		"CARGO_REGISTRIES_PRIVATE_TOKEN=Bearer $read_token" \
		"$host_root/usr/local/bin/aegis-forgejo-client" next-version
	mv -- "$host/login-of-cargo" "$host/cache/cargo/credentials.toml" || exit 1
	rm -- "$host_bin/cargo" || exit 1
	expect 'next-version reaches the registry with the proxy settings of its session' \
		test "$(grep -i '^no_proxy=' "$host/environments" | LC_ALL=C sort -u |
			paste -sd ' ')" = 'NO_PROXY=other.test no_proxy=other.test'
	expect 'next-version names the version' output_has \
		"Next version: 0.1.2. Changed files in $linked:"
	expect 'next-version names the files' test \
		"$(sed -n '2,/^Commit them/p' "$command_output" | sed '$d' |
			LC_ALL=C sort | paste -sd ' ')" = \
		"$(run_isolated_git -C "$linked" status --short --untracked-files=all |
			cut -c 4- | LC_ALL=C sort | paste -sd ' ')"
	expect 'next-version does not move HEAD' test \
		"$(run_isolated_git -C "$linked" reflog HEAD)" = "$reflog_before"
	expect 'next-version stages nothing' run_isolated_git -C "$linked" diff \
		--cached --quiet
	expect 'next-version leaves no temporary file' no_release_files
	expect 'the changelog links the tags of the releases' grep -qF \
		'(https://github.com/octo/first/compare/v0.1.1...v0.1.2)' \
		"$linked/crates/first_user/CHANGELOG.md"
	run_isolated_git -C "$linked" add --all || exit 1
	run_isolated_git -C "$linked" commit -q -m 'chore(release): 0.1.2' || exit 1
	git_author merge -q --ff-only topic || exit 1
	git_author push -q origin main || exit 1
	expect_status 0 'the version of next-version is released' release
	expect_crate_release 'version of next-version' 0.1.1,0.1.2 \
		"v0.1.1 $(git_origin rev-parse 'v0.1.1^{commit}'),v0.1.2 $(git_author rev-parse HEAD)"
}

test_workspace_in_a_subfolder() {
	make_crate_repository sub rust/kernel
	expect_status 0 'a workspace in a subfolder is released' release
	add_function sub_user three 3
	push_change 'feat: three'
	push_crate_release
	expect 'the version step finds the workspace in a subfolder' \
		output_has 'Next version: 0.1.1.'
	expect_status 0 'the next version of a subfolder is released' release
	git_author mv rust/kernel kernel || exit 1
	workspace=$author/kernel
	add_function sub_user four 4
	push_change 'feat!: four in a workspace that moved'
	expect_status 1 'next-version for crates that moved is refused' next_version
	expect 'crates that moved: reason' output_has 'crates that were not compared'
	push_crate_release 0.2.0
	expect_status 0 'a workspace that moved is released' release
	expect 'a workspace that moved: note' \
		output_has 'Not compared with v0.1.1: moved crates'
	expect 'the released versions of a workspace that moved' test \
		"$(published_crates sub_base sub_user)" = \
		'sub_base 0.1.0,0.1.1,0.2.0 sub_user 0.1.0,0.1.1,0.2.0'
	add_function sub_user five 5
	push_change 'feat!: five'
	set_version_by_hand 0.2.0 0.2.1
	git_author mv kernel moved || exit 1
	push_change 'chore(release): 0.2.1 in a commit that moves the workspace'
	expect_refused_crates 'a low version in a commit that moves the workspace' \
		'version 0.2.1 is lower than 0.3.0'
}

test_short_names() {
	make_crate_repository short
	for crate in a ab abc Mixed; do
		write_crate "$crate" ''
	done
	lock_crates
	push_change 'feat: short names'
	push_crate_release 0.1.1
	expect_status 0 'crates with short names are released' release
	expect 'crates with short names are in the registry' test \
		"$(published_crates a ab abc mixed)" = \
		'a 0.1.1 ab 0.1.1 abc 0.1.1 mixed 0.1.1'
	expect_status 0 'a repeated release finds crates with short names' release
	expect 'a repeated release names crates with short names' \
		output_has '0.1.1 is already released: Mixed a ab abc short_base short_user'
}

test_refusals_of_next_version() {
	make_crate_repository refuses
	printf '// more\n' >>"$workspace/crates/refuses_user/src/lib.rs"
	expect_status 1 'next-version with an uncommitted change is refused' \
		next_version 0.1.1
	expect 'an uncommitted change: reason' \
		output_has 'uncommitted changes. Commit them first'
	push_change 'docs: comment'
	printf 'mine\n' >"$workspace/crates/refuses_user/CHANGELOG.md"
	git_author tag v0.1.0 || exit 1
	git_author push -q origin v0.1.0 || exit 1
	add_function refuses_user three 3
	git_author commit -q -m 'feat: three' crates || exit 1
	expect_status 1 'next-version over an untracked file is refused' next_version
	expect 'an untracked file stays' grep -qx mine \
		"$workspace/crates/refuses_user/CHANGELOG.md"
	expect 'a refused next-version changes no tracked file' \
		git_author diff --quiet HEAD
	rm -- "$workspace/crates/refuses_user/CHANGELOG.md" || exit 1
	printf 'untracked\n' >"$workspace/untracked"
	write_stub "$host_bin/release-plz" <<'EOF'
mktemp -d >/dev/null
exit 3
EOF
	expect_status 1 'next-version with a version tool that fails is refused' \
		next_version
	expect 'a version tool that fails: reason' output_has 'status 3: release-plz'
	expect 'a version tool that fails: its temporary folder is removed' \
		no_release_files
	rm -- "$host_bin/release-plz" || exit 1
	expect_status 1 'next-version with the current version is refused' \
		next_version 0.1.0
	expect 'the current version: reason' \
		output_has '0.1.0 is not above the current version 0.1.0'
	expect_status 1 'next-version with a prerelease is refused' \
		next_version 0.2.0-beta.1
	expect 'a prerelease: reason' \
		output_has 'no prereleases of crates: 0.2.0-beta.1'
	for missing_tool in cargo-semver-checks release-plz; do
		expect_status 1 "next-version without $missing_tool is refused" \
			without_program "$missing_tool" next_version
		expect "without $missing_tool: reason" \
			output_has "missing command: $missing_tool"
	done
	run_isolated_git clone -q --depth 1 \
		"file://$host/origins/octo/refuses.git" "$host/shallow" || exit 1
	expect_status 1 'next-version in a shallow clone is refused' run_in_dir \
		"$host/shallow" as_user \
		"$host_root/usr/local/bin/aegis-forgejo-client" next-version
	expect 'a shallow clone: reason' output_has 'git fetch --unshallow'
	write_stub "$host_bin/mktemp" <<'EOF'
printf '%s\n' "$*" >>"$stub_host/temporary-folders"
exec /usr/bin/mktemp -d "$stub_host/tmp/folder.XXXXXXXX"
EOF
	expect_status 1 'next-version outside a repository is refused' run_in_dir \
		"$host/tmp" as_user env -u TMPDIR \
		"$host_root/usr/local/bin/aegis-forgejo-client" next-version
	expect 'outside a repository: reason' output_has 'not in a Git worktree'
	expect 'the folder of a caller without a TMPDIR is on a disk' grep -qx \
		-- '-d /var/tmp/aegis-forgejo-release.XXXXXXXX' \
		"$host/temporary-folders"
	rm -- "$host_bin/mktemp" || exit 1
	expect 'a refused next-version names no command to repeat' \
		output_lacks 'Repeat with'
	expect_status 2 'next-version with two versions is refused' \
		next_version 0.1.1 0.1.2
	for wrong_argument in --help v0.1.1 ''; do
		expect_status 2 "next-version '$wrong_argument' is refused" \
			next_version "$wrong_argument"
	done

	sed -i 's/^RELEASE_USER=.*/RELEASE_USER=other/' \
		"$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
	mv -- "$token_file" "$token_file.away" || exit 1
	git_author remote remove origin || exit 1
	expect_status 0 'next-version of another user without the token succeeds' \
		next_version
	expect 'next-version without an origin prints no error of Git' \
		output_lacks 'No such remote'
	mv -- "$token_file.away" "$token_file" || exit 1
	sed -i "s/^RELEASE_USER=.*/RELEASE_USER=$release_user/" \
		"$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
	expect 'next-version ignores an untracked file' \
		output_has 'Next version: 0.1.1.'

	make_repository npm-packages
	expect_status 1 'next-version for npm packages is refused' run_in_dir \
		"$author" as_user "$host_root/usr/local/bin/aegis-forgejo-client" \
		next-version
	expect 'npm packages: reason' output_has 'such as bun run release'
}

write_foreign_crate() {
	mkdir -p "$1/src" || exit 1
	printf '[package]\nname = "%s"\nversion = "0.1.1"\n' "${1##*/}" \
		>"$1/Cargo.toml"
	printf 'pub fn one() -> u8 {\n\t7\n}\n' >"$1/src/lib.rs"
	printf '{"files": {}, "package": "%064d"}\n' 0 \
		>"$1/.cargo-checksum.json"
}

test_crates_with_foreign_names() {
	make_crate_repository taken
	write_foreign_crate "$host/crates-io/taken_base"
	printf '[source.crates-io]\nreplace-with = "%s"\n%s\ndirectory = "%s"\n' \
		copy '[source.copy]' "$host/crates-io" \
		>"$host/cache/cargo/config.toml" || exit 1
	sed -i 's/, registry = "private"//' "$workspace/Cargo.toml" || exit 1
	push_change 'refactor: sibling without a registry'
	expect_status 1 'next-version for a sibling with a foreign name is refused' \
		next_version 0.1.1
	expect 'a sibling with a foreign name: reason' output_has \
		"taken_user uses taken_base from a path, but consumers get the published crate"
	expect 'a sibling with a foreign name: the worktree is unchanged' test \
		-z "$(git_author status --short)"

	git_author revert -n HEAD || exit 1
	printf '%s = { package = "%s", version = "0.1.1" }\n' namesake taken_base \
		>>"$workspace/crates/taken_user/Cargo.toml"
	lock_crates
	push_change 'feat: public crate with the name of a sibling'
	expect_status 0 'next-version for a public crate with the name of a sibling succeeds' \
		next_version 0.1.2
	rm -- "$host/cache/cargo/config.toml" || exit 1
}

test_patched_private_crate() {
	make_crate_repository patched
	write_foreign_crate "$workspace/vendor/first_base"
	printf '\n[patch."%s"]\nfirst_base = { path = "vendor/first_base" }\n' \
		"$crate_index" >>"$workspace/Cargo.toml"
	printf 'first_base = { version = "=0.1.1", registry = "private" }\n' \
		>>"$workspace/crates/patched_user/Cargo.toml"
	run_in_dir "$workspace" as_user NO_PROXY=localhost no_proxy=localhost \
		cargo generate-lockfile --quiet || exit 1
	push_change 'feat: patched crate of the registry'
	expect_status 1 'next-version for a patched crate of the registry is refused' \
		next_version 0.1.1
	expect 'a patched crate of the registry: reason' output_has \
		"patched_user uses first_base from a path, but consumers get the published crate"
}

without_program() {
	hidden_program=$1
	shift
	mkdir -p "$host/programs" || exit 1
	rm -f -- "$host/programs"/* || exit 1
	for program_folder in /usr/bin "$(dirname -- "$(command -v cargo)")" \
		"$(dirname -- "$(command -v release-plz)")"; do
		ln -s "$program_folder"/* "$host/programs/" 2>/dev/null
	done
	rm -f -- "$host/programs/$hidden_program" || exit 1
	(
		PATH=$host_bin:$host/programs
		"$@"
	)
}

test_token_of_crates() {
	make_crate_repository secret
	for program in setsid git python3 cargo release-plz; do
		record_calls_of "$program"
	done
	expect_status 0 'a release of crates with recorded programs succeeds' release
	expect 'the upload of a crate is recorded' grep -q \
		'^python3 .*crate-publish.py ' "$host/arguments"
	expect 'the packing of the crates is recorded' grep -q \
		'^cargo package --locked -p secret_base -p secret_user$' \
		"$host/arguments"
	expect 'the token is not in the output' output_lacks "$release_token"
	expect_no_recorded_token
	for program in setsid git python3 cargo release-plz; do
		rm -- "$host_bin/$program" || exit 1
	done
}

make_instance private
log_in_cargo
test_first_release
test_next_version_in_a_linked_worktree
test_workspace_in_a_subfolder
test_short_names
test_refusals_of_next_version
test_crates_with_foreign_names
test_patched_private_crate
test_token_of_crates
finish_tests
