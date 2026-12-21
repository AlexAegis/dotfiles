#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

case ${1:-} in
	enable)
		[ "$#" -eq 1 ] || {
			printf 'Usage: health-timer.sh enable|disable\n' >&2
			exit 2
		}
		for user_unit in "$aegis_forgejo_health_service_unit" \
			"$aegis_forgejo_health_timer_unit"; do
			unit_path=$aegis_forgejo_user_units_dir/$user_unit
			[ -f "$unit_path" ] || aegis_forgejo_fail "missing $unit_path"
		done
		systemctl --user daemon-reload ||
			aegis_forgejo_fail 'cannot reload user systemd units'
		systemctl --user enable --now "$aegis_forgejo_health_timer_unit" ||
			aegis_forgejo_fail \
				"cannot enable and start $aegis_forgejo_health_timer_unit"
		;;
	disable)
		[ "$#" -eq 1 ] || {
			printf 'Usage: health-timer.sh enable|disable\n' >&2
			exit 2
		}
		timer_load=$(systemctl --user show -p LoadState --value \
			"$aegis_forgejo_health_timer_unit" </dev/null) ||
			aegis_forgejo_fail \
				"cannot read LoadState for $aegis_forgejo_health_timer_unit"
		if [ "$timer_load" != not-found ]; then
			systemctl --user disable --now "$aegis_forgejo_health_timer_unit" \
				</dev/null ||
				aegis_forgejo_fail \
					"cannot stop and disable $aegis_forgejo_health_timer_unit"
		fi
		service_load=$(systemctl --user show -p LoadState --value \
			"$aegis_forgejo_health_service_unit" </dev/null) ||
			aegis_forgejo_fail \
				"cannot read LoadState for $aegis_forgejo_health_service_unit"
		if [ "$service_load" != not-found ]; then
			systemctl --user stop "$aegis_forgejo_health_service_unit" \
				</dev/null ||
				aegis_forgejo_fail \
					"cannot stop $aegis_forgejo_health_service_unit"
			systemctl --user reset-failed "$aegis_forgejo_health_service_unit" \
				</dev/null 2>/dev/null || true
		fi
		systemctl --user daemon-reload ||
			aegis_forgejo_error 'cannot reload user systemd units'
		;;
	*)
		printf 'Usage: health-timer.sh enable|disable\n' >&2
		exit 2
		;;
esac
