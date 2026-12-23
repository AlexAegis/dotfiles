#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-binary-helpers.sh
. "$(dirname -- "$0")/forgejo-binary-helpers.sh"

if ! forgejo_binary=$(command -v forgejo); then
	if [ -n "${CI:-}" ]; then
		printf 'FAIL: forgejo binary missing (required in CI)\n'
		exit 1
	fi
	printf 'skipped: no forgejo binary\n'
	exit 0
fi
real_curl=$(command -v curl) || exit 1

source_pid=
stalled_pid=
stop_everything() {
	for test_pid in "$server_pid" "$source_pid" "$stalled_pid"; do
		[ -n "$test_pid" ] || continue
		kill -KILL "$test_pid" 2>/dev/null || true
		wait "$test_pid" 2>/dev/null || true
	done
}
trap 'trap "" HUP INT TERM; stop_everything; rm -rf -- "${scratch:?}"' EXIT

use_host() {
	host=$scratch/$1
	host_root=$host/root
	host_bin=$host/bin
	http_port=$2
}

make_forgejo_host() {
	make_host "$1"
	rm -f -- "$host_bin/curl"
	ln -sf "$forgejo_binary" "$host_root/usr/bin/forgejo" || exit 1
	mkdir -p "$host_root/var/lib/forgejo" "$host_root/var/log/forgejo" \
		"$host/backup" || exit 1
	http_port=$(pick_free_port "$2") || exit 1
	write_instance_env "INSTANCE_URL=http://localhost:$http_port" "HTTP_PORT=$http_port" \
		"ADMIN_NAME=$3" ADMIN_EMAIL=admin@example.invalid \
		PACKAGE_OWNER=packages MIRROR_OWNER=mirrors "BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
}

run_forgejo_admin() {
	env -u GITEA_WORK_DIR -u GITEA_CUSTOM -u FORGEJO_WORK_DIR \
		-u FORGEJO_CUSTOM "$host_root/usr/bin/forgejo" \
		--work-path "$host_root/var/lib/forgejo" \
		--config "$host_root/etc/forgejo/app.ini" admin user "$@"
}

save_git_login() {
	(umask 077 && printf 'header = "Authorization: token %s"\n' "$2" \
		>"$host/curl-login") || exit 1
	cat >"$host/git-askpass.sh" <<EOF || exit 1
#!/bin/sh
case \$1 in
	*sername*) printf '%s\n' '$1' ;;
	*) printf '%s\n' '$2' ;;
esac
EOF
	chmod 700 "$host/git-askpass.sh" || exit 1
}

call_api() {
	api_method=$1
	api_path=$2
	shift 2
	"$real_curl" --silent --show-error --fail --noproxy '*' \
		-K "$host/curl-login" -X "$api_method" \
		-H 'Content-Type: application/json' "$@" \
		"http://127.0.0.1:$http_port/api/v1$api_path"
}

heads_of() {
	run_git_http ls-remote --heads \
		"http://127.0.0.1:$http_port/$1/$2.git" 2>/dev/null | LC_ALL=C sort
}

expect_same_heads() {
	use_host github "$source_port"
	source_heads=$(heads_of octo "$1")
	use_host forge "$mirror_port"
	mirror_heads=$(heads_of mirrors "$1")
	if [ -n "$source_heads" ] && [ "$source_heads" = "$mirror_heads" ]; then
		pass "$2"
	else
		fail "$2"
		printf '    source: %s\n    mirror: %s\n' "$source_heads" "$mirror_heads"
	fi
}

push_ref() {
	run_git_http -C "$scratch/$1-work" push -q \
		"http://127.0.0.1:$http_port/octo/$1.git" "$2" \
		2>"$scratch/push-log" && return 0
	cat "$scratch/push-log"
	exit 1
}

push_commit() {
	printf '%s\n' "$2" >"$scratch/$1-work/file" || exit 1
	run_isolated_git -C "$scratch/$1-work" add file || exit 1
	run_isolated_git -C "$scratch/$1-work" commit -q -m "$2" || exit 1
	push_ref "$1" main
}

create_source_repository() {
	call_api POST /user/repos -o /dev/null -d \
		"{\"name\":\"$1\",\"private\":$2,\"default_branch\":\"main\"}" || exit 1
	[ "$3" = filled ] || return 0
	mkdir -p "$scratch/$1-work" || exit 1
	run_isolated_git -C "$scratch/$1-work" init -q -b main || exit 1
	push_commit "$1" first
}

start_forgejo_or_exit() {
	if ! start_real_forgejo; then
		print_server_logs
		exit 1
	fi
}

