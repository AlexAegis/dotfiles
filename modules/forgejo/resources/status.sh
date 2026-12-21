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

path_has_mode_and_owner() {
	check_type=$1
	check_path=$2
	expected_mode=$3
	if [ "$check_type" = d ]; then
		[ -d "$check_path" ] && [ ! -L "$check_path" ] || return 1
	else
		[ -f "$check_path" ] && [ ! -L "$check_path" ] || return 1
	fi
	actual_meta=$(stat -c '%a %U:%G' -- "$check_path" 2>/dev/null) || return 1
	[ "$actual_meta" = "$expected_mode $aegis_forgejo_admin_owner" ]
}

check_archives() {
	backup_dir=$1
	path_has_mode_and_owner d "$backup_dir" 700 || {
		aegis_forgejo_error \
			"backup directory must be mode 700 owned by $aegis_forgejo_admin_owner: $backup_dir"
		return 1
	}
	archive_pattern='forgejo-[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]T[0-9][0-9][0-9][0-9][0-9][0-9]Z.tar.zst'
	if ! raw_archives=$(LC_ALL=C find "$backup_dir" -maxdepth 1 -name "$archive_pattern" -printf '%f\n'); then
		aegis_forgejo_error "cannot list backup directory: $backup_dir"
		return 1
	fi
	archive_count=0
	archive_faults=0
	if [ -n "$raw_archives" ]; then
		while IFS= read -r archive_name; do
			[ -n "$archive_name" ] || continue
			archive_count=$((archive_count + 1))
			archive_path=$backup_dir/$archive_name
			if ! path_has_mode_and_owner f "$archive_path" 600; then
				aegis_forgejo_error \
					"archive must be mode 600 owned by $aegis_forgejo_admin_owner: $archive_path"
				archive_faults=$((archive_faults + 1))
			fi
		done <<EOF
$raw_archives
EOF
	fi
	if [ "$archive_count" -eq 0 ]; then
		aegis_forgejo_error "no backup archive found in $backup_dir"
		return 1
	fi
	[ "$archive_faults" -eq 0 ]
}

if aegis_forgejo_load_instance; then
	instance_state=valid
else
	instance_state=invalid
fi
report "$instance_state" "instance config $aegis_forgejo_instance_file"
for unset_key in $aegis_forgejo_unset_keys; do
	report 'not set' "instance config $unset_key"
done
report_check "state directory $aegis_forgejo_state_dir" \
	path_has_mode_and_owner d "$aegis_forgejo_state_dir" 755
report_check "lock file $aegis_forgejo_lock_file" \
	path_has_mode_and_owner f "$aegis_forgejo_lock_file" 600
report_check "secrets $aegis_forgejo_secrets_dir" \
	"$aegis_forgejo_library_dir/secrets.sh" --check
report_instance_check "app.ini $aegis_forgejo_app_ini" \
	"$aegis_forgejo_library_dir/render-app-ini.sh" --check
report_instance_check "hosts entry $aegis_forgejo_hosts_file" \
	"$aegis_forgejo_library_dir/hosts-line.sh" --check
if [ "$instance_state" != valid ]; then
	report unknown archives
else
	backup_dir_raw=$(aegis_forgejo_instance_value BACKUP_DIR)
	if [ -z "$backup_dir_raw" ]; then
		report 'not set' archives
	else
		backup_dir_resolved=$(aegis_forgejo_resolved_dir "$backup_dir_raw")
		report_check "archives $backup_dir_resolved" \
			check_archives "$backup_dir_resolved"
	fi
fi
report_check "installed files $aegis_forgejo_checksums_file" \
	sha256sum --check --quiet --strict "$aegis_forgejo_checksums_file"
if [ -r "$aegis_forgejo_units_file" ]; then
	while read -r unit_name unit_enabling unit_stamp _; do
		if [ "$unit_enabling" = enable ]; then
			report_check "unit $unit_name" unit_is_enabled_and_active "$unit_name"
		fi
		if [ -n "${unit_stamp:-}" ] && [ "$unit_stamp" != - ]; then
			stamp_path=$(aegis_forgejo_stamp_file "$unit_stamp")
			report_check "stamp $unit_stamp $stamp_path" \
				aegis_forgejo_stamp_is_fresh "$unit_stamp"
		fi
	done <"$aegis_forgejo_units_file"
else
	report invalid "unit list $aegis_forgejo_units_file"
fi

[ "$not_valid_count" -eq 0 ]
