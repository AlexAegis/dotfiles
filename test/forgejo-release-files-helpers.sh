# shellcheck shell=sh
# shellcheck disable=SC2034

: "${scratch:?}" "${forgejo_resources:?}"

npm_url=http://localhost:3300/api/packages/packages/npm/
project=$scratch/project

release_files() {
	run_in_dir "$project" python3 -I "$forgejo_resources/release-files.py" "$@"
}

start_project() {
	rm -rf -- "${project:?}"
	mkdir -p "$project" || exit 1
	run_isolated_git -C "$project" init -q -b main || exit 1
}

write_manifest() {
	mkdir -p "$(dirname -- "$project/$1")" || exit 1
	cat >"$project/$1"
}

commit_project() {
	run_isolated_git -C "$project" add --all || exit 1
	run_isolated_git -C "$project" commit -q -m change || exit 1
	project_commit=$(run_isolated_git -C "$project" rev-parse HEAD) || exit 1
}

write_workspace() {
	write_manifest "${1}Cargo.toml" <<EOF
[workspace]
members = ["crates/*"]

[workspace.package]
version = "$2"
publish = ["private"]
EOF
}

write_member() {
	write_manifest "$1/Cargo.toml" <<EOF
[package]
name = "${1##*/}"
version.workspace = true
publish = { workspace = true }
EOF
}
