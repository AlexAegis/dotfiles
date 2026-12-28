# shellcheck shell=sh

: "${aegis_forgejo_library_dir:?}"
: "${aegis_forgejo_release_network_seconds:?}"
: "${aegis_forgejo_release_work_seconds:?}"
: "${npm_url:=}" "${npm_scope:=}" "${cargo_registry:=}" "${cargo_index_url:=}"
: "${current_folder:=}" "${default_ref:=}" "${package_kind:=}"
: "${publish_token:=}"
: "${release_commit:=}" "${release_dir:=}" "${release_folder:=}"
: "${release_step:=}" "${tool_dir:=}" "${version:=}"
: "${compared_manifest:=}" "${next_version_arg:=}"

run_cargo_tool() {
	cargo_folder=$1
	shift
	mkdir -p -- "$release_dir/temporary"
	run_quiet "$aegis_forgejo_release_work_seconds" \
		env -u GIT_NO_REPLACE_OBJECTS -C "$cargo_folder" \
		"TMPDIR=$release_dir/temporary" \
		"CARGO_TARGET_DIR=$release_dir/target" \
		"CARGO_BUILD_BUILD_DIR=$release_dir/target" "$@"
}

set_crate_versions() {
	printf '[workspace]\nchangelog_update = false\n' \
		>"$release_dir/set-version.toml"
	run_cargo_tool "$1" release-plz set-version \
		--config "$release_dir/set-version.toml" "$2"
}

keep_history_since() {
	sed 1d "$release_dir/output" >"$release_dir/merges"
	run_quiet "$aegis_forgejo_release_work_seconds" \
		xargs -r -L 1 git -C "$tool_dir" replace --graft \
		<"$release_dir/merges"
	git -C "$tool_dir" for-each-ref --format='delete %(refname)' refs/tags |
		git -C "$tool_dir" update-ref --stdin
	printf '%s\n' "$1" >"$tool_dir/.git/shallow"
}

update_crate_versions() {
	last_version=
	run_release_files_in "$tool_dir" last-release-tag "$1"
	IFS=$(printf '\t') read -r last_tag last_commit <"$release_dir/output" ||
		return 0
	fetch_missing_files "$last_commit"
	run_release_files_in "$tool_dir" comparable-crates "$last_commit" "$1" \
		"$cargo_registry"
	IFS=$(printf '\t') read -r last_version compared_version compared_folder \
		compared_manifest <"$release_dir/output" || :
	if [ -z "$last_version" ]; then
		printf 'Not compared with %s: moved crates, a later commit that is not based on it or no crates of one version\n' \
			"$last_tag"
		return 0
	fi

	keep_history_since "$last_commit"
	last_dir=$release_dir/last
	check_out_privately "$last_dir" "$last_commit"
	[ "$last_version" = "$compared_version" ] ||
		set_crate_versions "$last_dir/$compared_folder" "$compared_version"
	fetch_missing_history "$last_commit" "$1"
	run_cargo_tool "$tool_dir/$compared_folder" release-plz update \
		--allow-dirty \
		--registry-manifest-path "$last_dir/$compared_folder/Cargo.toml"
	rm -rf -- "${last_dir:?}" "$release_dir/target"
}

refuse_prerelease_of_crates() {
	case $package_kind:$version in
		cargo:*-*)
			release_fail "no prereleases of crates: $version. Use a version of three numbers"
			;;
	esac
}

