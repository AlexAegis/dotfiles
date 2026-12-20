#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

make_running_host() {
	make_host "$1"
	set_answer service-active-status 0
	aegis_forgejo configure >/dev/null || exit 1
}

make_named_host() {
	make_host "$1"
	set_answer service-active-status 0
	printf '%s\n' '10.0.0.7 printer' >"$host_root/etc/hosts"
	write_instance_env HOST_NAME=forge.test
	aegis_forgejo configure >/dev/null || exit 1
}

status_stdout=$scratch/status-stdout
status_stderr=$scratch/status-stderr

expect_status_run() {
	wanted_status=$1
	expectation=$2
	actual_status=0
	aegis_forgejo status >"$status_stdout" 2>"$status_stderr" || actual_status=$?
	if [ "$actual_status" -eq "$wanted_status" ]; then
		pass "$expectation"
	else
		fail "$expectation (status $actual_status, expected $wanted_status)"
		sed 's/^/    /' "$status_stdout" "$status_stderr"
	fi
}

expect_each_line_valid() {
	expect "$1" test "$(tr '\n' ';' <"$status_stdout")" = "\
valid: instance values $host_root/etc/aegis-forgejo/instance.env;\
valid: state folder $host_root/var/lib/aegis-forgejo;\
valid: lock file $host_root/run/aegis-forgejo.lock;\
valid: secret files $host_root/etc/forgejo/secrets;\
valid: configuration $host_root/etc/forgejo/app.ini;\
valid: hosts line $host_root/etc/hosts;\
valid: installed files $host_root/usr/local/share/aegis-forgejo/manifest.sha256;\
valid: unit forgejo.service;"
}

expect_only_fault() {
	fault_name=$1
	fault_line=$2
	snapshot_before=$(snapshot_host)
	expect_status_run 1 "status exits with 1 for $fault_name"
	if [ "$(grep -vc '^valid: ' "$status_stdout")" -eq 1 ] &&
		[ "$(wc -l <"$status_stdout")" -eq 8 ] &&
		grep -qxF -- "$fault_line" "$status_stdout"; then
		pass "status reports only $fault_name"
	else
		fail "status reports only $fault_name"
		sed 's/^/    /' "$status_stdout"
	fi
	expect "status changes no file for $fault_name" test \
		"$(snapshot_host)" = "$snapshot_before"
}

test_host_with_the_defaults_is_valid() {
	make_running_host defaults
	expect_status_run 0 'status passes after configure with the default values'
	expect_each_line_valid 'status prints one valid line for each artifact'
}

test_host_with_a_name_is_valid() {
	make_named_host name
	snapshot_before=$(snapshot_host)
	expect_status_run 0 'status passes on a configured host with a host name'
	expect_each_line_valid 'status prints each line valid with a host name'
	expect_status 0 'configure --check passes on the configured host' \
		aegis_forgejo configure --check
	expect 'status and configure --check change no file' test \
		"$(snapshot_host)" = "$snapshot_before"
}

test_each_invalid_artifact() {
	make_named_host no-state-folder
	rmdir "$host_root/var/lib/aegis-forgejo" || exit 1
	expect_only_fault 'a missing state folder' \
		"invalid: state folder $host_root/var/lib/aegis-forgejo"

	make_named_host no-lock-file
	rm -f -- "$host_root/run/aegis-forgejo.lock"
	expect_only_fault 'a missing lock file' \
		"invalid: lock file $host_root/run/aegis-forgejo.lock"

	make_named_host empty-secret
	: >"$host_root/etc/forgejo/secrets/internal_token"
	expect_only_fault 'an empty secret file' \
		"invalid: secret files $host_root/etc/forgejo/secrets"

	make_named_host edited-app-ini
	printf 'EXTRA = 1\n' >>"$host_root/etc/forgejo/app.ini"
	expect_only_fault 'an app.ini that is no render' \
		"invalid: configuration $host_root/etc/forgejo/app.ini"

	make_named_host no-hosts-line
	printf '%s\n' '10.0.0.7 printer' >"$host_root/etc/hosts"
	expect_only_fault 'a missing hosts line' \
		"invalid: hosts line $host_root/etc/hosts"
}

