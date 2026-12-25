#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu
umask 077

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"
# shellcheck source=github-lib.sh
. "$aegis_forgejo_library_dir/github-lib.sh"
# shellcheck source=release-account-lib.sh
. "$aegis_forgejo_library_dir/release-account-lib.sh"

status_scratch=$(mktemp -d) ||
	aegis_forgejo_fail 'cannot create temporary directory'
cleanup_status() {
	aegis_forgejo_discard_pending_file
	rm -rf -- "${status_scratch:?}"
}
trap 'trap "" HUP INT TERM; cleanup_status' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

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

report_org_status() {
	org_label=$1
	org_key=$2
	if [ "$instance_state" != valid ]; then
		report unknown "$org_label"
		return 0
	fi
	org_target=$(aegis_forgejo_instance_value "$org_key")
	if [ -z "$org_target" ]; then
		report 'not set' "$org_label"
		return 0
	fi
	if [ "$api_cred_state" != valid ]; then
		report unknown "$org_label $org_target"
		return 0
	fi
	org_state=$(aegis_forgejo_check_org "$org_target" "$token_file" "$resp_file")
	case $org_state in
		valid) report valid "$org_label $org_target" ;;
		invalid | not_private) report invalid "$org_label $org_target" ;;
		*) report unknown "$org_label $org_target" ;;
	esac
}

report_release_account() {
	if [ "$instance_state" != valid ]; then
		report unknown 'release account'
		return 0
	fi
	release_user=$(aegis_forgejo_instance_value RELEASE_USER)
	if [ -z "$release_user" ]; then
		report 'not set' 'release account'
		return 0
	fi
	aegis_forgejo_use_release_account "$release_user" \
		"$(aegis_forgejo_instance_value PACKAGE_OWNER)" \
		"$token_file" "$status_scratch"
	release_group_status=0
	aegis_forgejo_find_release_group || release_group_status=$?
	case $release_group_status in
		0) ;;
		1) return 0 ;;
		2)
			report unknown "release account $release_user"
			return 0
			;;
		*)
			report invalid "release account $release_user"
			return 0
			;;
	esac
	if [ "$api_cred_state" != valid ] || [ -z "$release_org" ]; then
		report unknown "release account $release_user"
		return 0
	fi
	report "$(aegis_forgejo_check_release_account)" \
		"release account $release_user"
}

if "$aegis_forgejo_library_dir/instance-file.sh" --check >&2 </dev/null &&
	aegis_forgejo_load_instance; then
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
report_instance_check 'route forgejo' \
	"$aegis_forgejo_library_dir/route.sh" --check

token_file=$status_scratch/api-token
resp_file=$status_scratch/api-response
api_cred_state=unknown
if [ "$instance_state" != valid ]; then
	report unknown 'admin user'
	report unknown "api credential $aegis_forgejo_api_cred_file"
else
	admin_name=$(aegis_forgejo_instance_value ADMIN_NAME)
	if [ -z "$admin_name" ]; then
		report 'not set' 'admin user'
		report 'not set' "api credential $aegis_forgejo_api_cred_file"
	else
		api_cred_state=$(aegis_forgejo_check_api_credential "$admin_name" \
			"$token_file" "$resp_file" credstore)
		if [ "$api_cred_state" = valid ] &&
			jq -e '.is_admin == true' "$resp_file" >/dev/null 2>&1; then
			admin_state=valid
		else
			admin_state=$(aegis_forgejo_check_admin_user_readonly \
				"$admin_name" "$status_scratch")
		fi
		report "$admin_state" "admin user $admin_name"
		report "$api_cred_state" "api credential $aegis_forgejo_api_cred_file"
	fi
fi
report_org_status 'package owner' PACKAGE_OWNER
report_org_status 'mirror owner' MIRROR_OWNER
report_release_account
report "$(aegis_forgejo_check_github_credential \
	"$status_scratch/github-token" "$resp_file")" \
	"github credential $aegis_forgejo_github_cred_file"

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
