# shellcheck shell=sh

aegis_forgejo_saved_tty=

aegis_forgejo_restore_tty() {
	if [ -n "$aegis_forgejo_saved_tty" ]; then
		stty "$aegis_forgejo_saved_tty" 2>/dev/null || true
		aegis_forgejo_saved_tty=
	fi
}

aegis_forgejo_prompt_admin_password() {
	pw_admin=$1
	pw_allow_empty=$2
	pw_out_file=$3
	while :; do
		aegis_forgejo_saved_tty=$(stty -g) || {
			aegis_forgejo_error 'cannot read terminal settings'
			return 1
		}
		stty -echo || {
			aegis_forgejo_restore_tty
			aegis_forgejo_error 'cannot disable terminal echo'
			return 1
		}
		if [ "$pw_allow_empty" -eq 1 ]; then
			printf 'New password for %s (Enter to keep random): ' "$pw_admin" >&2
		else
			printf 'New password for %s: ' "$pw_admin" >&2
		fi
		if ! IFS= read -r pw_first; then
			printf '\n' >&2
			aegis_forgejo_restore_tty
			aegis_forgejo_error 'aborted reading password'
			return 1
		fi
		pw_first=${pw_first%"$(printf '\r')"}
		if [ -z "$pw_first" ] && [ "$pw_allow_empty" -eq 1 ]; then
			printf '\n' >&2
			aegis_forgejo_restore_tty
			pw_first=
			return 10
		fi
		printf '\nConfirm password for %s: ' "$pw_admin" >&2
		if ! IFS= read -r pw_second; then
			printf '\n' >&2
			aegis_forgejo_restore_tty
			pw_first=
			aegis_forgejo_error 'aborted reading password confirmation'
			return 1
		fi
		printf '\n' >&2
		aegis_forgejo_restore_tty
		pw_second=${pw_second%"$(printf '\r')"}
		if [ -z "$pw_first" ]; then
			pw_first=
			pw_second=
			aegis_forgejo_error 'password must not be empty'
			return 1
		fi
		if [ "$pw_first" != "$pw_second" ]; then
			pw_first=
			pw_second=
			if [ "$pw_allow_empty" -eq 1 ]; then
				printf 'Passwords do not match. Try again, or press Enter to keep random password.\n' >&2
				continue
			fi
			aegis_forgejo_error 'passwords do not match'
			return 1
		fi
		if ! (umask 077 && printf '%s' "$pw_first" >"$pw_out_file"); then
			pw_first=
			pw_second=
			aegis_forgejo_error 'cannot write temporary password file'
			return 1
		fi
		pw_first=
		pw_second=
		return 0
	done
}

aegis_forgejo_patch_admin_password() {
	patch_admin=$1
	patch_token_file=$2
	patch_pw_file=$3
	patch_req_file=$4
	patch_resp_file=$5
	if ! jq -n --rawfile password "$patch_pw_file" '{password: $password}' \
		>"$patch_req_file"; then
		rm -f -- "$patch_pw_file" "$patch_req_file"
		aegis_forgejo_error 'cannot encode password request'
		return 1
	fi
	rm -f -- "$patch_pw_file"
	patch_api_rc=0
	patch_code=$(aegis_forgejo_api_request PATCH \
		"/api/v1/admin/users/$patch_admin" \
		"$patch_token_file" "$patch_req_file" "$patch_resp_file") || patch_api_rc=$?
	rm -f -- "$patch_req_file"
	if [ "$patch_api_rc" -ne 0 ]; then
		aegis_forgejo_error "cannot update password for $patch_admin"
		return 1
	fi
	if [ "$patch_code" != 200 ]; then
		patch_msg=$(jq -r \
			'if type == "object" and (.message | type) == "string" then .message else empty end' \
			"$patch_resp_file" 2>/dev/null || true)
		if [ -n "$patch_msg" ]; then
			aegis_forgejo_error \
				"cannot update password for $patch_admin (HTTP $patch_code): $patch_msg"
		else
			aegis_forgejo_error \
				"cannot update password for $patch_admin (HTTP $patch_code)"
		fi
		case $patch_code in
			400 | 422) return 20 ;;
			*) return 1 ;;
		esac
	fi
	return 0
}