start_source_instance() {
	make_forgejo_host github 0 octo
	source_port=$http_port
	start_forgejo_or_exit
	source_pid=$server_pid
	server_pid=
	run_forgejo_admin create --admin --username octo \
		--email octo@example.invalid --random-password \
		--must-change-password=false >/dev/null || exit 1
	source_token=$(run_forgejo_admin generate-access-token --username octo \
		--token-name github --scopes all --raw) || exit 1
	save_git_login octo "$source_token"
	create_source_repository widget true filled
	create_source_repository Gadget false filled
	create_source_repository blank true empty
	for extra_index in 1 2 3 4 5 6; do
		create_source_repository "extra-$extra_index" true filled
	done
	push_ref widget main:refs/heads/topic/x
	push_ref Gadget main:refs/heads/release/1
	call_api PATCH /repos/octo/Gadget -o /dev/null \
		-d '{"default_branch":"release/1"}' || exit 1
}

write_github_adapter() {
	write_stub "$host_bin/curl" <<EOF
real_curl=$real_curl
source_api=http://127.0.0.1:$source_port/api/v1
$(
		cat <<'ADAPTER'
previous=
out_file=
for argument in "$@"; do
	[ "$previous" != --output ] || out_file=$argument
	previous=$argument
done
case $previous in
	"$source_api"/user/memberships/orgs*)
		cat >/dev/null
		printf '[]\n' >"$out_file"
		printf '200'
		exit 0
		;;
	"$source_api"/*) ;;
	*) exec "$real_curl" "$@" ;;
esac
status=0
"$real_curl" --noproxy '*' "$@" || status=$?
case $previous in
	*/user/repos*)
		jq --arg stalled "$(stub_value stalled-url '')" \
			--arg pushed "$(stub_value pushed-at 2020-01-01T00:00:00Z)" \
			'map(.pushed_at = $pushed |
				if .name == "stalled" and $stalled != "" then .clone_url = $stalled
				else . end)' "$out_file" >"$out_file.new"
		mv -- "$out_file.new" "$out_file"
		;;
	*/branches/*)
		jq 'if .commit then .commit.sha = .commit.id else . end' "$out_file" \
			>"$out_file.new"
		mv -- "$out_file.new" "$out_file"
		;;
esac
exit "$status"
ADAPTER
	)
EOF
}

run_for_mirror() {
	run_in_host env \
		"AEGIS_FORGEJO_TEST_GITHUB_API_URL=http://127.0.0.1:$source_port/api/v1" \
		AEGIS_FORGEJO_TEST_MIGRATE_SERVICE=git \
		AEGIS_FORGEJO_TEST_PAGE_SIZE=1 \
		AEGIS_FORGEJO_TEST_MIRROR_WAIT_SECONDS=30 \
		"CREDENTIALS_DIRECTORY=$host/unit-creds" "$@"
}

mirror_sync() {
	run_for_mirror "$host_root/usr/local/libexec/aegis-forgejo/mirror-sync.sh"
}

start_mirror_instance() {
	make_forgejo_host forge 1 forge_admin
	mirror_port=$http_port
	write_github_adapter
	start_forgejo_or_exit
	expect_status 0 'setup verifies and stores the entered GitHub token' \
		run_for_mirror env AEGIS_FORGEJO_NO_PROMPT=0 \
		python3 -I "$repo_root/test/forgejo-pty.py" \
		--inputs "|$source_token" --timeout 30 --prompt-regex \
		'(?:New password for [^:\r\n]*|GitHub token [(]Enter to skip[)]): ' -- \
		"$host_root/usr/local/bin/aegis-forgejo" setup
	expect 'setup completes with both credentials' output_has 'Setup complete.'
	stop_server
	printf '\n[migrations]\nALLOW_LOCALNETWORKS = true\nALLOW_UNENCRYPTED = true\n' \
		>>"$host_root/etc/forgejo/app.ini"
	config_before=$(cat "$host_root/etc/forgejo/app.ini")
	start_forgejo_or_exit
	mkdir -p "$host/unit-creds" || exit 1
	for unit_credential in api github; do
		sed "s/^ENC:forgejo-$unit_credential://" \
			"$host_root/etc/credstore.encrypted/aegis-forgejo-$unit_credential" \
			>"$host/unit-creds/forgejo-$unit_credential" || exit 1
	done
	save_git_login forge_admin "$(cat "$host/unit-creds/forgejo-api")"
}

test_create_and_repeat() {
	expect_status 0 'mirror-sync --only creates one live mirror' \
		run_for_mirror "$host_root/usr/local/bin/aegis-forgejo" \
		mirror-sync --only gadget
	expect '--only creates only the named mirror' test \
		"$(call_api GET '/orgs/mirrors/repos' | jq -r 'map(.name) | join(",")')" = \
		Gadget
	expect_status 0 'full mirror sync creates the remaining live mirrors' \
		mirror_sync
	expect 'full mirror sync announces each remaining repository' \
		output_has 'Mirroring 8/8: '
	expect 'full mirror sync reports equal totals' \
		output_has 'GitHub repositories: 9, mirrors: 9'
	expect 'live mirrors are private pull mirrors' test \
		"$(call_api GET '/orgs/mirrors/repos' |
			jq 'length == 9 and all(.mirror and .private and .mirror_interval == "8h0m0s")')" = \
		true
	expect_same_heads widget 'mirror of a private repository has every branch'
	expect_same_heads Gadget 'mirror of a public repository has every branch'
	expect_same_heads extra-6 'mirror from a parallel migration has every branch'
	expect 'mirror serves the head of a default branch with a slash' test \
		"$(call_api GET /repos/mirrors/Gadget/branches/release%2F1 |
			jq -r .commit.id)" = \
		"$(run_isolated_git -C "$scratch/Gadget-work" rev-parse main)"
	repositories_before=$(call_api GET '/orgs/mirrors/repos' |
		jq -c 'map(.id) | sort')
	expect_status 0 'repeat live mirror sync succeeds' mirror_sync
	expect 'repeat live mirror sync creates nothing' output_lacks 'Created mirror'
	expect 'repeat live mirror sync keeps the same repositories' test \
		"$(call_api GET '/orgs/mirrors/repos' | jq -c 'map(.id) | sort')" = \
		"$repositories_before"
	expect 'migrations leave app.ini unchanged' test \
		"$(cat "$host_root/etc/forgejo/app.ini")" = "$config_before"
}

test_update_and_prune() {
	use_host github "$source_port"
	push_commit widget second
	push_ref widget :refs/heads/topic/x
	use_host forge "$mirror_port"
	expect_status 0 'mirror sync catches up a mirror with an old head' mirror_sync
	expect 'mirror sync requested the sync of the old mirror' \
		output_has 'Requested sync: mirrors/widget'
	expect_same_heads widget 'synced mirror drops the deleted branch'
}

test_killed_migration() {
	python3 -I -c 'if True:
		import socket, time
		listener = socket.socket()
		listener.bind(("127.0.0.1", 0))
		listener.listen(8)
		print(listener.getsockname()[1], flush=True)
		time.sleep(300)' >"$scratch/stalled-port" &
	stalled_pid=$!
	port_deadline=$(($(date +%s) + 10))
	until [ -s "$scratch/stalled-port" ]; do
		[ "$(date +%s)" -lt "$port_deadline" ] || exit 1
		sleep 0.1
	done
	use_host github "$source_port"
	create_source_repository stalled true filled
	use_host forge "$mirror_port"
	set_stub stalled-url \
		"http://127.0.0.1:$(cat "$scratch/stalled-port")/octo/stalled.git"
	mirror_sync >"$scratch/killed-run" 2>&1 &
	sync_pid=$!
	entry_deadline=$(($(date +%s) + 30))
	until call_api GET /repos/mirrors/stalled -o /dev/null 2>/dev/null; do
		[ "$(date +%s)" -lt "$entry_deadline" ] || break
		sleep 0.2
	done
	kill -KILL "$server_pid" 2>/dev/null || true
	wait "$server_pid" 2>/dev/null || true
	server_pid=
	sync_status=0
	wait "$sync_pid" || sync_status=$?
	expect 'mirror sync exits 1 when the server dies during a migration' test \
		"$sync_status" -eq 1
	kill -KILL "$stalled_pid" 2>/dev/null || true
	wait "$stalled_pid" 2>/dev/null || true
	stalled_pid=
	rm -f -- "$host/stubs/stalled-url"
	start_forgejo_or_exit
	expect 'killed migration leaves a mirror without interval' test \
		"$(call_api GET /repos/mirrors/stalled |
			jq -c '[.mirror, .mirror_interval]')" = '[true,""]'
	set_stub pushed-at "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
	expect_status 1 'mirror sync exits 1 on the rest of a killed migration' \
		mirror_sync
	expect 'rest of a killed migration is behind' \
		output_has 'behind: mirrors/stalled (incomplete migration)'
	rm -f -- "$host/stubs/pushed-at"
	call_api DELETE /repos/mirrors/stalled || exit 1
	expect_status 0 'mirror sync creates the deleted rest again' mirror_sync
	expect_same_heads stalled 'mirror created again has every branch'
}

start_source_instance
start_mirror_instance
test_create_and_repeat
test_update_and_prune
test_killed_migration
finish_tests
