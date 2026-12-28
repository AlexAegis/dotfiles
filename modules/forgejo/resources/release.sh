# shellcheck shell=sh
# shellcheck source-path=SCRIPTDIR

: "${aegis_forgejo_library_dir:?}" "${aegis_forgejo_release_publish_dir:?}"
: "${aegis_forgejo_instance_file:?}" "${aegis_forgejo_instance_local_file:?}"
: "${aegis_forgejo_release_lock_wait_seconds:?}"
: "${aegis_forgejo_release_network_seconds:?}"
: "${aegis_forgejo_release_work_seconds:?}"
: "${instance_url:=}" "${package_owner:=}" "${npm_scope:=}" "${npm_url:=}"
: "${cargo_registry:=}" "${cargo_env:=}" "${cargo_index_url:=}"
: "${loaded_url:=}" "${loaded_index:=}" "${aegis_forgejo_newline:?}"
: "${release_after_merge:=0}"

publish_token_file=$aegis_forgejo_release_publish_dir/token

# shellcheck source=release-runner.sh
. "$aegis_forgejo_library_dir/release-runner.sh"
# shellcheck source=release-version.sh
. "$aegis_forgejo_library_dir/release-version.sh"
# shellcheck source=release-crates.sh
. "$aegis_forgejo_library_dir/release-crates.sh"

is_release_user() {
	release_user=$(aegis_forgejo_instance_value RELEASE_USER)
	[ "$(id -un)" = "$release_user" ]
}

check_release_settings() {
	for setting in "PACKAGE_OWNER=$package_owner" "NPM_SCOPE=$npm_scope"; do
		[ -n "${setting#*=}" ] || release_fail \
			"$aegis_forgejo_instance_local_file: ${setting%%=*} is not set"
	done
	if ! validate_env_file || ! load_env_for_cargo "$cargo_env"; then
		release_fail 'no settings of the registry'
	fi
	if [ "$loaded_url" != "$instance_url" ] || {
		[ -n "$cargo_registry" ] && [ "$loaded_index" != "$cargo_index_url" ]
	}; then
		release_fail 'environment file is outdated: run aegis-forgejo-client apply'
	fi
}

reach_instance_without_proxy() {
	instance_host=$(aegis_forgejo_instance_host)
	[ "${NO_PROXY:-}" = '*' ] || NO_PROXY=${NO_PROXY:+$NO_PROXY,}$instance_host
	[ "${no_proxy:-}" = '*' ] || no_proxy=${no_proxy:+$no_proxy,}$instance_host
	export NO_PROXY no_proxy
}

read_publish_token() {
	[ -f "$publish_token_file" ] && [ -r "$publish_token_file" ] ||
		release_fail \
			"cannot read $publish_token_file: aegis-forgejo setup makes it"
	unset publish_token
	IFS= read -r publish_token <"$publish_token_file" ||
		[ -n "${publish_token:-}" ] || release_fail 'cannot read the token'
	aegis_forgejo_valid_token "$publish_token" ||
		release_fail "invalid token format: $publish_token_file"
}

take_release_lock() {
	release_step='wait for another release'
	release_lock_file=$git_common_dir/aegis-forgejo-release.lock
	(: >>"$release_lock_file") 2>/dev/null ||
		release_fail "cannot write $release_lock_file"
	exec 9<>"$release_lock_file"
	if ! flock -n 9; then
		IFS= read -r lock_holder <"$release_lock_file" || lock_holder='unknown'
		printf 'Waiting for another release: %s\n' "$lock_holder"
		release_step_runs=1
		flock -w "$aegis_forgejo_release_lock_wait_seconds" 9 &
		wait_for_release_step || release_fail \
			"no lock after ${aegis_forgejo_release_lock_wait_seconds}s: $release_lock_file, held by $lock_holder"
	fi
	printf 'process %s since %s\n' "$$" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
		>"$release_lock_file"
}

fetch_from_origin() {
	run_quiet "$aegis_forgejo_release_network_seconds" \
		git "$@" --quiet --no-tags --no-write-fetch-head --no-auto-maintenance \
		--no-recurse-submodules --stdin origin
}

