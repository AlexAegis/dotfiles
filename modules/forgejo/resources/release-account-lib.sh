# shellcheck shell=sh

: "${aegis_forgejo_admin_user:?}" "${aegis_forgejo_release_read_dir:?}"
: "${aegis_forgejo_release_publish_dir:?}"

release_team=releases

aegis_forgejo_use_release_account() {
	release_user=$1
	release_org=$2
	release_api_token=$3
	release_scratch=$4
	release_mail=$release_user@release-account.invalid
	release_answer=$release_scratch/release-answer
	release_request=$release_scratch/release-request
	release_tokens=$release_scratch/release-tokens
}

aegis_forgejo_use_release_role() {
	case $1 in
		read)
			release_token_dir=$aegis_forgejo_release_read_dir
			release_token_scope=read:package
			;;
		publish)
			release_token_dir=$aegis_forgejo_release_publish_dir
			release_token_scope=write:package
			;;
	esac
	release_token_file=$release_token_dir/token
}

aegis_forgejo_find_release_group() {
	release_lookup_status=0
	release_passwd_line=$(getent passwd "$release_user") ||
		release_lookup_status=$?
	case $release_lookup_status:$release_passwd_line in
		"0:$release_user:"*) ;;
		0:* | 2:*) return 1 ;;
		*)
			aegis_forgejo_error "cannot look up the Linux user $release_user"
			return 2
			;;
	esac
	release_gid=$(printf '%s\n' "$release_passwd_line" | cut -d : -f 4)
	if ! release_group_line=$(getent group "$release_gid") ||
		! release_all_users=$(getent passwd); then
		aegis_forgejo_error "cannot look up the group $release_gid"
		return 2
	fi
	release_group_users=$({
		printf '%s\n' "$release_group_line" | cut -d : -f 4 | tr , '\n'
		printf '%s\n' "$release_all_users" |
			awk -F : -v gid="$release_gid" '$4 == gid { print $1 }'
	} | grep -vxF -e "$release_user" -e '' | LC_ALL=C sort -u | paste -sd ' ')
	[ "${release_group_line%%:*}" != "$release_user" ] ||
		[ -n "$release_group_users" ] || return 0
	aegis_forgejo_error "other users could read the tokens of $release_user: \
its primary group ${release_group_line%%:*} needs the name $release_user and \
no other user${release_group_users:+ (now also $release_group_users)}"
	return 3
}

aegis_forgejo_ask_release_api() {
	release_code=$(aegis_forgejo_api_request "$1" "$2" "$release_api_token" \
		"${3:-}" "$release_answer") || release_code=none
}

aegis_forgejo_release_account_state() {
	aegis_forgejo_ask_release_api GET "/api/v1/users/$release_user"
	case $release_code in
		200)
			jq -r --arg mail "$release_mail" '
				if (.email | type) != "string" or
					([.is_admin, .restricted, .prohibit_login, .active |
						type] | unique) != ["boolean"] then "unknown"
				elif (.email | ascii_downcase) != ($mail | ascii_downcase) or
					.is_admin or (.restricted | not) then "foreign"
				elif .prohibit_login or (.active | not) then "blocked"
				else "valid" end
			' "$release_answer" 2>/dev/null || printf 'unknown\n'
			;;
		404) printf 'missing\n' ;;
		*) printf 'unknown\n' ;;
	esac
}

aegis_forgejo_release_team_state() {
	aegis_forgejo_ask_release_api GET "/api/v1/orgs/$release_org/teams?limit=50"
	[ "$release_code" = 200 ] || {
		printf 'unknown\n'
		return 0
	}
	jq -r --arg name "$release_team" '
		map(select(.name | ascii_downcase == $name)) |
		if length == 0 then "missing"
		elif (.[0].id | type) != "number" then "unknown"
		elif (.[0].units_map | with_entries(select(.value != "none"))) ==
				{"repo.packages": "write"} and
			.[0].can_create_org_repo == false and
			.[0].includes_all_repositories == false then "valid"
		else "foreign" end
	' "$release_answer" 2>/dev/null || printf 'unknown\n'
}

aegis_forgejo_read_release_team_id() {
	release_team_id=$(jq -r --arg name "$release_team" '
		map(select(.name | ascii_downcase == $name))[0].id
	' "$release_answer")
}

aegis_forgejo_release_member_state() {
	aegis_forgejo_ask_release_api GET \
		"/api/v1/teams/$release_team_id/members/$release_user"
	case $release_code in
		200) printf 'valid\n' ;;
		404) printf 'missing\n' ;;
		*) printf 'unknown\n' ;;
	esac
}

