#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu
umask 077

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

[ "$#" -eq 1 ] || {
	printf 'Usage: token.sh <publish|read>\n' >&2
	exit 2
}

role=$1
case $role in
	publish) token_scope=write:package ;;
	read) token_scope=read:package ;;
	*)
		printf 'Usage: token.sh <publish|read>\n' >&2
		exit 2
		;;
esac

token_scratch=$(mktemp -d) ||
	aegis_forgejo_fail 'cannot create temporary directory'
cleanup_token() {
	aegis_forgejo_discard_pending_file
	rm -rf -- "${token_scratch:?}"
}
trap 'trap "" HUP INT TERM; cleanup_token' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

"$aegis_forgejo_library_dir/instance-file.sh" --check ||
	aegis_forgejo_fail 'invalid configuration: run aegis-forgejo configure first'
aegis_forgejo_load_instance || exit 1
"$aegis_forgejo_library_dir/render-app-ini.sh" --check ||
	aegis_forgejo_fail 'invalid configuration: run aegis-forgejo configure first'
"$aegis_forgejo_library_dir/secrets.sh" --check ||
	aegis_forgejo_fail 'invalid configuration: run aegis-forgejo configure first'

admin_name=$(aegis_forgejo_require_instance_value ADMIN_NAME) || exit 1
if [ "$(aegis_forgejo_check_admin_user "$admin_name")" != valid ]; then
	aegis_forgejo_fail "admin user is not valid: $admin_name"
fi

token_nonce=$(od -An -tx1 -N4 /dev/urandom | tr -d ' \n')
token_name=aegis-$role-$(date -u +%Y%m%dT%H%M%SZ)-$token_nonce
if ! aegis_forgejo_run_cli admin user generate-access-token \
	--username "$admin_name" --token-name "$token_name" \
	--scopes "$token_scope" --raw \
	>"$token_scratch/raw-token" 2>"$token_scratch/cli-stderr"; then
	cat "$token_scratch/cli-stderr" >&2 || true
	aegis_forgejo_fail "cannot generate $role token for $admin_name"
fi

new_token=$(awk 'NF { line = $0 } END { print line }' \
	"$token_scratch/raw-token" | tr -d '\r')
aegis_forgejo_valid_token "$new_token" ||
	aegis_forgejo_fail 'generated token has unexpected format'
printf '%s\n' "$new_token"
