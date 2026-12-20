#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

aegis_forgejo_take_lock || exit 1

units_file=$aegis_forgejo_units_file
[ -r "$units_file" ] || units_file=$aegis_forgejo_library_dir/units

while read -r unit_name _; do
	[ -n "$unit_name" ] || continue
	load_state=$(systemctl show -p LoadState --value "$unit_name" </dev/null) ||
		aegis_forgejo_fail "cannot read the state of $unit_name"
	[ "$load_state" != not-found ] || continue
	systemctl disable --now "$unit_name" </dev/null ||
		aegis_forgejo_fail \
			"cannot stop and disable $unit_name, no file removed"
done <"$units_file"

sh "$aegis_forgejo_library_dir/hosts-line.sh" --remove
sh "$aegis_forgejo_library_dir/manifest.sh" remove
[ ! -d "$aegis_forgejo_state_dir" ] ||
	rmdir --ignore-fail-on-non-empty -- "$aegis_forgejo_state_dir"

printf 'Kept:\n'
printf '  %s\n' "$aegis_forgejo_work_dir" "$aegis_forgejo_config_dir" \
	"$aegis_forgejo_instance_file" 'the forgejo package'
