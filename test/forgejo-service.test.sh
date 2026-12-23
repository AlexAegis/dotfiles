#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

health_call="curl -q --silent --fail --noproxy * --max-time 5 --output /dev/null \
http://127.0.0.1:3411/api/healthz"
enable_service='systemctl enable forgejo.service;'
enable_timer='systemctl enable --now aegis-forgejo-backup.timer;systemctl enable --now aegis-forgejo-mirror-sync.timer;'
enable_only="${enable_service}${enable_timer}"
enable_and_restart="${enable_service}systemctl restart forgejo.service;${enable_timer}"
real_stat=$(command -v stat) || exit 1
real_date=$(command -v date) || exit 1

install_time_stubs() {
	{
		printf '#!/bin/sh\nstub_host="%s"\nreal_stat="%s"\n' \
			"$host" "$real_stat"
		cat <<'EOF'
if [ "$#" -eq 4 ] && [ "$1" = -c ] && [ "$2" = %Z ] && [ "$3" = -- ]; then
	target=$4
elif [ "$#" -eq 3 ] && [ "$1" = -c ] && [ "$2" = %Z ]; then
	target=$3
elif [ "$#" -eq 3 ] && [ "$1" = --format=%Z ] && [ "$2" = -- ]; then
	target=$3
elif [ "$#" -eq 2 ] && [ "$1" = --format=%Z ]; then
	target=$2
else
	exec "$real_stat" "$@"
fi
"$real_stat" -c %Z -- "$target" >/dev/null || exit $?
override=
if [ -f "$stub_host/stubs/ctime-overrides" ]; then
	while IFS=' ' read -r entry_epoch entry_path; do
		[ "$entry_path" = "$target" ] || continue
		override=$entry_epoch
	done <"$stub_host/stubs/ctime-overrides"
fi
if [ -n "$override" ]; then
	printf '%s\n' "$override"
	exit 0
fi
if [ -f "$stub_host/stubs/default-ctime" ]; then
	cat "$stub_host/stubs/default-ctime"
	exit 0
fi
exec "$real_stat" "$@"
EOF
	} >"$host_bin/stat" || exit 1
	chmod +x "$host_bin/stat" || exit 1
	{
		printf '#!/bin/sh\nstub_host="%s"\nreal_date="%s"\n' \
			"$host" "$real_date"
		cat <<'EOF'
if [ "$#" -eq 1 ] && [ "$1" = +%s ] && [ -f "$stub_host/stubs/clock" ]; then
	cat "$stub_host/stubs/clock"
	exit 0
fi
exec "$real_date" "$@"
EOF
	} >"$host_bin/date" || exit 1
	chmod +x "$host_bin/date" || exit 1
	write_stub "$host_bin/sleep" <<'EOF'
case $1 in
	'' | *[!0-9]*) exit 2 ;;
esac
now=$(stub_value clock 2000000000)
printf '%s\n' "$((now + $1))" >"$stub_host/stubs/clock"
EOF
	set_stub clock 2000000000
}

set_file_ctime() {
	printf '%s %s\n' "$2" "$1" >>"$host/stubs/ctime-overrides" || exit 1
}

make_configured_host() {
	make_host "$1"
	write_instance_env HTTP_PORT=3411 "BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	install_time_stubs
	: >"$host_log"
}

make_running_host() {
	make_configured_host "$1"
	set_stub service-active-status 0
	set_stub default-ctime 2000000000
	set_stub service-started-at @2000000001
}

logged_systemctl_changes() {
	grep -E '^systemctl (enable|start|restart) ' "$host_log" | tr '\n' ';'
}

test_service_requires_valid_config() {
	make_host unconfigured
	expect_status 1 'service fails before initial configure' \
		aegis_forgejo service
	expect 'service failure tells user to run configure' \
		output_has 'invalid configuration: run aegis-forgejo configure first'
	expect 'service does not enable or start before configure' test -z \
		"$(logged_systemctl_changes)"

	make_configured_host stale
	printf 'INSTALL_LOCK = false\n' >>"$host_root/etc/forgejo/app.ini"
	expect_status 1 'service fails when app.ini differs from rendered template' \
		aegis_forgejo service
	expect 'service does not enable or start with stale app.ini' test -z \
		"$(logged_systemctl_changes)"
	aegis_forgejo configure >/dev/null || exit 1
	: >"$host_root/etc/forgejo/secrets/secret_key"
	: >"$host_log"
	expect_status 1 'service fails with empty secret file' \
		aegis_forgejo service
	expect 'service does not enable or start with empty secret' test -z \
		"$(logged_systemctl_changes)"
}

