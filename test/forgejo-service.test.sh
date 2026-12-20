#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

health_call="curl -q --silent --fail --noproxy * --max-time 5 --output /dev/null \
http://127.0.0.1:3411/api/healthz"
enable_only='systemctl enable forgejo.service;'
enable_and_restart="${enable_only}systemctl restart forgejo.service;"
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
if [ -f "$stub_host/answers/ctime-overrides" ]; then
	while IFS=' ' read -r entry_epoch entry_path; do
		[ "$entry_path" = "$target" ] || continue
		override=$entry_epoch
	done <"$stub_host/answers/ctime-overrides"
fi
if [ -n "$override" ]; then
	printf '%s\n' "$override"
	exit 0
fi
if [ -f "$stub_host/answers/default-ctime" ]; then
	cat "$stub_host/answers/default-ctime"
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
if [ "$#" -eq 1 ] && [ "$1" = +%s ] && [ -f "$stub_host/answers/clock" ]; then
	cat "$stub_host/answers/clock"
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
now=$(answer clock 2000000000)
printf '%s\n' "$((now + $1))" >"$stub_host/answers/clock"
EOF
	set_answer clock 2000000000
}

set_file_ctime() {
	printf '%s %s\n' "$2" "$1" >>"$host/answers/ctime-overrides" || exit 1
}

make_configured_host() {
	make_host "$1"
	write_instance_env HTTP_PORT=3411
	aegis_forgejo configure >/dev/null || exit 1
	install_time_stubs
	: >"$host_log"
}

make_running_host() {
	make_configured_host "$1"
	set_answer service-active-status 0
	set_answer default-ctime 2000000000
	set_answer service-started-at @2000000001
}

logged_systemctl_changes() {
	grep -E '^systemctl (enable|start|restart) ' "$host_log" | tr '\n' ';'
}

test_service_refuses_without_a_valid_configuration() {
	make_host unconfigured
	expect_status 1 'service fails before the first configure' \
		aegis_forgejo service
	expect 'service says that configure comes first' \
		output_has 'service refused: run aegis-forgejo configure first'
	expect 'service before configure logs no enable and no start' test -z \
		"$(logged_systemctl_changes)"

	make_configured_host stale
	printf 'INSTALL_LOCK = false\n' >>"$host_root/etc/forgejo/app.ini"
	expect_status 1 'service fails for an app.ini that is no render' \
		aegis_forgejo service
	expect 'service with a stale app.ini logs no enable and no start' test -z \
		"$(logged_systemctl_changes)"
	aegis_forgejo configure >/dev/null || exit 1
	: >"$host_root/etc/forgejo/secrets/secret_key"
	: >"$host_log"
	expect_status 1 'service fails for an empty secret file' \
		aegis_forgejo service
	expect 'service with an empty secret logs no enable and no start' test -z \
		"$(logged_systemctl_changes)"
}

test_service_starts_a_stopped_unit() {
	make_configured_host stopped
	expect_status 0 'service passes for a stopped unit that then answers' \
		aegis_forgejo service
	expect 'service enables the unit of the list, then starts it' test \
		"$(logged_systemctl_changes)" = \
		"${enable_only}systemctl start forgejo.service;"
	expect 'service asks /api/healthz without a curl configuration or a proxy' \
		logged "$health_call"
}

test_service_restarts_only_a_unit_older_than_a_change() {
	make_running_host running
	expect_status 0 'service passes for a running unit' aegis_forgejo service
	expect 'service does not restart a unit that started after each change' \
		test "$(logged_systemctl_changes)" = "$enable_only"

	for changed_file in etc/forgejo/app.ini etc/forgejo/secrets/jwt_secret \
		usr/bin/forgejo; do
		make_running_host "changed-$(basename "$changed_file")"
		touch -d @1000000000 "$host_root/$changed_file" || exit 1
		set_file_ctime "$host_root/$changed_file" 2000000002
		expect_status 0 "service passes after a change of $changed_file" \
			aegis_forgejo service
		expect "service restarts a unit that started before the change time \
of $changed_file, also with an old modification time" test \
			"$(logged_systemctl_changes)" = "$enable_and_restart"
		expect "service names only the changed $changed_file" test \
			"$(grep -c "^$host_root/" "$command_output")$(grep "^$host_root/" \
				"$command_output")" = "1$host_root/$changed_file"
	done

	make_running_host same-second
	touch -d @1000000000 "$host_root/etc/forgejo/app.ini" || exit 1
	set_file_ctime "$host_root/etc/forgejo/app.ini" 2000000001
	expect_status 0 'service passes when ctime equals the start second' \
		aegis_forgejo service
	expect 'service restarts when ctime equals the start second' test \
		"$(logged_systemctl_changes)" = "$enable_and_restart"
	expect 'service names only app.ini for a same-second ctime' test \
		"$(grep -c "^$host_root/" "$command_output")$(grep "^$host_root/" \
			"$command_output")" = "1$host_root/etc/forgejo/app.ini"

	make_configured_host no-start-time
	set_answer service-active-status 0
	expect_status 0 'service passes for a running unit without a start time' \
		aegis_forgejo service
	expect 'service restarts a running unit without a start time' test \
		"$(logged_systemctl_changes)" = "$enable_and_restart"
}

test_service_fails_without_an_answer() {
	make_configured_host silent
	set_answer curl-status 7
	expect_status 1 'service exits with 1 without an answer of /api/healthz' \
		aegis_forgejo service
	expect 'service names the address that did not answer' \
		output_has 'no answer from http://127.0.0.1:3411/api/healthz in 1 seconds'
	expect 'service retries once after a one-second health wait' test \
		"$(grep -c '^curl ' "$host_log")" -eq 2
	expect 'service sleeps one second between health checks' logged 'sleep 1'

	make_configured_host failing-start
	set_answer start-status 1
	expect_status 1 'service fails when the unit does not start' \
		aegis_forgejo service
	expect 'service asks no answer of a unit that did not start' test \
		"$(grep -c '^curl ' "$host_log")" -eq 0

	make_configured_host failing-enable
	set_answer enable-status 1
	expect_status 1 'service fails when the unit cannot be enabled' \
		aegis_forgejo service
	expect 'service starts no unit that it cannot enable' test \
		"$(logged_systemctl_changes)" = "$enable_only"
}

test_service_refuses_without_a_valid_configuration
test_service_starts_a_stopped_unit
test_service_restarts_only_a_unit_older_than_a_change
test_service_fails_without_an_answer
finish_tests
