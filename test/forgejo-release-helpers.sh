# shellcheck shell=sh
# shellcheck disable=SC2034

: "${repo_root:?}" "${scratch:?}" "${stub_secret:?}" "${command_output:?}"
: "${host:=}" "${host_root:=}" "${host_bin:=}" "${host_log:=}"

for release_tool in bun npm; do
	command -v "$release_tool" >/dev/null 2>&1 && continue
	if [ -n "${CI:-}" ]; then
		printf 'FAIL: %s missing (required in CI)\n' "$release_tool"
		exit 1
	fi
	printf 'skipped: no %s\n' "$release_tool"
	exit 0
done

publish_token=$stub_secret-publish-token
release_user=$(id -un)
registry_pids=

stop_registries() {
	for registry_pid in $registry_pids; do
		kill "$registry_pid" 2>/dev/null || true
		wait "$registry_pid" 2>/dev/null || true
	done
	registry_pids=
}
trap 'trap "" HUP INT TERM; stop_registries; rm -rf -- "${scratch:?}"' EXIT

start_registry() {
	start_registry_at "$1" 0
}

start_registry_at() {
	registry=$host/$1
	mkdir -p "$registry" || exit 1
	mkfifo "$registry/port" || exit 1
	env --default-signal=TERM python3 -I \
		"$repo_root/test/forgejo-registry-stub.py" "$registry" \
		"$token_file" "$2" >"$registry/port" &
	registry_pids="$registry_pids $!"
	registry_port=
	IFS= read -r registry_port <"$registry/port" || exit 1
}

write_release_stubs() {
	write_stub "$host_bin/gh" <<'EOF'
[ "$1 $2 $3 $5 $6" = 'api --hostname github.com --jq .private' ] || exit 2
if (: </dev/tty) 2>/dev/null || IFS= read -r answer; then
	printf 'gh has a terminal or input\n' >>"$stub_host/commands.log"
fi
if [ -p "$stub_host/stubs/gh-blocks" ]; then
	cat "$stub_host/stubs/gh-blocks"
fi
stub_value "private-${4##*/}" true
exit "$(stub_value gh-status 0)"
EOF
	write_stub "$host_bin/sudo" <<'EOF'
exit 1
EOF
	write_stub "$host_bin/aegis-full-check" <<'EOF'
[ "$#" -eq 2 ] && [ "$1" = commit ] || exit 2
git cat-file -e "$2^{commit}" || exit 1
env >"$stub_host/check-environment"
if [ -f "$stub_host/stubs/check-script" ]; then
	. "$stub_host/stubs/check-script"
fi
exit "$(stub_value check-status 0)"
EOF
	write_stub "$host_bin/git-ssh" <<'EOF'
for ssh_command in "$@"; do :; done
[ "$(grep -c '^git-ssh ' "$stub_host/commands.log")" -ne \
	"$(stub_value failing-connection 0)" ] || exit 1
if [ -f "$stub_host/stubs/leaves-process" ]; then
	setsid sleep 300 </dev/null >/dev/null 2>&1 &
	printf '%s\n' "$!" >>"$stub_host/left-by-connections"
fi
cd "$stub_host/origins" || exit 1
case $ssh_command in
	git-upload-pack*) [ "$(stub_value fetch-status 0)" -eq 0 ] || exit 1 ;;
	git-receive-pack*) [ "$(stub_value push-status 0)" -eq 0 ] || exit 1 ;;
	*) exit 2 ;;
esac
exec env GIT_CONFIG_GLOBAL=/dev/null sh -c "$ssh_command"
EOF
}

make_release_user() {
	user_home=$host/home
	user_xdg=$host/xdg
	user_npmrc=$user_xdg/node/npmrc
	token_file=$host_root/var/lib/aegis-forgejo/release-publish/token
	mkdir -p "$user_home" "$user_xdg" "$host/tmp" "$host/origins/octo" \
		"$host/author" "$host/clones" || exit 1
	printf '[user]\n\tname = test\n\temail = test@example.invalid\n' \
		>"$host/gitconfig" || exit 1
	write_release_stubs
	write_user_launcher
}