read_origin() {
	release_step='fetch from origin'
	refuse_shallow_clone
	run_quiet "$aegis_forgejo_release_network_seconds" \
		git ls-remote --symref origin HEAD 'refs/tags/*'
	mv -- "$release_dir/output" "$release_dir/origin-refs"
	default_ref=$(awk -F '\t' \
		'$2 == "HEAD" && sub(/^ref: /, "", $1) { print $1 }' \
		"$release_dir/origin-refs")
	default_commit=$(awk -F '\t' '$2 == "HEAD" && $1 !~ /^ref: / { print $1 }' \
		"$release_dir/origin-refs")
	[ -n "$default_ref" ] && [ -n "$default_commit" ] ||
		release_fail 'origin has no default branch'
	awk -F '\t' '$2 ~ /^refs\/tags\// && $2 !~ /\^\{\}$/ { print $2 }' \
		"$release_dir/origin-refs" >"$release_dir/tags"
	{
		printf '%s\n' "$default_ref"
		cat "$release_dir/tags"
	} >"$release_dir/fetched-refs"
	fetch_from_origin fetch <"$release_dir/fetched-refs"
}

take_packages() {
	IFS=$(printf '\t') read -r package_kind version release_commit \
		current_folder release_folder <"$release_dir/output"
	sed 1d "$release_dir/output" >"$release_dir/packages"
	case $package_kind in
		npm) registry_url=$npm_url ;;
		cargo) registry_url=$cargo_index_url ;;
	esac
}

read_packages() {
	release_step='read the packages'
	run_release_files release "$1" "$npm_url" "$cargo_registry" "$npm_scope"
	[ -s "$release_dir/output" ] || release_fail \
		"no npm package for $npm_url and no crate for the registry '$cargo_registry' in commit $1"
	take_packages
}

read_release() {
	read_packages "$default_commit"
	tag=v$version
	tagged_commit=$(awk -F '\t' -v ref="refs/tags/$tag" '
		$2 == ref { found = $1 }
		$2 == ref "^{}" { found = $1; exit }
		END { print found }
	' "$release_dir/origin-refs")
}

read_registry_state() {
	run_release_files registry-state --token-file "$publish_token_file" \
		"--hash=$2" "$package_kind" "$registry_url" "$1" "$version"
	registry_state=$(cat "$release_dir/output")
	[ "$registry_state" != different ] || release_fail \
		"the registry has other bytes for $1 $version. Release the next version"
}

is_released() {
	release_step='read the registry'
	while IFS=$(printf '\t') read -r package _ <&7; do
		read_registry_state "$package" ''
		[ "$registry_state" = published ] || return 1
	done 7<"$release_dir/packages"
	[ -n "$tagged_commit" ]
}

released_packages() {
	cut -f 1 "$release_dir/packages" | paste -sd ' '
}

print_released() {
	later_commits=$(git rev-list --count "$tagged_commit..$default_commit")
	printf '%s is already released: %s (%s on %s, %s later commits on %s)\n' \
		"$version" "$(released_packages)" "$tag" "$tagged_commit" "$later_commits" \
		"${default_ref#refs/heads/}"
}

refuse_used_tag() {
	release_step='check the tag'
	[ -n "$tagged_commit" ] || return 0
	[ "$tagged_commit" = "$release_commit" ] ||
		release_fail "$tag is on another commit: $tagged_commit, not $release_commit"
	release_fail "$tag exists, but the registry does not have $package $version. Release the next version"
}

github_repository() {
	case $1 in
		*"$aegis_forgejo_newline"*) return 0 ;;
	esac
	printf '%s\n' "$1" | sed -nE \
		-e 's#/$##' -e 's#\.git$##' \
		-e 's#^(https://([^/@]*@)?github\.com/|(ssh://)?git@github\.com[:/])([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)$#\4#p'
}

