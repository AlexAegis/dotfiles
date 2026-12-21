#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

print_files_changed_since_start() {
	started_at=$(systemctl show --timestamp=unix -p ExecMainStartTimestamp \
		--value "$aegis_forgejo_service_unit") || return 1
	started_at=${started_at#@}
	case $started_at in
		'' | *[!0-9]*) started_at=0 ;;
	esac
	for watched_file in "$aegis_forgejo_app_ini" "$aegis_forgejo_binary" \
		"$aegis_forgejo_secrets_dir"/*; do
		[ -f "$watched_file" ] || continue
		changed_at=$(stat -c %Z -- "$watched_file") || return 1
		[ "$changed_at" -lt "$started_at" ] || printf '%s\n' "$watched_file"
	done
}

aegis_forgejo_load_core_instance || exit 1
[ -r "$aegis_forgejo_units_file" ] ||
	aegis_forgejo_fail "missing $aegis_forgejo_units_file"

systemctl daemon-reload ||
	aegis_forgejo_fail 'cannot reload systemd units'

while read -r unit_name unit_enabling _; do
	[ "$unit_enabling" = enable ] || continue
	[ "$unit_name" = "$aegis_forgejo_service_unit" ] || continue
	systemctl enable "$unit_name" </dev/null ||
		aegis_forgejo_fail "cannot enable $unit_name"
done <"$aegis_forgejo_units_file"

if systemctl is-active --quiet "$aegis_forgejo_service_unit"; then
	changed_files=$(print_files_changed_since_start) ||
		aegis_forgejo_fail \
			"cannot read start time of $aegis_forgejo_service_unit"
	if [ -n "$changed_files" ]; then
		printf 'Restarting %s (changed since start):\n%s\n' \
			"$aegis_forgejo_service_unit" "$changed_files"
		systemctl restart "$aegis_forgejo_service_unit" ||
			aegis_forgejo_fail "cannot restart $aegis_forgejo_service_unit"
	fi
else
	systemctl start "$aegis_forgejo_service_unit" ||
		aegis_forgejo_fail "cannot start $aegis_forgejo_service_unit"
fi

http_port=$(aegis_forgejo_instance_value HTTP_PORT)
health_url=http://127.0.0.1:$http_port/api/healthz
wait_deadline=$(($(date +%s) + aegis_forgejo_health_wait_seconds))
until curl -q --silent --fail --noproxy '*' --max-time 5 --output /dev/null \
	"$health_url"; do
	[ "$(date +%s)" -lt "$wait_deadline" ] ||
		aegis_forgejo_fail "health check timed out after \
${aegis_forgejo_health_wait_seconds}s: $health_url \
(see journalctl -u $aegis_forgejo_service_unit)"
	sleep 1
done

while read -r unit_name unit_enabling _; do
	[ "$unit_enabling" = enable ] || continue
	[ "$unit_name" != "$aegis_forgejo_service_unit" ] || continue
	systemctl enable --now "$unit_name" </dev/null ||
		aegis_forgejo_fail "cannot enable and start $unit_name"
done <"$aegis_forgejo_units_file"

printf 'Forgejo ready: %s\n' "$health_url"