write_publish_token() {
	mkdir -p "$(dirname "$token_file")" || exit 1
	(umask 077 && printf '%s\n' "$1" >"$token_file") || exit 1
}

apply_client_settings() {
	npm_url=http://localhost:$1/api/packages/packages/npm/
	as_user env "NODE_COMPILE_CACHE=$host/cache/node" \
		"$host_root/usr/local/bin/aegis-forgejo-client" apply \
		>/dev/null || exit 1
	: >"$host_log"
}

make_release_host() {
	make_host "$1"
	make_release_user
	write_publish_token "$publish_token"
	start_registry registry
	write_instance_env "INSTANCE_URL=http://localhost:$registry_port" \
		"HTTP_PORT=$registry_port" PACKAGE_OWNER=packages \
		"RELEASE_USER=$release_user" CARGO_REGISTRY=my-priv NPM_SCOPE=@priv
	apply_client_settings "$registry_port"
}

write_user_launcher() {
	cat >"$host/as-user" <<EOF || exit 1
#!/bin/sh
exec env --default-signal=HUP,INT,TERM "PATH=$host_bin:\$PATH" "HOME=$user_home" \\
	"XDG_CONFIG_HOME=$user_xdg" "XDG_CACHE_HOME=$host/cache" \\
	"BUN_INSTALL_CACHE_DIR=$host/cache/bun" "TMPDIR=$host/tmp" \\
	"NPM_CONFIG_USERCONFIG=$user_npmrc" "NPM_CONFIG_CACHE=$host/cache/npm" \\
	"CARGO_HOME=$host/cache/cargo" CARGO_TERM_COLOR=never \\
	"RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}" \\
	"GIT_CONFIG_GLOBAL=$host/gitconfig" GIT_CONFIG_NOSYSTEM=1 \\
	"GIT_SSH_COMMAND=$host_bin/git-ssh" GIT_SSH_VARIANT=ssh \\
	"AEGIS_FORGEJO_TEST_ROOT=$host_root" "\$@"
EOF
	chmod +x "$host/as-user" || exit 1
}

as_user() {
	"$host/as-user" "$@"
}

run_release_in() {
	release_folder=$1
	shift
	run_in_dir "$release_folder" as_user "$@" \
		"$host_root/usr/local/bin/aegis-forgejo-client" release
}

release() {
	run_release_in "$host/clones/$repository"
}

git_author() {
	run_isolated_git -C "$host/author/$repository" "$@"
}

git_clone() {
	run_isolated_git -C "$host/clones/$repository" "$@"
}

git_origin() {
	run_isolated_git -C "$host/origins/octo/$repository.git" "$@"
}

