# shellcheck shell=sh

: "${aegis_forgejo_release_work_seconds:?}"
: "${default_ref:=}" "${package_kind:=}" "${release_commit:=}"
: "${release_dir:=}" "${release_step:=}" "${version:=}"
: "${last_version:=}" "${compared_manifest:=}"

require_commands() {
	for required_command; do
		command -v "$required_command" >/dev/null 2>&1 ||
			release_fail "missing command: $required_command"
	done
}

require_version_tool() {
	case $package_kind in
		npm) require_commands bun ;;
		cargo) require_commands cargo release-plz cargo-semver-checks ;;
	esac
}

refuse_shallow_clone() {
	[ "$(git rev-parse --is-shallow-repository)" = false ] || release_fail \
		'the clone lacks a part of its history. Run git fetch --unshallow'
}

fetch_missing_objects() {
	[ -s "$release_dir/missing" ] || return 0
	fetch_from_origin -c fetch.negotiationAlgorithm=noop fetch \
		--filter=blob:none <"$release_dir/missing"
}

fetch_missing_files() {
	git ls-tree -r --full-tree "$1" |
		awk '$2 == "blob" { print $3 }' |
		GIT_NO_LAZY_FETCH=1 git cat-file --batch-check |
		awk '$2 == "missing" { print $1 }' >"$release_dir/missing"
	fetch_missing_objects
}

fetch_missing_history() {
	GIT_NO_LAZY_FETCH=1 git rev-list --objects --missing=print "$1..$2" |
		sed -n 's/^?//p' >"$release_dir/missing"
	fetch_missing_objects
}

make_private_repository() {
	git init --quiet --template= \
		"--object-format=$(git rev-parse --show-object-format)" "$1"
	git rev-parse --path-format=absolute --git-path objects \
		>"$1/.git/objects/info/alternates"
	awk -F '\t' '
		NR == FNR { tags[$1] = 1; next }
		$2 in tags { print "create " $2 " " $1 }
	' "$release_dir/tags" "$release_dir/origin-refs" |
		git -C "$1" update-ref --stdin ||
		release_fail 'cannot copy the tags'
}

check_out_privately() {
	fetch_missing_files "$2"
	make_private_repository "$1"
	run_quiet "$aegis_forgejo_release_work_seconds" \
		git -C "$1" checkout --quiet -B "${default_ref#refs/heads/}" "$2"
}

run_npm_version_tool() {
	run_quiet "$aegis_forgejo_release_work_seconds" env -C "$tool_dir" \
		bun install --frozen-lockfile --ignore-scripts
	run_quiet "$aegis_forgejo_release_work_seconds" env -C "$tool_dir" \
		bun run release
}

check_selected_version() {
	release_step='compare with the version tool'
	commit_with_parents=$(git rev-list --parents --max-count=1 \
		"$release_commit") || release_fail "cannot read commit $release_commit"
	parent_commits=${commit_with_parents#"$release_commit"}
	[ -n "$parent_commits" ] || return 0
	parent_commits=${parent_commits# }
	parent_commit=${parent_commits%% *}
	tool_dir=$release_dir/tool
	check_out_privately "$tool_dir" "$parent_commit"
	set --
	while IFS=$(printf '\t') read -r _ manifest; do
		set -- "$@" "$manifest"
	done <"$release_dir/packages"
	case $package_kind in
		npm)
			run_release_files highest-version npm "$tool_dir" "$@"
			[ -s "$release_dir/output" ] || return 0
			run_npm_version_tool
			;;
		cargo)
			update_crate_versions "$parent_commit"
			[ -n "$last_version" ] || return 0
			set -- "$compared_manifest"
			;;
	esac
	run_release_files highest-version "$package_kind" "$tool_dir" "$@"
	run_release_files refuse-lower "$version" "$(cat "$release_dir/output")"
	rm -rf -- "${tool_dir:?}"
}