test_service_starts_stopped_unit() {
	make_configured_host stopped
	expect_status 0 'service starts stopped unit when healthy' \
		aegis_forgejo service
	expect 'service prints ready URL' \
		output_has 'Forgejo ready: http://127.0.0.1:3411/api/healthz'
	expect 'service reloads systemd units' logged 'systemctl daemon-reload'
	expect 'service enables forgejo.service, starts it and enables both timers' \
		test "$(logged_systemctl_changes)" = \
		"${enable_service}systemctl start forgejo.service;${enable_timer}"
	expect 'service checks /api/healthz with curl -q and --noproxy' \
		logged "$health_call"
}

test_service_restarts_only_when_watched_files_changed() {
	make_running_host running
	expect_status 0 'service succeeds when running unit is up to date' \
		aegis_forgejo service
	expect 'service skips restart when watched files predate start' \
		test "$(logged_systemctl_changes)" = "$enable_only"

	for changed_file in etc/forgejo/app.ini etc/forgejo/secrets/jwt_secret \
		usr/bin/forgejo; do
		make_running_host "changed-$(basename "$changed_file")"
		touch -d @1000000000 "$host_root/$changed_file" || exit 1
		set_file_ctime "$host_root/$changed_file" 2000000002
		expect_status 0 "service succeeds after $changed_file ctime update" \
			aegis_forgejo service
		expect "service restarts when $changed_file ctime is newer despite old mtime" \
			test "$(logged_systemctl_changes)" = "$enable_and_restart"
		expect "service restart header names forgejo.service for $changed_file" \
			output_has 'Restarting forgejo.service (changed since start):'
		expect "service lists only changed $changed_file" test \
			"$(grep -c "^$host_root/" "$command_output")$(grep "^$host_root/" \
				"$command_output")" = "1$host_root/$changed_file"
	done

	make_running_host same-second
	touch -d @1000000000 "$host_root/etc/forgejo/app.ini" || exit 1
	set_file_ctime "$host_root/etc/forgejo/app.ini" 2000000001
	expect_status 0 'service succeeds when ctime equals start second' \
		aegis_forgejo service
	expect 'service restarts when ctime equals start second' test \
		"$(logged_systemctl_changes)" = "$enable_and_restart"
	expect 'service lists only app.ini on same-second ctime' test \
		"$(grep -c "^$host_root/" "$command_output")$(grep "^$host_root/" \
			"$command_output")" = "1$host_root/etc/forgejo/app.ini"

	make_configured_host no-start-time
	set_stub service-active-status 0
	expect_status 0 'service succeeds when active unit has no start timestamp' \
		aegis_forgejo service
	expect 'service restarts active unit without start timestamp' test \
		"$(logged_systemctl_changes)" = "$enable_and_restart"
}

test_service_fails_on_health_timeout() {
	make_configured_host silent
	set_stub curl-status 7
	expect_status 1 'service exits 1 on /api/healthz timeout' \
		aegis_forgejo service
	expect 'service timeout error includes URL and timeout' \
		output_has 'health check timed out after 1s: http://127.0.0.1:3411/api/healthz'
	expect 'service retries once during 1s health wait' test \
		"$(grep -c '^curl ' "$host_log")" -eq 2
	expect 'service sleeps 1s between health checks' logged 'sleep 1'
	expect 'service skips enabling timers when health check times out' \
		test "$(logged_systemctl_changes)" = \
		"${enable_service}systemctl start forgejo.service;"

	make_configured_host failing-start
	set_stub start-status 1
	expect_status 1 'service fails when systemctl start fails' \
		aegis_forgejo service
	expect 'service skips health check when start fails' test \
		"$(grep -c '^curl ' "$host_log")" -eq 0

	make_configured_host failing-enable
	set_stub enable-status 1
	expect_status 1 'service fails when systemctl enable fails' \
		aegis_forgejo service
	expect 'service does not start unit when enable fails' test \
		"$(logged_systemctl_changes)" = "$enable_service"
}

test_service_requires_valid_config
test_service_starts_stopped_unit
test_service_restarts_only_when_watched_files_changed
test_service_fails_on_health_timeout
finish_tests
