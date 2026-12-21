#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

if [ "$#" -ne 1 ] || ! aegis_forgejo_matches "$1" '[a-z0-9-]+'; then
	printf 'Usage: write-stamp.sh <name>\n' >&2
	exit 2
fi

install -d -m 755 -o "$aegis_forgejo_admin_user" \
	-g "$aegis_forgejo_admin_group" -- "$aegis_forgejo_state_dir"
stamp_path=$(aegis_forgejo_stamp_file "$1")
stamp_time=$(date -u +%Y-%m-%dT%H:%M:%SZ)
printf '%s\n' "$stamp_time" |
	aegis_forgejo_write_file "$stamp_path" 644 "$aegis_forgejo_admin_owner"