test_installed_files() {
	checksums=usr/local/share/aegis-forgejo/manifest.sha256

	make_named_host deleted-target
	rm -f -- "$host_root/etc/pacman.d/hooks/90-aegis-forgejo-restart.hook"
	expect_only_fault 'a deleted installed file' \
		"invalid: installed files $host_root/$checksums"

	make_named_host changed-target
	printf ':\n' >>"$host_root/usr/local/libexec/aegis-forgejo/service.sh"
	expect_only_fault 'a changed installed file' \
		"invalid: installed files $host_root/$checksums"

	make_named_host changed-manifest-copy
	printf '644 units /usr/local/share/aegis-forgejo/more\n' \
		>>"$host_root/usr/local/share/aegis-forgejo/manifest"
	expect_only_fault 'a changed copy of the manifest' \
		"invalid: installed files $host_root/$checksums"

	make_named_host no-checksums
	rm -f -- "$host_root/$checksums"
	expect_only_fault 'a missing checksum list' \
		"invalid: installed files $host_root/$checksums"

	make_named_host empty-checksums
	: >"$host_root/$checksums"
	expect_only_fault 'an empty checksum list' \
		"invalid: installed files $host_root/$checksums"
}

test_units() {
	make_named_host stopped-unit
	set_answer service-active-status 3
	expect_only_fault 'a unit that is not active' \
		'invalid: unit forgejo.service'

	make_named_host disabled-unit
	set_answer unit-enabled-status 1
	expect_only_fault 'a unit that is not enabled' \
		'invalid: unit forgejo.service'
	if logged 'systemctl is-enabled --quiet forgejo.service' &&
		! grep -q '^systemctl is-active' "$host_log"; then
		pass 'status asks systemd about the unit of the installed list'
	else
		fail 'status asks systemd about the unit of the installed list'
	fi

	make_named_host two-units
	printf '%s\n' 'job.timer enable job' 'manual.service - -' \
		>>"$host_root/usr/local/share/aegis-forgejo/units"
	aegis_forgejo status >"$status_stdout" 2>"$status_stderr" || true
	if grep -qxF 'valid: unit job.timer' "$status_stdout" &&
		! grep -q 'manual.service' "$status_stdout"; then
		pass 'status prints one line for each unit that the list enables'
	else
		fail 'status prints one line for each unit that the list enables'
	fi

	make_named_host no-unit-list
	unit_list=$host_root/usr/local/share/aegis-forgejo/units
	rm -f -- "$unit_list"
	expect_status_run 1 'status exits with 1 without the installed unit list'
	if grep -qxF "invalid: unit list $unit_list" "$status_stdout" &&
		grep -q '^invalid: installed files ' "$status_stdout" &&
		! grep -q ': unit forgejo.service$' "$status_stdout"; then
		pass 'status reports a missing unit list and prints no unit line'
	else
		fail 'status reports a missing unit list and prints no unit line'
		sed 's/^/    /' "$status_stdout"
	fi
}

test_invalid_instance_values_make_dependent_artifacts_unknown() {
	make_named_host invalid-values
	printf 'HTTP_PORT=none\n' >>"$host_root/etc/aegis-forgejo/instance.env"
	snapshot_before=$(snapshot_host)
	expect_status_run 1 'status exits with 1 for invalid instance values'
	expect 'status names the invalid instance value' grep -qF -- \
		'HTTP_PORT is not a port number' "$status_stderr"
	if [ "$(grep -vc '^valid: ' "$status_stdout")" -eq 3 ] &&
		[ "$(wc -l <"$status_stdout")" -eq 8 ] &&
		grep -qxF -- \
			"invalid: instance values $host_root/etc/aegis-forgejo/instance.env" \
			"$status_stdout" &&
		grep -qxF -- "unknown: configuration $host_root/etc/forgejo/app.ini" \
			"$status_stdout" &&
		grep -qxF -- "unknown: hosts line $host_root/etc/hosts" \
			"$status_stdout"; then
		pass 'status reports the artifacts of invalid instance values as unknown'
	else
		fail 'status reports the artifacts of invalid instance values as unknown'
		sed 's/^/    /' "$status_stdout"
	fi
	expect 'status changes no file for invalid instance values' test \
		"$(snapshot_host)" = "$snapshot_before"
}

test_host_with_the_defaults_is_valid
test_host_with_a_name_is_valid
test_each_invalid_artifact
test_installed_files
test_units
test_invalid_instance_values_make_dependent_artifacts_unknown
finish_tests
