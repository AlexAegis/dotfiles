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

# shellcheck source=forgejo-release-helpers.sh
. "$(dirname -- "$0")/forgejo-release-helpers.sh"
# shellcheck source=forgejo-release-account-helpers.sh
. "$(dirname -- "$0")/forgejo-release-account-helpers.sh"

trap 'trap "" HUP INT TERM; stop_server; rm -rf -- "${scratch:?}"' EXIT

start_forgejo_or_exit() {
	if ! start_real_forgejo; then
		print_server_logs
		exit 1
	fi
}

save_login() {
	(umask 077 && printf 'header = "Authorization: token %s"\n' "$2" \
		>"$host/login-$1") || exit 1
}

api_status() {
	api_login=$1
	api_method=$2
	api_path=$3
	shift 3
	curl --silent --noproxy '*' -K "$host/login-$api_login" -X "$api_method" \
		-H 'Content-Type: application/json' -o "$host/api-answer" \
		-w '%{http_code}' "$@" "http://127.0.0.1:$http_port/api/$api_path" ||
		true
}

expect_api() {
	expect "$1" test "$(
		shift 2
		api_status "$@"
	)" = "$2"
}

account_token() {
	env -u GITEA_WORK_DIR -u GITEA_CUSTOM -u FORGEJO_WORK_DIR \
		-u FORGEJO_CUSTOM "$host_root/usr/bin/forgejo" \
		--work-path "$host_root/var/lib/forgejo" \
		--config "$host_root/etc/forgejo/app.ini" admin user \
		generate-access-token --username "$release_user" --token-name "$1" \
		--scopes "$2" --raw || exit 1
}

save_release_logins() {
	read_token=$(cat "$(release_file read)") || exit 1
	release_token=$(cat "$(release_file publish)") || exit 1
	save_login "${1}read" "$read_token"
	save_login "${1}publish" "$release_token"
}

make_instance() {
	make_host release
	rm -f -- "$host_bin/curl"
	ln -sf "$forgejo_binary" "$host_root/usr/bin/forgejo" || exit 1
	mkdir -p "$host_root/var/lib/forgejo" "$host_root/var/log/forgejo" \
		"$host/backup" || exit 1
	http_port=$(pick_free_port 0) || exit 1
	write_instance_env "INSTANCE_URL=http://localhost:$http_port" \
		"HTTP_PORT=$http_port" ADMIN_NAME=forge_admin \
		ADMIN_EMAIL=admin@example.invalid PACKAGE_OWNER=packages \
		MIRROR_OWNER=mirrors CARGO_REGISTRY= NPM_SCOPE=@priv \
		"RELEASE_USER=$release_user" "BACKUP_DIR=$host/backup"
	write_user_lookup
	seed_user_lookup
	aegis_forgejo configure >/dev/null || exit 1
	start_forgejo_or_exit
	expect_status 0 'setup makes the release account' setup_account
	: >"$host/login-anonymous"
	save_login admin "$(sed 's/^ENC:forgejo-api://' \
		"$host_root/etc/credstore.encrypted/aegis-forgejo-api")"
	save_release_logins ''
	make_release_user
	apply_client_settings "$http_port"
}

package_url=v1/packages/packages/npm/@priv%2Freal
package_index=packages/packages/npm/@priv%2Freal

release_token_files() {
	cksum "$(release_file read)" "$(release_file publish)"
}

listed_tokens() {
	api_status admin GET "v1/users/$release_user/tokens" >/dev/null
	jq -c 'map([.name, .scopes, .token_last_eight]) | sort' "$host/api-answer"
}

expect_unchanged_tokens() {
	expect "$1: files unchanged" test "$(release_token_files)" = "$files_before"
	expect "$1: tokens in Forgejo unchanged" test "$(listed_tokens)" = \
		"$tokens_before"
}

test_second_setup() {
	files_before=$(release_token_files)
	tokens_before=$(listed_tokens)
	expect 'Forgejo lists one token for each role' test \
		"$(printf '%s\n' "$tokens_before" | jq -c 'map(.[1]) | sort')" = \
		'[["read:package"],["write:package"]]'
	expect 'status accepts the account of the setup' test \
		"$(account_status_line)" = "valid: release account $release_user"
	expect_status 0 'the second setup passes' setup_account
	expect_unchanged_tokens 'the second setup'
}

