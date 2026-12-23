#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

restore_mode=0
case $# in
	0) ;;
	1)
		if [ "$1" = --restore ]; then
			restore_mode=1
		else
			printf 'Usage: configure.sh [--restore]\n' >&2
			exit 2
		fi
		;;
	*)
		printf 'Usage: configure.sh [--restore]\n' >&2
		exit 2
		;;
esac

for needed_file in "$aegis_forgejo_template_file" \
	"$aegis_forgejo_example_file"; do
	[ -r "$needed_file" ] || aegis_forgejo_fail "missing $needed_file"
done
"$aegis_forgejo_library_dir/instance-file.sh" || exit 1
aegis_forgejo_load_core_instance || exit 1

if [ "$restore_mode" -eq 0 ]; then
	backup_dir=$(aegis_forgejo_instance_value BACKUP_DIR)
	if [ -n "$backup_dir" ]; then
		backup_fault=$(aegis_forgejo_backup_dir_path_fault "$backup_dir")
		[ -z "$backup_fault" ] ||
			aegis_forgejo_fail "BACKUP_DIR $backup_fault: $backup_dir"
		backup_dir=$(aegis_forgejo_strip_trailing_slashes "$backup_dir")
		if [ ! -d "$backup_dir" ]; then
			(umask 022 && mkdir -p -- "$(dirname -- "$backup_dir")") ||
				aegis_forgejo_fail "cannot create parent of $backup_dir"
			install -d -m 700 -o "$aegis_forgejo_admin_user" \
				-g "$aegis_forgejo_admin_group" -- "$backup_dir" ||
				aegis_forgejo_fail "cannot create $backup_dir"
		else
			chown "$aegis_forgejo_admin_owner" -- "$backup_dir" ||
				aegis_forgejo_fail "cannot set owner on $backup_dir"
			chmod 700 -- "$backup_dir" ||
				aegis_forgejo_fail "cannot set permissions on $backup_dir"
		fi
		backup_fault=$(aegis_forgejo_backup_dir_fault "$backup_dir")
		[ -z "$backup_fault" ] ||
			aegis_forgejo_fail "BACKUP_DIR $backup_fault: $backup_dir"
	fi
fi

systemd-tmpfiles --create "$aegis_forgejo_tmpfiles_file" ||
	aegis_forgejo_fail "cannot apply $aegis_forgejo_tmpfiles_file"
"$aegis_forgejo_library_dir/secrets.sh" || exit 1
"$aegis_forgejo_library_dir/render-app-ini.sh" || exit 1
"$aegis_forgejo_library_dir/hosts-line.sh" || exit 1
[ "$restore_mode" -eq 1 ] || "$aegis_forgejo_library_dir/route.sh" || exit 1
