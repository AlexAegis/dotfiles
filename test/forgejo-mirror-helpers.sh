# shellcheck shell=sh
# shellcheck disable=SC2016

: "${host:=}" "${host_root:=}" "${host_bin:=}" "${host_log:=}" "${stub_secret:=}"

real_jq=$(command -v jq) || exit 1

make_mirror_host() {
	make_host "$1"
	write_instance_env INSTANCE_URL=http://forge.test:3300 ADMIN_NAME=forge-admin \
		ADMIN_EMAIL=admin@mail.test PACKAGE_OWNER=packages MIRROR_OWNER=mirrors \
		"BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	seed_valid_setup_stubs forge-admin packages mirrors
	mkdir -p "$host/unit-creds" || exit 1
	printf '%s-api-token\n' "$stub_secret" >"$host/unit-creds/forgejo-api"
	printf '%s-github-token\n' "$stub_secret" \
		>"$host/unit-creds/forgejo-github"
	printf '[]\n' >"$host/stubs/github-repositories"
	printf '[]\n' >"$host/stubs/mirror-repositories"
	printf '{}\n' >"$host/stubs/github-heads"
	printf '{}\n' >"$host/stubs/mirror-heads"
	write_stub "$host_bin/sleep" <<'EOF'
exec /usr/bin/env PATH=/usr/bin:/bin sleep 0.2
EOF
	write_stub "$host_bin/jq" <<EOF
exec "$real_jq" "\$@"
EOF
	mkdir -p "$host/tmp" || exit 1
	: >"$host_log"
}

no_temporary_files() {
	[ -z "$(find "$host/tmp" -mindepth 1)" ]
}

commit_id() {
	printf '%s' "$1" | sha1sum | cut -c1-40
}

update_stub_json() {
	stub_json=$host/stubs/$1
	shift
	jq -c "$@" "$stub_json" >"$stub_json.new" || exit 1
	mv -- "$stub_json.new" "$stub_json" || exit 1
}

set_stub_head() {
	update_stub_json "$1-heads" --arg key "$2" --arg head "$3" \
		'.[$key] = $head'
}

add_github_repository() {
	pushed_epoch=$(($(date +%s) - $2))
	pushed_at=$(date -u -d "@$pushed_epoch" +%Y-%m-%dT%H:%M:%SZ)
	update_stub_json github-repositories --arg name "$1" --arg pushed "$pushed_at" \
		'. + [{
			id: (length + 1), name: $name, full_name: ("octo/" + $name),
			owner: {login: "octo"}, default_branch: "main", pushed_at: $pushed,
			clone_url: ("https://github.com/octo/" + $name + ".git")
		}]'
	[ "$3" = none ] ||
		set_stub_head github "$1:main" "$(commit_id "$3")"
}

add_forgejo_repository() {
	update_stub_json mirror-repositories --arg name "$1" \
		--argjson mirror "$2" --arg interval "$3" \
		'. + [{name: $name, mirror: $mirror, mirror_interval: $interval}]'
	[ "$4" = none ] ||
		set_stub_head mirror "$1:main" "$(commit_id "$4")"
}

run_mirror_sync() {
	run_in_host env "CREDENTIALS_DIRECTORY=$host/unit-creds" "TMPDIR=$host/tmp" \
		AEGIS_FORGEJO_TEST_PAGE_SIZE=1 AEGIS_FORGEJO_TEST_GITHUB_PAGE_SIZE=1 \
		"AEGIS_FORGEJO_TEST_MIRROR_WAIT_SECONDS=${mirror_wait_seconds:-1}" \
		"AEGIS_FORGEJO_TEST_GITHUB_WAIT_SECONDS=${github_wait_seconds:-0}" \
		"$host_root/usr/local/libexec/aegis-forgejo/mirror-sync.sh" "$@"
}

api_called() {
	grep -qxF -- "$1" "$host/stubs/api-calls.log"
}

api_not_called() {
	[ ! -e "$host/stubs/api-calls.log" ] ||
		! grep -q -- "$1" "$host/stubs/api-calls.log"
}