aegis_forgejo_read_release_tokens() {
	aegis_forgejo_ask_release_api GET "/api/v1/users/$release_user/tokens"
	[ "$release_code" = 200 ] && cp -- "$release_answer" "$release_tokens"
}

aegis_forgejo_release_token_state() {
	[ -f "$release_token_file" ] && [ ! -L "$release_token_file" ] || {
		printf 'missing\n'
		return 0
	}
	jq -r --rawfile stored "$release_token_file" \
		--arg scope "$release_token_scope" '
		($stored | rtrimstr("\n")) as $token |
		if ($token | test("\\A[A-Za-z0-9._-]{8,}\\z")) and any(.[];
			.token_last_eight == $token[-8:] and .scopes == [$scope])
		then "valid" else "missing" end
	' "$release_tokens" 2>/dev/null || printf 'unknown\n'
}

aegis_forgejo_has_release_rights() {
	[ "$(stat -c '%a %U:%g' -- "$1" 2>/dev/null)" = \
		"$2 $aegis_forgejo_admin_user:$release_gid" ]
}

aegis_forgejo_set_release_rights() {
	aegis_forgejo_has_release_rights "$1" "$2" && return 0
	chown -- "$aegis_forgejo_admin_user:$release_gid" "$1" &&
		chmod "$2" -- "$1" && return 0
	aegis_forgejo_error "cannot set the rights of $1"
	return 1
}

aegis_forgejo_make_release_account() {
	if ! aegis_forgejo_run_cli admin user create --restricted \
		--username "$release_user" --email "$release_mail" \
		--random-password --must-change-password=false \
		>/dev/null 2>"$release_scratch/account-errors"; then
		cat "$release_scratch/account-errors" >&2 || true
		aegis_forgejo_error "cannot create the Forgejo account $release_user"
		return 1
	fi
	printf 'Created release account: %s\n' "$release_user"
}

aegis_forgejo_make_release_team() {
	jq -n --arg name "$release_team" '{
		name: $name, permission: "read",
		units_map: {"repo.packages": "write"},
		can_create_org_repo: false, includes_all_repositories: false
	}' >"$release_request" || return 1
	aegis_forgejo_ask_release_api POST "/api/v1/orgs/$release_org/teams" \
		"$release_request"
	[ "$release_code" = 201 ] || {
		aegis_forgejo_error \
			"cannot create the team $release_team of $release_org (HTTP $release_code)"
		return 1
	}
	printf 'Created team %s of %s\n' "$release_team" "$release_org"
}

aegis_forgejo_make_release_member() {
	aegis_forgejo_ask_release_api PUT \
		"/api/v1/teams/$release_team_id/members/$release_user"
	[ "$release_code" = 204 ] || {
		aegis_forgejo_error \
			"cannot add $release_user to the team $release_team (HTTP $release_code)"
		return 1
	}
}

aegis_forgejo_make_release_dir() {
	[ ! -d "$release_token_dir" ] || [ -L "$release_token_dir" ] || return 0
	release_new_dir=${release_token_dir%/*}/.${release_token_dir##*/}.new
	if rm -rf -- "${release_new_dir:?}" &&
		mkdir -m 700 -- "$release_new_dir" &&
		aegis_forgejo_set_release_rights "$release_new_dir" 750 &&
		mv -T -- "$release_new_dir" "$release_token_dir"; then
		return 0
	fi
	aegis_forgejo_error "cannot make the folder $release_token_dir"
	return 1
}

aegis_forgejo_make_release_token() {
	release_token=$(aegis_forgejo_make_token "$release_user" \
		"aegis-release-$1" "$release_token_scope" "$release_scratch") ||
		return 1
	aegis_forgejo_write_file "$release_token_file" 640 \
		"$aegis_forgejo_admin_user:$release_gid" <<EOF || return 1
$release_token
EOF
	release_token=
	printf 'Created release token: %s\n' "$release_token_file"
}

aegis_forgejo_remove_release_tokens() {
	rm -rf -- "${aegis_forgejo_release_read_dir:?}" \
		"${aegis_forgejo_release_publish_dir:?}" && return 0
	aegis_forgejo_error 'cannot remove the release tokens'
	return 1
}

aegis_forgejo_describe_release_part() {
	case $1 in
		account) printf 'release account %s' "$release_user" ;;
		team) printf 'team %s of %s' "$release_team" "$release_org" ;;
		member)
			printf 'membership of %s in the team %s' "$release_user" \
				"$release_team"
			;;
	esac
}

