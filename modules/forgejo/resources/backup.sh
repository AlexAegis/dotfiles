#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu
umask 077

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

temp_archive=
backup_stopped_service=0

resume_stopped_service() {
	[ "$backup_stopped_service" -eq 1 ] || return 0
	backup_stopped_service=0
	if systemctl is-enabled --quiet "$aegis_forgejo_service_unit"; then
		systemctl start "$aegis_forgejo_service_unit" || return 1
	fi
	return 0
}

cleanup_backup() {
	aegis_forgejo_discard_pending_file
	[ -z "$temp_archive" ] || rm -f -- "$temp_archive"
	temp_archive=
	resume_stopped_service ||
		aegis_forgejo_error "cannot start $aegis_forgejo_service_unit"
}

trap 'trap "" HUP INT TERM; cleanup_backup' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

aegis_forgejo_wait_lock || exit 1
aegis_forgejo_load_instance || exit 1
backup_dir=$(aegis_forgejo_require_instance_value BACKUP_DIR) || exit 1
backup_keep=$(aegis_forgejo_require_instance_value BACKUP_KEEP) || exit 1
backup_dir=$(aegis_forgejo_resolved_dir "$backup_dir") ||
	aegis_forgejo_fail "invalid backup directory: $backup_dir"

for saved_dir in "$aegis_forgejo_work_dir" "$aegis_forgejo_config_dir" \
	"$aegis_forgejo_instance_dir"; do
	[ -d "$saved_dir" ] || aegis_forgejo_fail "missing $saved_dir"
done

chown "$aegis_forgejo_admin_owner" -- "$backup_dir" ||
	aegis_forgejo_fail "cannot set owner on $backup_dir"
chmod 700 -- "$backup_dir" ||
	aegis_forgejo_fail "cannot set permissions on $backup_dir"

find "$backup_dir" -maxdepth 1 -type f -name '.forgejo-*.tar.zst.tmp.*' \
	-exec rm -f -- {} +

stamp=$(date -u +%Y%m%dT%H%M%SZ)
final_archive=$backup_dir/forgejo-$stamp.tar.zst
if [ -e "$final_archive" ]; then
	sleep 1
	stamp=$(date -u +%Y%m%dT%H%M%SZ)
	final_archive=$backup_dir/forgejo-$stamp.tar.zst
fi
[ ! -e "$final_archive" ] ||
	aegis_forgejo_fail "backup archive already exists: $final_archive"

backup_stopped_service=1
systemctl stop "$aegis_forgejo_service_unit" ||
	aegis_forgejo_fail "cannot stop $aegis_forgejo_service_unit"

temp_archive=$(mktemp "$backup_dir/.forgejo-$stamp.tar.zst.tmp.XXXXXX") ||
	aegis_forgejo_fail "cannot create temporary archive in $backup_dir"
tar --force-local -I zstd -cf "$temp_archive" -C "${aegis_forgejo_root_dir:-/}" \
	var/lib/forgejo etc/forgejo etc/aegis-forgejo ||
	aegis_forgejo_fail "cannot create archive $temp_archive"
"$aegis_forgejo_library_dir/restore.sh" --check-archive "$temp_archive" ||
	exit 1
chown "$aegis_forgejo_admin_owner" -- "$temp_archive" ||
	aegis_forgejo_fail "cannot set owner on $temp_archive"
chmod 600 -- "$temp_archive" ||
	aegis_forgejo_fail "cannot set permissions on $temp_archive"
mv -f -- "$temp_archive" "$final_archive" ||
	aegis_forgejo_fail "cannot finalize archive $final_archive"
temp_archive=

resume_stopped_service ||
	aegis_forgejo_fail "cannot start $aegis_forgejo_service_unit"

raw_archives=$(LC_ALL=C find "$backup_dir" -maxdepth 1 -type f \
	-name 'forgejo-[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]T[0-9][0-9][0-9][0-9][0-9][0-9]Z.tar.zst' \
	-printf '%f\n') ||
	aegis_forgejo_fail "cannot list backup directory: $backup_dir"
archive_list=$(printf '%s\n' "$raw_archives" | LC_ALL=C sort) ||
	aegis_forgejo_fail "cannot sort backup archives in $backup_dir"
archive_count=$(printf '%s\n' "$archive_list" | grep -c . || true)
if [ "$archive_count" -gt "$backup_keep" ]; then
	remove_count=$((archive_count - backup_keep))
	printf '%s\n' "$archive_list" | head -n "$remove_count" |
		while IFS= read -r old_archive; do
			[ -n "$old_archive" ] || continue
			rm -f -- "$backup_dir/$old_archive"
		done
fi

printf 'Created backup: %s\n' "$final_archive"
