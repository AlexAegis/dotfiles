#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu
umask 077

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

if [ "$#" -ne 1 ]; then
	printf 'Usage: export.sh <directory>\n' >&2
	exit 2
fi
case $1 in
	'' | -*)
		printf 'Usage: export.sh <directory>\n' >&2
		exit 2
		;;
esac
output_dir=$1

export_scratch=$(mktemp -d) ||
	aegis_forgejo_fail 'cannot create temporary directory'
cleanup_export() {
	aegis_forgejo_discard_pending_file
	rm -rf -- "${export_scratch:?}"
}
trap 'trap "" HUP INT TERM; cleanup_export' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

aegis_forgejo_load_instance || exit 1
admin_name=$(aegis_forgejo_require_instance_value ADMIN_NAME) || exit 1
package_owner=$(aegis_forgejo_require_instance_value PACKAGE_OWNER) || exit 1

token_file=$export_scratch/api-token
resp_file=$export_scratch/api-response
if [ "$(aegis_forgejo_check_api_credential "$admin_name" \
	"$token_file" "$resp_file")" != valid ]; then
	aegis_forgejo_fail "API credential is not valid: $aegis_forgejo_api_cred_file"
fi

base_url=$(aegis_forgejo_local_base_url) || exit 1
python3 -I "$aegis_forgejo_library_dir/export.py" \
	"$base_url" "$package_owner" "$output_dir" <"$token_file"