test_team_with_unused_units() {
	api_status admin GET v1/orgs/packages/teams >/dev/null
	release_team_number=$(jq '.[] | select(.name == "releases").id' \
		"$host/api-answer")
	expect_api 'the administrator saves the team with its other units' 200 \
		admin PATCH "v1/teams/$release_team_number" -d '{"name": "releases",
			"units_map": {"repo.packages": "write", "repo.code": "none"}}'
	expect 'Forgejo lists the units without access' test \
		"$(jq -r '.units_map["repo.code"]' "$host/api-answer")" = none
	expect_status 0 'setup accepts the saved team' setup_account
	expect 'status accepts the saved team' test \
		"$(account_status_line)" = "valid: release account $release_user"
}

test_release() {
	make_repository real
	push_release
	set_stub push-status 1
	expect_status 1 'a release that cannot push its tag fails' release
	set_stub push-status 0
	expect_api 'the account uploaded the package' 200 \
		admin GET "$package_url/1.1.0"
	expect 'the package names the account' test \
		"$(jq -r .creator.login "$host/api-answer")" = "$release_user"
	expect_status 0 'the repeated release finds the same bytes' release
	expect 'the release has its tag' test "$(origin_tags)" = \
		"v1.1.0 $release_commit"
	expect_status 0 'the next run succeeds' release
	expect 'the next run has nothing to do' \
		output_has '1.1.0 is already released'

	push_change 'fix: stopped server'
	push_release
	stop_server
	expect_status 1 'a release without the server fails' release
	expect 'the message names the step' output_has 'step "read the registry"'
	start_forgejo_or_exit
	expect_status 0 'the same command succeeds with the server' release

	expect_api 'the account deletes a version' 204 \
		publish DELETE "$package_url/1.1.1"
	push_change 'docs: after the deletion'
	expect_status 1 'a deleted version is not published again' release
	expect 'a deleted version: reason' \
		output_has 'the registry does not have @priv/real 1.1.1'

	push_release_as 2.0.0-beta.1
	expect_status 0 'a prerelease succeeds' release
	expect_api 'the account reads the distribution tags' 200 \
		publish GET packages/packages/npm/-/package/@priv%2Freal/dist-tags
	expect 'next names the prerelease' test \
		"$(jq -r .next "$host/api-answer")" = 2.0.0-beta.1
}

test_install_with_the_read_token() {
	printf '%s\n' "$read_token" |
		as_user "$host_root/usr/local/bin/aegis-forgejo-client" login \
			>/dev/null || exit 1
	mkdir -p "$host/consumer" || exit 1
	printf '{"dependencies": {"@priv/real": "^1.1.0"}}\n' \
		>"$host/consumer/package.json"
	printf '@priv:registry=%s\n' "$npm_url" >"$host/consumer/.npmrc"
	expect_status 0 'bun installs the release with the read token' \
		run_in_dir "$host/consumer" as_user NO_PROXY=localhost \
		no_proxy=localhost bun install
	expect 'the installed package has the built file' grep -qx \
		'export const name = "real";' \
		"$host/consumer/node_modules/@priv/real/built.js"
}

publish_by_hand() {
	hand_folder=$host/by-hand-$2
	mkdir -p "$hand_folder" || exit 1
	printf '{"name": "@priv/%s", "version": "1.1.0"}\n' "$2" \
		>"$hand_folder/package.json"
	hand_registry=localhost:$http_port/api/packages/$1/npm/
	(umask 077 && printf '//%s:_authToken=%s\n' "$hand_registry" "$3" \
		>"$hand_folder/.npmrc") || exit 1
	run_in_dir "$hand_folder" as_user NO_PROXY=localhost no_proxy=localhost \
		npm publish "--@priv:registry=http://$hand_registry"
}

test_other_bytes() {
	expect_status 0 'the account publishes by hand' \
		publish_by_hand packages taken "$release_token"
	make_repository taken
	push_release
	expect_status 1 'a version with other bytes in the registry fails' release
	expect 'the message names the version' \
		output_has 'the registry has other bytes for @priv/taken 1.1.0'
	expect 'a version with other bytes gets no tag' test -z "$(origin_tags)"
}

