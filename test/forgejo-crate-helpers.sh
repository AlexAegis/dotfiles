# shellcheck shell=sh
# shellcheck disable=SC2034

: "${host:=}" "${host_root:=}" "${http_port:=}" "${repository:=}"
: "${author:=}" "${release_user:?}" "${command_output:?}"

for crate_tool in cargo cargo-semver-checks jq release-plz; do
	command -v "$crate_tool" >/dev/null 2>&1 && continue
	if [ -n "${CI:-}" ]; then
		printf 'FAIL: %s missing (required in CI)\n' "$crate_tool"
		exit 1
	fi
	printf 'skipped: no %s\n' "$crate_tool"
	exit 0
done

log_in_cargo() {
	crate_index=sparse+http://localhost:$http_port/api/packages/packages/cargo/
	as_user "$host_root/usr/local/bin/aegis-forgejo-client" login \
		<"$(release_file read)" >/dev/null 2>&1 || exit 1
}

write_crate() {
	crate_folder=$workspace/crates/$1
	mkdir -p "$crate_folder/src" || exit 1
	cat >"$crate_folder/Cargo.toml" <<EOF || exit 1
[package]
name = "$1"
version.workspace = true
edition.workspace = true
publish.workspace = true
EOF
	printf '%s\n' "$2" >"$crate_folder/src/lib.rs"
}

add_function() {
	printf '\npub fn %s() -> u8 {\n\t%s\n}\n' "$2" "$3" \
		>>"$workspace/crates/$1/src/lib.rs"
}

lock_crates() {
	run_in_dir "$workspace" as_user cargo generate-lockfile --quiet --offline ||
		exit 1
}

write_registry_config() {
	mkdir -p "$1/.cargo" || exit 1
	printf '[registries.private]\nindex = "%s"\n%s\n' "$crate_index" \
		'credential-provider = "cargo:token"' >"$1/.cargo/config.toml"
}

make_crate_repository() {
	start_repository "$1"
	base_crate=$1_base
	user_crate=$1_user
	workspace=$author${2:+/$2}
	mkdir -p "$workspace" || exit 1
	cat >"$workspace/Cargo.toml" <<EOF || exit 1
[workspace]
resolver = "3"
members = ["crates/*"]

[workspace.package]
version = "0.1.0"
edition = "2024"
publish = ["private"]

[workspace.dependencies]
$base_crate = { path = "crates/$base_crate", version = "0.1.0", registry = "private" }
EOF
	printf '[workspace]\ngit_tag_name = "v{{ version }}"\n' \
		>"$workspace/release-plz.toml"
	printf 'target/\n' >"$author/.gitignore"
	write_registry_config "$workspace"
	write_crate "$base_crate" ''
	add_function "$base_crate" one 1
	write_crate "$user_crate" ''
	printf '\n[dependencies]\n%s.workspace = true\n' "$base_crate" \
		>>"$workspace/crates/$user_crate/Cargo.toml"
	add_function "$user_crate" two "$base_crate::one() + 1"
	lock_crates
	push_change 'feat: start'
	release_commit=$(git_author rev-parse HEAD) || exit 1
	clone_repository
}

set_version_by_hand() {
	sed -i "s/\"$1\"/\"$2\"/" "$workspace/Cargo.toml" \
		"$workspace/Cargo.lock" || exit 1
}

fetch_release_tags() {
	git_author fetch -q "$host/origins/octo/$repository.git" \
		'refs/tags/*:refs/tags/*' || exit 1
}

next_version() {
	fetch_release_tags
	run_in_dir "$workspace" as_user \
		"$host_root/usr/local/bin/aegis-forgejo-client" next-version "$@"
}

push_crate_release() {
	next_version "$@" >"$command_output" 2>&1 || {
		sed 's/^/    /' "$command_output"
		exit 1
	}
	push_change 'chore(release): next version'
	release_commit=$(git_author rev-parse HEAD) || exit 1
}

crate_index_path() {
	case $1 in
		?) printf '1/%s\n' "$1" ;;
		??) printf '2/%s\n' "$1" ;;
		???) printf '3/%s/%s\n' "${1%??}" "$1" ;;
		*) printf '%s\n' "$1" | sed -E 's#^(..)(..)#\1/\2/\1\2#' ;;
	esac
}

published_crates() {
	for published_crate; do
		api_status read GET \
			"packages/packages/cargo/$(crate_index_path "$published_crate")" \
			>/dev/null
		printf '%s %s\n' "$published_crate" \
			"$(jq -r '.vers? // empty' "$host/api-answer" | paste -sd ,)"
	done | paste -sd ' '
}

crate_checksum() {
	api_status read GET \
		"packages/packages/cargo/$(crate_index_path "$1")" >/dev/null
	jq -r --arg version "$2" 'select(.vers == $version) | .cksum' \
		"$host/api-answer"
}

download_crate() {
	api_status read GET \
		"packages/packages/cargo/api/v1/crates/$1/$2/download" >/dev/null
	cp -- "$host/api-answer" "$host/$1-$2.crate"
}

crate_url() {
	printf 'v1/packages/packages/cargo/%s/%s\n' "$1" "$2"
}

expect_crate_release() {
	expect "$1: crates in the registry" test \
		"$(published_crates "$base_crate" "$user_crate")" = \
		"$base_crate $2 $user_crate $2"
	expect "$1: tagged" test "$(origin_tags)" = "$3"
	expect "$1: temporary files removed" no_release_files
}

expect_refused_crates() {
	crates_before=$(published_crates "$base_crate" "$user_crate")
	tags_before=$(origin_tags)
	expect_status 1 "$1 is refused" release
	expect "$1: reason" output_has "$2"
	expect "$1: nothing uploaded" test \
		"$(published_crates "$base_crate" "$user_crate")" = "$crates_before"
	expect "$1: no tag" test "$(origin_tags)" = "$tags_before"
	expect "$1: temporary files removed" no_release_files
}
