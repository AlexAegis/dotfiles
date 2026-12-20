#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

not_valid_count=0

report() {
	printf '%s: %s\n' "$1" "$2"
	[ "$1" = valid ] || not_valid_count=$((not_valid_count + 1))
}

report_check() {
	artifact=$1
	shift
	if "$@" >&2 </dev/null; then
		report valid "$artifact"
	else
		report invalid "$artifact"
	fi
}

report_instance_check() {
	if [ "$instance_state" = valid ]; then
		report_check "$@"
	else
		report unknown "$1"
	fi
}

unit_is_enabled_and_active() {
	systemctl is-enabled --quiet "$1" && systemctl is-active --quiet "$1"
}

if aegis_forgejo_load_instance; then
	instance_state=valid
else
	instance_state=invalid
fi
report "$instance_state" "instance values $aegis_forgejo_instance_file"
report_check "state folder $aegis_forgejo_state_dir" \
	test -d "$aegis_forgejo_state_dir"
report_check "lock file $aegis_forgejo_lock_file" \
	test -f "$aegis_forgejo_lock_file"
report_check "secret files $aegis_forgejo_secrets_dir" \
	"$aegis_forgejo_library_dir/secrets.sh" --check
report_instance_check "configuration $aegis_forgejo_app_ini" \
	"$aegis_forgejo_library_dir/render-app-ini.sh" --check
report_instance_check "hosts line $aegis_forgejo_hosts_file" \
	"$aegis_forgejo_library_dir/hosts-line.sh" --check
report_check "installed files $aegis_forgejo_checksums_file" \
	sha256sum --check --quiet --strict "$aegis_forgejo_checksums_file"
if [ -r "$aegis_forgejo_units_file" ]; then
	while read -r unit_name unit_enabling _; do
		[ "$unit_enabling" = enable ] || continue
		report_check "unit $unit_name" unit_is_enabled_and_active "$unit_name"
	done <"$aegis_forgejo_units_file"
else
	report invalid "unit list $aegis_forgejo_units_file"
fi

[ "$not_valid_count" -eq 0 ]