test_team_rights() {
	save_login all "$(account_token all all)"
	expect_api 'the administrator creates another organization' 201 \
		admin POST v1/orgs -d '{"username": "guards", "visibility": "private"}'
	expect_api 'the administrator creates a repository beside the packages' 201 \
		admin POST v1/orgs/packages/repos -d '{"name": "beside", "private": true}'
	expect_status 1 'the account cannot publish in another organization' \
		publish_by_hand guards foreign "$release_token"
	expect_api 'the other organization has no package' 404 \
		admin GET v1/packages/guards/npm/@priv%2Fforeign/1.1.0
	expect_status 1 'the read token cannot publish' \
		publish_by_hand packages unread "$read_token"
	expect_api 'the read token published nothing' 404 \
		admin GET v1/packages/packages/npm/@priv%2Funread/1.1.0

	expect_api 'the account reads its own profile' 200 all GET v1/user
	expect 'the account is no administrator' test \
		"$(jq -r .is_admin "$host/api-answer")" = false
	expect_api 'the account cannot change an account' 403 \
		all PATCH v1/admin/users/forge_admin \
		-d '{"login_name": "", "source_id": 0, "full_name": "changed"}'
	expect_api 'the account cannot create an account' 403 \
		all POST v1/admin/users -d '{"username": "more",
			"email": "more@example.invalid", "password": "More-12345"}'
	expect_api 'the account cannot create a repository for the packages' 403 \
		all POST v1/orgs/packages/repos -d '{"name": "more"}'
	expect_api 'the account cannot change the organization' 403 \
		all PATCH v1/orgs/packages -d '{"visibility": "public"}'
	expect_api 'the account cannot add a team' 403 \
		all POST v1/orgs/packages/teams -d '{"name": "more",
			"permission": "admin", "units_map": {"repo.code": "admin"}}'
	expect_api 'the account cannot read the repository beside the packages' 404 \
		all GET v1/repos/packages/beside
	expect_api 'the publish token cannot read the profile' 403 \
		publish GET v1/user
	expect_api 'an anonymous read is refused' 401 \
		anonymous GET "$package_index"
}

set_suspension() {
	api_status admin PATCH "v1/admin/users/$release_user" -d "{
		\"login_name\": \"\", \"source_id\": 0, \"prohibit_login\": $1}"
}

test_suspension() {
	files_before=$(release_token_files)
	tokens_before=$(listed_tokens)
	expect_api 'the read token reads the package' 200 \
		read GET "$package_index"
	expect 'the administrator suspends the account' test \
		"$(set_suspension true)" = 200
	for suspended_role in read publish; do
		expect_api "the $suspended_role token of a suspended account is refused" \
			401 "$suspended_role" GET "$package_index"
	done
	expect_status 0 'setup passes with a suspended account' setup_account
	expect 'setup names the suspension' output_has \
		"Release account $release_user is suspended or not active in Forgejo"
	expect_unchanged_tokens 'setup with a suspended account'
	expect_api 'setup does not lift the suspension' 401 \
		read GET "$package_index"
	expect 'status does not accept a suspended account' test \
		"$(account_status_line)" = "invalid: release account $release_user"
	expect 'the administrator lifts the suspension' test \
		"$(set_suspension false)" = 200
	expect_api 'the same read token works again' 200 read GET "$package_index"
}

test_purge() {
	expect_api 'the administrator purges the account' 204 \
		admin DELETE "v1/admin/users/$release_user?purge=true"
	expect_api 'the package stays without its account' 200 \
		admin GET "$package_url/1.1.0"
	expect_status 0 'the setup after the purge passes' setup_account
	for purged_role in read publish; do
		expect "the setup after the purge makes a new $purged_role token" \
			output_has "Created release token: $(release_file "$purged_role")"
		expect_api "the $purged_role token from before the purge stays refused" \
			401 "$purged_role" GET "$package_index"
	done
	save_release_logins new-
	for new_role in read publish; do
		expect_api "the new $new_role token reads the package" 200 \
			"new-$new_role" GET "$package_index"
	done
	push_change 'fix: release after the purge'
	push_release
	expect_status 0 'the new publish token releases the next version' release
	expect 'the release after the purge has its tag' test -n \
		"$(origin_tags | grep -F "$release_commit")"
}

make_instance
test_second_setup
test_team_with_unused_units
test_release
test_install_with_the_read_token
test_team_rights
test_suspension
test_purge
test_other_bytes
finish_tests
