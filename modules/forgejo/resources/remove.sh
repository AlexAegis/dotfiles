#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

aegis_forgejo_take_lock || exit 1

units_file=$aegis_forgejo_units_file
[ -r "$units_file" ] || units_file=$aegis_forgejo_library_dir/units

stop_unit_entry() {
	unit_name=$1
	unit_enabling=$2
	load_state=$(systemctl show -p LoadState --value "$unit_name" </dev/null) ||
		aegis_forgejo_fail "cannot read LoadState for $unit_name"
	[ "$load_state" != not-found ] || return 0
	if [ "$unit_enabling" = enable ]; then
		systemctl disable --now "$unit_name" </dev/null ||
			aegis_forgejo_fail \
				"cannot stop and disable $unit_name (no files removed)"
	else
		systemctl stop "$unit_name" </dev/null ||
			aegis_forgejo_fail "cannot stop $unit_name (no files removed)"
	fi
}

for pass in timers enabled static; do
	while read -r unit_name unit_enabling _; do
		[ -n "$unit_name" ] || continue
		enabling=${unit_enabling:-enable}
		case $pass:$unit_name:$enabling in
			timers:*.timer:*)
				stop_unit_entry "$unit_name" "$enabling"
				;;
			enabled:*.timer:* | static:*.timer:*) ;;
			enabled:*:enable)
				stop_unit_entry "$unit_name" "$enabling"
				;;
			static:*:enable) ;;
			static:*:*)
				stop_unit_entry "$unit_name" "$enabling"
				;;
		esac
	done <"$units_file"
done

sh "$aegis_forgejo_library_dir/hosts-line.sh" --remove
sh "$aegis_forgejo_library_dir/route.sh" --remove
sh "$aegis_forgejo_library_dir/manifest.sh" remove
systemctl daemon-reload || aegis_forgejo_error 'cannot reload systemd units'
[ ! -d "$aegis_forgejo_state_dir" ] ||
	rmdir --ignore-fail-on-non-empty -- "$aegis_forgejo_state_dir"

printf 'Kept:\n'
printf '  %s\n' "$aegis_forgejo_work_dir" "$aegis_forgejo_config_dir" \
	"$aegis_forgejo_instance_file"
if [ -e "$aegis_forgejo_instance_local_file" ] ||
	[ -L "$aegis_forgejo_instance_local_file" ]; then
	printf '  %s\n' "$aegis_forgejo_instance_local_file"
fi
printf '  %s\n' "$aegis_forgejo_api_cred_file" \
	"$aegis_forgejo_github_cred_file" \
	'backup archives' \
	'forgejo, libnotify, jq, cocogitto and release-plz packages' \
	'user npm and cargo tokens'

caller_home=${HOME:-}
if [ -n "${SUDO_USER:-}" ]; then
	caller_home=$(getent passwd "$SUDO_USER" | cut -d: -f6)
fi
aegis_forgejo_print_kept_token_files "${XDG_CONFIG_HOME:-$caller_home/.config}"
