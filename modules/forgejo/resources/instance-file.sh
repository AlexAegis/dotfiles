#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

[ ! -e "$aegis_forgejo_instance_file" ] || exit 0

[ -r "$aegis_forgejo_example_file" ] ||
	aegis_forgejo_fail "missing $aegis_forgejo_example_file"

install -d -m 755 -o "$aegis_forgejo_admin_user" \
	-g "$aegis_forgejo_admin_group" -- "$aegis_forgejo_instance_dir"
aegis_forgejo_write_file "$aegis_forgejo_instance_file" 644 \
	"$aegis_forgejo_admin_owner" <"$aegis_forgejo_example_file" || exit 1
printf 'Created %s\n' "$aegis_forgejo_instance_file"