aegis_forgejo_explain_foreign_release_part() {
	case $1 in
		account)
			aegis_forgejo_error "Forgejo already has another account or organization with the name $release_user: it stays unchanged (expected: mail address $release_mail, restricted, no administrator)"
			;;
		team)
			aegis_forgejo_error "the team $release_team of $release_org has other rights: it stays unchanged (expected: write access to packages and nothing else)"
			;;
	esac
}

aegis_forgejo_print_blocked_release_account() {
	printf 'Release account %s is suspended or not active in Forgejo\n' \
		"$release_user"
}

aegis_forgejo_setup_release_part() {
	release_state=$("aegis_forgejo_release_$1_state")
	if [ "$release_state" = missing ]; then
		"aegis_forgejo_make_release_$1" || return 1
		release_state=$("aegis_forgejo_release_$1_state")
	fi
	case $release_state in
		valid | blocked) return 0 ;;
		foreign) aegis_forgejo_explain_foreign_release_part "$1" ;;
		*)
			aegis_forgejo_error \
				"cannot verify the $(aegis_forgejo_describe_release_part "$1")"
			;;
	esac
	return 1
}

aegis_forgejo_setup_release_token() {
	aegis_forgejo_use_release_role "$1"
	aegis_forgejo_make_release_dir &&
		aegis_forgejo_set_release_rights "$release_token_dir" 750 || return 1
	release_state=$(aegis_forgejo_release_token_state)
	if [ "$release_state" = missing ]; then
		aegis_forgejo_make_release_token "$1" || return 1
		if aegis_forgejo_read_release_tokens; then
			release_state=$(aegis_forgejo_release_token_state)
		fi
	fi
	[ "$release_state" = valid ] || {
		aegis_forgejo_error "cannot verify the token in $release_token_file"
		return 1
	}
	aegis_forgejo_set_release_rights "$release_token_file" 640
}

aegis_forgejo_check_release_user() {
	release_group_status=0
	aegis_forgejo_find_release_group || release_group_status=$?
	case $release_group_status in
		0) ;;
		1)
			aegis_forgejo_remove_release_tokens || return 1
			printf 'No release account: this machine has no Linux user %s\n' \
				"$release_user"
			return 10
			;;
		3)
			aegis_forgejo_remove_release_tokens || true
			return 1
			;;
		*) return 1 ;;
	esac
}

aegis_forgejo_setup_release_account() {
	aegis_forgejo_setup_release_part account || return 1
	if [ "$release_state" = blocked ]; then
		aegis_forgejo_print_blocked_release_account
		return 0
	fi
	aegis_forgejo_setup_release_part team || return 1
	aegis_forgejo_read_release_team_id
	aegis_forgejo_setup_release_part member || return 1
	aegis_forgejo_read_release_tokens || {
		aegis_forgejo_error "cannot list the tokens of $release_user"
		return 1
	}
	aegis_forgejo_setup_release_token read &&
		aegis_forgejo_setup_release_token publish
}

aegis_forgejo_check_release_part() {
	release_state=$("aegis_forgejo_release_$1_state")
	case $release_state in
		valid) return 0 ;;
		unknown)
			printf 'unknown\n'
			return 1
			;;
		foreign) aegis_forgejo_explain_foreign_release_part "$1" ;;
		blocked) aegis_forgejo_print_blocked_release_account >&2 ;;
		*)
			aegis_forgejo_error \
				"missing $(aegis_forgejo_describe_release_part "$1")"
			;;
	esac
	printf 'invalid\n'
	return 1
}

aegis_forgejo_check_release_account() {
	aegis_forgejo_check_release_part account || return 0
	aegis_forgejo_check_release_part team || return 0
	aegis_forgejo_read_release_team_id
	aegis_forgejo_check_release_part member || return 0
	aegis_forgejo_read_release_tokens || {
		printf 'unknown\n'
		return 0
	}
	for release_role in read publish; do
		aegis_forgejo_use_release_role "$release_role"
		if ! aegis_forgejo_has_release_rights "$release_token_dir" 750 ||
			! aegis_forgejo_has_release_rights "$release_token_file" 640; then
			aegis_forgejo_error "missing or with other rights: $release_token_file"
			printf 'invalid\n'
			return 0
		fi
		release_state=$(aegis_forgejo_release_token_state)
		[ "$release_state" = valid ] || {
			aegis_forgejo_error "not a token of $release_user: $release_token_file"
			printf 'invalid\n'
			return 0
		}
	done
	printf 'valid\n'
}
