#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

for needed_file in "$aegis_forgejo_template_file" \
	"$aegis_forgejo_example_file"; do
	[ -r "$needed_file" ] || aegis_forgejo_fail "missing $needed_file"
done
"$aegis_forgejo_library_dir/instance-file.sh" || exit 1
aegis_forgejo_load_core_instance || exit 1
systemd-tmpfiles --create "$aegis_forgejo_tmpfiles_file" ||
	aegis_forgejo_fail "cannot apply $aegis_forgejo_tmpfiles_file"
"$aegis_forgejo_library_dir/secrets.sh" || exit 1
"$aegis_forgejo_library_dir/render-app-ini.sh" || exit 1
"$aegis_forgejo_library_dir/hosts-line.sh" || exit 1
