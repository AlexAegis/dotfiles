#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu
umask 077

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"
# shellcheck source=password-lib.sh
. "$aegis_forgejo_library_dir/password-lib.sh"

[ "$#" -eq 0 ] || {
	printf 'Usage: password.sh\n' >&2
	exit 2
}

[ -t 0 ] || aegis_forgejo_fail 'password requires a terminal'

pw_scratch=$(mktemp -d) ||
	aegis_forgejo_fail 'cannot create temporary directory'
cleanup_password() {
	aegis_forgejo_restore_tty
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

aegis_forgejo_prompt_admin_password "$admin_name" 0 "$pw_file" || exit 1
aegis_forgejo_patch_admin_password "$admin_name" "$token_file" \
	"$pw_file" "$req_file" "$resp_file" || exit 1

printf 'Updated password for %s.\n' "$admin_name"
