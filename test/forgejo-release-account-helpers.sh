# shellcheck shell=sh
# shellcheck disable=SC2034

: "${repo_root:?}" "${scratch:?}" "${stub_secret:?}" "${command_output:?}"
: "${host:=}" "${host_root:=}" "${host_bin:=}" "${host_log:=}"

if ! command -v curl >/dev/null 2>&1; then
	printf 'FAIL: curl missing\n'
	exit 1
fi

release_user=$(id -un)
release_mail=$release_user@release-account.invalid
account_api_pids=

stop_account_apis() {
	for account_api_pid in $account_api_pids; do
		kill "$account_api_pid" 2>/dev/null || true
		wait "$account_api_pid" 2>/dev/null || true
	done
	account_api_pids=
}
trap 'trap "" HUP INT TERM; stop_account_apis; rm -rf -- "${scratch:?}"' EXIT

start_account_api() {
	account_api=$host/api
	mkdir -p "$account_api" || exit 1
	mkfifo "$account_api/port" || exit 1
	python3 -I "$repo_root/test/forgejo-account-stub.py" "$account_api" \
		>"$account_api/port" &
	account_api_pids="$account_api_pids $!"
	account_api_port=
	IFS= read -r account_api_port <"$account_api/port" || exit 1
	AEGIS_FORGEJO_TEST_API_URL=http://127.0.0.1:$account_api_port
	AEGIS_FORGEJO_TEST_GITHUB_API_URL=$AEGIS_FORGEJO_TEST_API_URL
	NO_PROXY=127.0.0.1
	no_proxy=127.0.0.1
	export AEGIS_FORGEJO_TEST_API_URL AEGIS_FORGEJO_TEST_GITHUB_API_URL \
		NO_PROXY no_proxy
}

write_account_cli() {
	write_stub "$host_root/usr/bin/forgejo" <<'STUB'
PATH=${PATH#"$stub_host/bin:"}
state=$stub_host/api/state.json
change_state() {
	jq "$@" "$state" >"$state.new" && mv -- "$state.new" "$state"
}
option() {
	option_name=$1
	shift
	while [ "$#" -gt 0 ]; do
		[ "$1" != "$option_name" ] || {
			printf '%s\n' "$2"
			return 0
		}
		shift
	done
}
case " $* " in
	*' admin user list '*)
		printf 'ID   Username    Email\n1    forge-admin admin@mail.test true\n'
		;;
	*' admin user create '*)
		[ "$(stub_value account-create-status 0)" -eq 0 ] || {
			printf 'account refused\n' >&2
			exit 1
		}
		case " $* " in
			*' --restricted '*) restricted=true ;;
			*) restricted=false ;;
		esac
		printf "generated random password is 'stub-secret-value-password'\n"
		change_state --arg name "$(option --username "$@")" \
			--arg mail "$(option --email "$@")" \
			--argjson restricted "$restricted" '.users[$name] = {
				login: $name, email: $mail, is_admin: false,
				restricted: $restricted, prohibit_login: false, active: true}'
		;;
	*' admin user generate-access-token '*)
		[ "$(stub_value token-gen-status 0)" -eq 0 ] || {
			printf 'token refused\n' >&2
			exit 1
		}
		token_number=$(($(stub_value token-number 10000000) + 1))
		printf '%s\n' "$token_number" >"$stub_host/stubs/token-number"
		token=stub-secret-value-$token_number
		[ "$(stub_value token-is-listed 1)" -eq 0 ] ||
			change_state --arg user "$(option --username "$@")" \
				--arg name "$(option --token-name "$@")" \
				--arg scope "$(option --scopes "$@")" --arg token "$token" \
				'.tokens += [{user: $user, name: $name, scopes: [$scope],
					token: $token}]'
		printf '%s\n' "$token"
		;;
	*) exit 2 ;;
esac
STUB
}

write_user_lookup() {
	write_stub "$host_bin/getent" <<'STUB'
[ "$(stub_value getent-status 0)" -eq 0 ] || exit 1
[ -n "${2:-}" ] || exec cat "$stub_host/stubs/$1"
awk -F : -v key="$2" '$1 == key || $3 == key { print; found = 1 }
	END { exit found ? 0 : 2 }' "$stub_host/stubs/$1"
STUB
}

seed_user_lookup() {
	set_stub passwd "$release_user:x:$(id -u):$(id -g)::/home/user:/bin/sh
other:x:4000:4000::/home/other:/bin/sh"
	set_stub group "$release_user:x:$(id -g):$release_user
other:x:4000:other"
}

reset_account_host() {
	seed_user_lookup
	rm -rf -- "$host_root/var/lib/aegis-forgejo/release-read" \
		"$host_root/var/lib/aegis-forgejo/release-publish" \
		"$account_api/faults.json" "$host/stubs/account-create-status" \
		"$host/stubs/token-gen-status" "$host/stubs/getent-status"
	jq -n --arg api "token $stub_secret-api-token" \
		--arg github "Bearer $stub_secret-github-token" '{
			logins: [$api, $github], teams: [], tokens: [],
			users: {"forge-admin": {login: "forge-admin", is_admin: true}},
			orgs: {packages: {visibility: "private"},
				mirrors: {visibility: "private"}}
		}' >"$account_api/state.json" || exit 1
	: >"$account_api/requests" || exit 1
	: >"$host_log" || exit 1
}

make_account_host() {
	make_host "$1"
	mkdir -p "$host/backup" || exit 1
	chmod 700 "$host/backup" || exit 1
	write_account_instance "RELEASE_USER=$release_user"
	aegis_forgejo configure >/dev/null || exit 1
	seed_valid_setup_stubs forge-admin packages mirrors
	rm -f -- "$host_bin/curl"
	write_account_cli
	write_user_lookup
	start_account_api
	reset_account_host
}

write_account_instance() {
	write_instance_env INSTANCE_URL=http://forge.test:3300 \
		ADMIN_NAME=forge-admin ADMIN_EMAIL=admin@mail.test \
		PACKAGE_OWNER=packages MIRROR_OWNER=mirrors CARGO_REGISTRY=private \
		NPM_SCOPE=@private "BACKUP_DIR=$host/backup" "$@"
}

change_account_state() {
	jq --arg user "$release_user" --arg mail "$release_mail" "$1" \
		"$account_api/state.json" >"$account_api/state.new" || exit 1
	mv -- "$account_api/state.new" "$account_api/state.json" || exit 1
}

setup_account() {
	aegis_forgejo setup --no-prompt
}

release_file() {
	printf '%s/var/lib/aegis-forgejo/release-%s/token\n' "$host_root" "$1"
}

changes_sent() {
	grep -v '^GET ' "$account_api/requests"
	grep -E ' admin user (create|generate-access-token) ' "$host_log"
}

sent_no_change() {
	[ -z "$(changes_sent)" ]
}

account_status_line() {
	aegis_forgejo status 2>"$host/status-errors" | grep ' release account'
}
