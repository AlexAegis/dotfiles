#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu
umask 077

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

[ "$#" -eq 0 ] || {
	printf 'Usage: password.sh\n' >&2
	exit 2
}

[ -t 0 ] || aegis_forgejo_fail 'password requires a terminal'

pw_scratch=$(mktemp -d) ||
	aegis_forgejo_fail 'cannot create temporary directory'
saved_tty=
cleanup_password() {
	if [ -n "$saved_tty" ]; then
		stty "$saved_tty" 2>/dev/null || true
		saved_tty=
	fi
	aegis_forgejo_discard_pending_file
	rm -rf -- "${pw_scratch:?}"
}
trap 'trap "" HUP INT TERM; cleanup_password' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

aegis_forgejo_load_instance || exit 1
admin_name=$(aegis_forgejo_require_instance_value ADMIN_NAME) || exit 1

token_file=$pw_scratch/api-token
resp_file=$pw_scratch/api-response
pw_file=$pw_scratch/new-password
req_file=$pw_scratch/api-request

if [ "$(aegis_forgejo_check_api_credential "$admin_name" \
	"$token_file" "$resp_file")" != valid ]; then
	aegis_forgejo_fail "API credential is not valid: $aegis_forgejo_api_cred_file"
fi

saved_tty=$(stty -g) || aegis_forgejo_fail 'cannot read terminal settings'
stty -echo || aegis_forgejo_fail 'cannot disable terminal echo'
printf 'New password for %s: ' "$admin_name" >&2
if ! IFS= read -r first_password; then
	printf '\n' >&2
	aegis_forgejo_fail 'aborted reading password'
fi
printf '\nConfirm password for %s: ' "$admin_name" >&2
if ! IFS= read -r second_password; then
	printf '\n' >&2
	aegis_forgejo_fail 'aborted reading password confirmation'
fi
printf '\n' >&2
stty "$saved_tty" 2>/dev/null || true
saved_tty=

first_password=${first_password%"$(printf '\r')"}
second_password=${second_password%"$(printf '\r')"}

[ -n "$first_password" ] || aegis_forgejo_fail 'password must not be empty'
[ "$first_password" = "$second_password" ] ||
	aegis_forgejo_fail 'passwords do not match'

printf '%s' "$first_password" >"$pw_file"
first_password=
second_password=

jq -n --rawfile password "$pw_file" '{password: $password}' >"$req_file" ||
	aegis_forgejo_fail 'cannot encode password request'
rm -f -- "$pw_file"

if ! patch_code=$(aegis_forgejo_api_request PATCH \
	"/api/v1/admin/users/$admin_name" "$token_file" "$req_file" "$resp_file"); then
	aegis_forgejo_fail "cannot update password for $admin_name"
fi
[ "$patch_code" = 200 ] ||
	aegis_forgejo_fail "cannot update password for $admin_name (HTTP $patch_code)"

printf 'Updated password for %s.\n' "$admin_name"