write_version_tool() {
	cat >"$1" <<'EOF' || exit 1
set -eu
last_tag=$(git describe --tags --abbrev=0 --match 'v*' 2>/dev/null || true)
changes=$(git log --format=%s ${last_tag:+"$last_tag.."})
level=patch
case $changes in *feat:*) level=minor ;; esac
case $changes in *'!:'*) level=major ;; esac
current=$(sed -n 's/^\t"version": "\(.*\)",$/\1/p' package.json)
next=${1:-$(printf '%s\n' "$current" | awk -F. -v level="$level" '
	level == "major" { print $1 + 1 ".0.0" }
	level == "minor" { print $1 "." $2 + 1 ".0" }
	level == "patch" { print $1 "." $2 "." $3 + 1 }')}
for manifest in package.json packages/*/package.json; do
	sed "s/^\t\"version\": .*/\t\"version\": \"$next\",/" "$manifest" >"$manifest.new"
	mv -- "$manifest.new" "$manifest"
done
bun install --lockfile-only >/dev/null 2>&1
EOF
}

write_package() {
	package_folder=$host/author/$repository/packages/$1
	mkdir -p "$package_folder" || exit 1
	cat >"$package_folder/package.json" <<EOF || exit 1
{
	"name": "@priv/$1",
	"version": "$2",
	"files": ["index.js", "built.js"],
	"scripts": { "prepack": "sh ../../scripts/build.sh" },
	"publishConfig": { "registry": "$npm_url" }
}
EOF
	printf 'export const name = "%s";\n' "$1" >"$package_folder/index.js"
}

start_repository() {
	repository=$1
	author=$host/author/$repository
	clone=$host/clones/$repository
	mkdir -p "$author" || exit 1
	run_isolated_git init -q --bare -b main \
		"$host/origins/octo/$repository.git" || exit 1
	git_author init -q -b main || exit 1
	git_author remote add origin "$host/origins/octo/$repository.git" || exit 1
}

clone_repository() {
	run_isolated_git clone -q "$host/origins/octo/$repository.git" "$clone" ||
		exit 1
	git_clone remote set-url origin "git@github.com:octo/$repository.git" ||
		exit 1
}

make_repository() {
	start_repository "$1"
	mkdir -p "$author/scripts" || exit 1
	cat >"$author/package.json" <<EOF || exit 1
{
	"name": "$repository-workspace",
	"private": true,
	"version": "1.0.0",
	"workspaces": ["packages/*"],
	"scripts": {
		"prepare": "git config core.hooksPath .githooks",
		"release": "sh scripts/next-version.sh"
	}
}
EOF
	write_version_tool "$author/scripts/next-version.sh"
	printf 'cp index.js built.js\n' >"$author/scripts/build.sh"
	printf 'node_modules/\nbuilt.js\n' >"$author/.gitignore"
	write_package "$repository" 1.0.0
	run_in_dir "$author" as_user bun install --lockfile-only \
		>/dev/null 2>&1 || exit 1
	push_change 'feat: start'
	clone_repository
}

push_change() {
	git_author add -A || exit 1
	git_author commit -q --allow-empty -m "$1" || exit 1
	git_author push -q origin main || exit 1
}

select_version() {
	git_author fetch -q --tags origin || exit 1
	run_in_dir "$host/author/$repository" as_user \
		sh scripts/next-version.sh "$1" || exit 1
}

push_release() {
	push_release_as ''
}

push_release_as() {
	select_version "$1"
	push_change 'chore(release): next version'
	release_commit=$(git_author rev-parse HEAD) || exit 1
}

tag_release() {
	git_author tag -a -m "$1" "$1" || exit 1
	git_author push -q origin "$1" || exit 1
}

uploads() {
	grep "^@priv/${1:-$repository} " "$host/registry/uploads" 2>/dev/null |
		cut -d ' ' -f 2,3 | paste -sd ,
}

origin_tags() {
	git_origin for-each-ref --format='%(refname:short) %(*objectname)' refs/tags |
		paste -sd ,
}

no_release_files() {
	[ -z "$(find "$host/tmp" -mindepth 1)" ]
}

packed_files() {
	tar -tzf "$host/registry/$repository-$1.tgz" | LC_ALL=C sort | paste -sd ' '
}

packed_file() {
	tar -xOzf "$host/registry/$repository-$1.tgz" "package/$2"
}

packed_scripts() {
	packed_file "$1" index.js
	packed_file "$1" built.js
}

expect_released() {
	expect "$1: uploaded" test "$(uploads)" = "$2"
	expect "$1: tagged" test "$(origin_tags)" = "$3"
	expect "$1: temporary files removed" no_release_files
}

expect_refused() {
	uploads_before=$(uploads)
	tags_before=$(origin_tags)
	expect_status 1 "$1 is refused" release
	expect "$1: reason" output_has "$2"
	expect "$1: command that repeats the release" \
		output_has 'Repeat with: aegis-forgejo-client release'
	expect "$1: nothing uploaded" test "$(uploads)" = "$uploads_before"
	expect "$1: no tag" test "$(origin_tags)" = "$tags_before"
	expect "$1: temporary files removed" no_release_files
}

checks_run() {
	grep -c '^aegis-full-check ' "$host_log" || true
}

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

file_lacks() {
	[ -s "$2" ] && ! grep -qF -- "$1" "$2"
}

expect_no_recorded_token() {
	recorded_token=$(cat "$token_file") || exit 1
	expect 'the token is in no argument' \
		file_lacks "$recorded_token" "$host/arguments"
	expect 'the token is in no environment' \
		file_lacks "$recorded_token" "$host/environments"
	expect 'no program finds a temporary file with the token' test \
		! -s "$host/files-with-token"
}