check_repository() {
	release_step='check the repository'
	require_commands aegis-full-check gh
	require_version_tool
	[ "$package_kind" != npm ] || require_commands npm
	origin_url=$(git remote get-url origin) || release_fail 'no origin'
	push_urls=$(git remote get-url --push --all origin) ||
		release_fail 'no origin'
	repository=$(github_repository "$origin_url")
	[ -n "$repository" ] || release_fail 'origin is not a GitHub repository'
	[ "$(github_repository "$push_urls")" = "$repository" ] ||
		release_fail 'origin pushes to another repository'
	run_quiet "$aegis_forgejo_release_network_seconds" \
		gh api --hostname github.com "repos/$repository" --jq .private
	[ "$(cat "$release_dir/output")" = true ] ||
		release_fail "not a private repository: $repository"
	workflows=$(git ls-tree --full-tree "$release_commit" .github/workflows) ||
		release_fail "cannot read commit $release_commit"
	[ -z "$workflows" ] || release_fail \
		"the release commit has .github/workflows, which $tag could start"
}

run_full_check() {
	release_step='full check'
	fetch_missing_files "$release_commit"
	run_shown "$aegis_forgejo_release_work_seconds" \
		aegis-full-check commit "$release_commit" ||
		release_fail "aegis-full-check commit $release_commit: status $step_status"
}

record_archive() {
	run_release_files packed-hash "$package_kind" "$1" "$package" "$version"
	printf '%s\t%s\t%s\n' "$package" "$(cat "$release_dir/output")" "$1" \
		>>"$release_dir/archives"
}

pack_npm_packages() {
	pack_dir=$release_dir/pack
	mkdir -- "$pack_dir" "$pack_dir/tree" ||
		release_fail "cannot make $pack_dir"
	make_private_repository "$release_dir/git"
	run_quiet "$aegis_forgejo_release_work_seconds" \
		env -C "$pack_dir/tree" git "--git-dir=$release_dir/git/.git" \
		--work-tree=. read-tree --reset -u "$release_commit"
	run_quiet "$aegis_forgejo_release_work_seconds" \
		env -C "$pack_dir/tree" "GIT_CEILING_DIRECTORIES=$release_dir" \
		bun install --frozen-lockfile --ignore-scripts
	while IFS=$(printf '\t') read -r package manifest <&7; do
		archive_dir=$pack_dir/archives/$package
		mkdir -p -- "$archive_dir"
		run_quiet "$aegis_forgejo_release_work_seconds" \
			env -C "$pack_dir/tree/$(dirname -- "$manifest")" \
			"GIT_CEILING_DIRECTORIES=$release_dir" \
			bun pm pack --destination "$archive_dir"
		record_archive "$(find "$archive_dir" -type f -name '*.tgz')"
	done 7<"$release_dir/packages"
}

pack_packages() {
	release_step='pack'
	: >"$release_dir/archives"
	case $package_kind in
		npm) pack_npm_packages ;;
		cargo) pack_crates ;;
	esac
}

publish_npm_package() {
	upload_dir=$release_dir/upload
	mkdir -p -- "$upload_dir"
	printf '{}\n' >"$upload_dir/package.json"
	auth_key=$(npm_auth_key "$instance_url")
	run_quiet "$aegis_forgejo_release_network_seconds" \
		env -i -C "$upload_dir" "PATH=$PATH" "HOME=$upload_dir" \
		"TMPDIR=$upload_dir" npm_config_userconfig=/dev/fd/3 \
		"npm_config_globalconfig=$upload_dir/global-npmrc" \
		"npm_config_cache=$upload_dir/cache" npm_config_fetch_retries=0 \
		npm_config_update_notifier=false npm_config_logs_max=0 \
		npm publish "$1" --ignore-scripts "--tag=$dist_tag" \
		"--$npm_scope:registry=$npm_url" "--registry=$npm_url" 3<<EOF
$auth_key=$publish_token
EOF
}

upload_packages() {
	release_step='upload'
	: >"$release_dir/absent"
	while IFS=$(printf '\t') read -r package package_hash archive <&7; do
		read_registry_state "$package" "$package_hash"
		[ "$registry_state" = published ] ||
			printf '%s\t%s\t%s\n' "$package" "$package_hash" "$archive" \
				>>"$release_dir/absent"
	done 7<"$release_dir/archives"

	while IFS=$(printf '\t') read -r package package_hash archive <&7; do
		case $package_kind in
			npm) publish_npm_package "$archive" ;;
			cargo) publish_crate "$archive" ;;
		esac
		read_registry_state "$package" "$package_hash"
		[ "$registry_state" = published ] ||
			release_fail "the registry does not have $package $version"
	done 7<"$release_dir/absent"
}