refuse_other_sources() {
	sources_folder=$1
	run_cargo_tool "$sources_folder" cargo metadata --no-deps --format-version 1
	mv -- "$release_dir/output" "$release_dir/metadata"
	set --
	while IFS=$(printf '\t') read -r package _; do
		set -- "$@" -p "[${package%"${package#?}"}]${package#?}"
	done <"$release_dir/packages"
	run_cargo_tool "$sources_folder" cargo tree --locked --all-features \
		--edges normal,build --target all --prefix depth --color never "$@"
	mv -- "$release_dir/output" "$release_dir/tree"
	run_release_files refuse-other-sources "$cargo_registry" \
		"$cargo_index_url" "$release_dir/metadata" "$release_dir/tree"
}

pack_crates_in() {
	crates_folder=$1
	shift
	git -C "$crates_folder" ls-files --error-unmatch Cargo.lock >/dev/null 2>&1 ||
		release_fail 'no Cargo.lock in the commit. Commit it, also when .gitignore names it'
	refuse_other_sources "$crates_folder"
	while IFS=$(printf '\t') read -r package _; do
		set -- "$@" -p "$package"
	done <"$release_dir/packages"
	run_cargo_tool "$crates_folder" cargo package --locked "$@"
	while IFS=$(printf '\t') read -r package _ <&7; do
		record_archive "$release_dir/target/package/$package-$version.crate"
	done 7<"$release_dir/packages"
}

pack_crates() {
	pack_dir=$release_dir/pack
	check_out_privately "$pack_dir" "$release_commit"
	pack_crates_in "$pack_dir/$release_folder"
}

publish_crate() {
	run_quiet "$aegis_forgejo_release_network_seconds" \
		env -i "PATH=$PATH" \
		python3 -I "$aegis_forgejo_library_dir/crate-publish.py" \
		"$cargo_index_url" "$cargo_index_url" "$1" <<EOF
Bearer $publish_token
EOF
}

read_worktree() {
	release_step='read the worktree'
	worktree=$(git rev-parse --show-toplevel) ||
		release_fail 'not in a Git worktree'
	refuse_shallow_clone
	head_commit=$(git rev-parse --verify 'HEAD^{commit}') ||
		release_fail 'no commit'
	git -C "$worktree" diff --quiet "$head_commit" -- ||
		release_fail 'uncommitted changes. Commit them first'
	default_ref=refs/heads/main
	git for-each-ref --format='%(objectname)%09%(refname)' refs/tags \
		>"$release_dir/origin-refs"
	cut -f 2 "$release_dir/origin-refs" >"$release_dir/tags"
}

apply_to_worktree() {
	release_step='change the worktree'
	git -C "$tool_dir" diff-tree -p --binary "$head_commit" "$1" \
		>"$release_dir/patch"
	run_quiet "$aegis_forgejo_release_work_seconds" \
		git -C "$worktree" apply --whitespace=nowarn "$release_dir/patch"
	printf 'Next version: %s. Changed files in %s:\n' "$version" "$worktree"
	git -C "$tool_dir" diff-tree -r --name-only "$head_commit" "$1"
	printf 'Commit them as the last commit of the branch: chore(release): %s\n' \
		"$version"
}

read_raised_packages() {
	git -C "$tool_dir" add --all
	tool_tree=$(git -C "$tool_dir" write-tree) ||
		release_fail 'cannot read the files of the version tool'
	run_release_files_in "$tool_dir" raised-version "$head_commit" "$npm_url" \
		"$cargo_registry" "$npm_scope" "$tool_tree"
	take_packages
	refuse_prerelease_of_crates
}

cmd_next_version() {
	enter_target_dir
	start_release_command
	check_release_settings
	make_release_folder
	read_worktree
	read_packages "$head_commit"
	[ "$package_kind" = cargo ] || release_fail \
		'the packages are npm packages. Use the version tool of the repository, such as bun run release'
	require_version_tool

	release_step='run the version tool'
	tool_dir=$release_dir/tool
	check_out_privately "$tool_dir" "$head_commit"
	if origin_url=$(git remote get-url origin 2>/dev/null); then
		git -C "$tool_dir" config remote.origin.url "$origin_url"
	fi
	if [ -n "$next_version_arg" ]; then
		set_crate_versions "$tool_dir/$current_folder" "$next_version_arg"
		read_raised_packages
	fi
	update_crate_versions "$head_commit"
	read_raised_packages

	release_step='pack'
	pack_crates_in "$tool_dir/$release_folder" --allow-dirty
	apply_to_worktree "$tool_tree"
}
