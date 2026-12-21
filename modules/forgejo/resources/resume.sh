#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

systemctl is-enabled --quiet "$aegis_forgejo_service_unit" || exit 0
aegis_forgejo_open_lock_fd || exit 1
wait_deadline=$(($(date +%s) + aegis_forgejo_lock_wait_seconds))
while :; do
	flock_status=0
	flock -E 75 -w 1 "$aegis_forgejo_lock_fd" || flock_status=$?
	case $flock_status in
		0) break ;;
		75) ;;
		*)
			aegis_forgejo_fail \
				"cannot lock $aegis_forgejo_lock_file (flock exit $flock_status)"
			;;
	esac
	systemctl is-enabled --quiet "$aegis_forgejo_service_unit" || exit 0
	[ "$(date +%s)" -lt "$wait_deadline" ] ||
		aegis_forgejo_fail \
			"lock wait timed out after ${aegis_forgejo_lock_wait_seconds}s: $aegis_forgejo_lock_file"
done

if systemctl is-enabled --quiet "$aegis_forgejo_service_unit"; then
	systemctl start "$aegis_forgejo_service_unit" ||
		aegis_forgejo_fail "cannot start $aegis_forgejo_service_unit"
fi