push_tag() {
	release_step='push the tag'
	tag_dir=$release_dir/tag
	make_private_repository "$tag_dir"
	for tag_setting in user.name user.email; do
		if tag_setting_value=$(git config --get "$tag_setting"); then
			git -C "$tag_dir" config "$tag_setting" "$tag_setting_value"
		fi
	done
	copy_nonlocal_signing_config "$tag_dir" ||
		release_fail 'cannot read signing configuration'
	run_quiet "$aegis_forgejo_release_network_seconds" \
		git -C "$tag_dir" tag -a -m "Release $version" "$tag" \
		"$release_commit"
	tag_object=$(git -C "$tag_dir" rev-parse "refs/tags/$tag")
	run_quiet "$aegis_forgejo_release_network_seconds" \
		env "GIT_ALTERNATE_OBJECT_DIRECTORIES=$tag_dir/.git/objects" \
		git push --quiet --no-follow-tags origin "$tag_object:refs/tags/$tag"
}

disable_hooks() {
	export GIT_CONFIG_KEY_0=core.hooksPath GIT_CONFIG_VALUE_0=/dev/null
	setting_count=1
	hook_commands=$(git config --name-only --get-regexp '^hook\..*\.command$' ||
		true)
	while IFS= read -r hook_command; do
		[ -n "$hook_command" ] || continue
		export "GIT_CONFIG_KEY_$setting_count=${hook_command%.command}.enabled" \
			"GIT_CONFIG_VALUE_$setting_count=false"
		setting_count=$((setting_count + 1))
	done <<EOF
$hook_commands
EOF
	export "GIT_CONFIG_COUNT=$setting_count"
}

start_release_command() {
	exec </dev/null
	for git_variable in $(git rev-parse --local-env-vars); do
		unset "$git_variable"
	done
	load_client_settings || exit 1
	trap finish_release EXIT
	trap stop_release HUP INT TERM
	umask 022
	export GIT_TERMINAL_PROMPT=0 GIT_ASKPASS=false SSH_ASKPASS_REQUIRE=never \
		GIT_NO_REPLACE_OBJECTS=1
	disable_hooks
}

cmd_release() {
	[ "$release_after_merge" -eq 0 ] || [ -e "$aegis_forgejo_instance_file" ] ||
		return 0
	aegis_forgejo_load_instance_keys RELEASE_USER || exit 1
	if ! is_release_user; then
		[ "$release_after_merge" -eq 0 ] || return 0
		[ -n "$release_user" ] || client_fail \
			"$aegis_forgejo_instance_local_file: RELEASE_USER is not set"
		client_fail "only $release_user releases packages on this machine"
	fi
	enter_target_dir
	start_release_command
	if [ "$release_after_merge" -eq 1 ]; then
		[ "$(git rev-parse --path-format=absolute --git-dir)" = \
			"$(git rev-parse --path-format=absolute --git-common-dir)" ] ||
			return 0
	fi
	git_common_dir=$(git rev-parse --path-format=absolute --git-common-dir) ||
		release_fail 'not in a Git repository'
	check_release_settings
	reach_instance_without_proxy
	read_publish_token
	take_release_lock
	make_release_folder
	read_origin
	read_release
	if is_released; then
		print_released
		return 0
	fi
	refuse_prerelease_of_crates
	refuse_used_tag
	check_repository
	check_selected_version
	run_full_check
	pack_packages
	case $package_kind:$version in
		cargo:*) dist_tag= ;;
		npm:*-*) dist_tag=next ;;
		npm:*) dist_tag=latest ;;
	esac
	upload_packages
	push_tag
	printf 'Released %s: %s%s\n' "$version" "$(released_packages)" \
		"${dist_tag:+ ($dist_tag)}"
}
