#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

make_running_host() {
	make_host "$1"
	set_stub service-active-status 0
	aegis_forgejo configure >/dev/null || exit 1
}

make_named_host() {
	make_host "$1"
	set_stub service-active-status 0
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

expect_all_valid() {
	expect "$1" test "$(tr '\n' ';' <"$status_stdout")" = "\
valid: instance config $host_root/etc/aegis-forgejo/instance.env;\
valid: state directory $host_root/var/lib/aegis-forgejo;\
valid: lock file $host_root/run/aegis-forgejo.lock;\
valid: secrets $host_root/etc/forgejo/secrets;\
valid: app.ini $host_root/etc/forgejo/app.ini;\
valid: hosts entry $host_root/etc/hosts;\
valid: installed files $host_root/usr/local/share/aegis-forgejo/manifest.sha256;\
valid: unit forgejo.service;"
}

expect_only_fault() {
	fault_name=$1
	fault_line=$2
	snapshot_before=$(snapshot_host)
	expect_status_run 1 "status exits 1 for $fault_name"
	if [ "$(grep -vc '^valid: ' "$status_stdout")" -eq 1 ] &&
		[ "$(wc -l <"$status_stdout")" -eq 8 ] &&
		grep -qxF -- "$fault_line" "$status_stdout"; then
		pass "status reports only $fault_name"
	else
		fail "status reports only $fault_name"
		sed 's/^/    /' "$status_stdout"
	fi
	expect "status leaves files unchanged on $fault_name" test \
		"$(snapshot_host)" = "$snapshot_before"
}

test_defaults_host_valid() {
	make_running_host defaults
	expect_status_run 0 'status succeeds after configure with defaults'
	expect_all_valid 'status marks every item valid with defaults'
}

test_named_host_valid() {
	make_named_host name
	snapshot_before=$(snapshot_host)
	expect_status_run 0 'status succeeds with custom hostname'
	expect_all_valid 'status marks every item valid with custom hostname'
	expect_status 0 'configure --check succeeds on configured host' \
		aegis_forgejo configure --check
	expect 'status and configure --check leave files unchanged' test \
		"$(snapshot_host)" = "$snapshot_before"
}

test_invalid_artifacts() {
	make_named_host no-state-dir
	rmdir "$host_root/var/lib/aegis-forgejo" || exit 1
	expect_only_fault 'missing state directory' \
		"invalid: state directory $host_root/var/lib/aegis-forgejo"

	make_named_host no-lock-file
	rm -f -- "$host_root/run/aegis-forgejo.lock"
	expect_only_fault 'missing lock file' \
		"invalid: lock file $host_root/run/aegis-forgejo.lock"

	make_named_host empty-secret
	: >"$host_root/etc/forgejo/secrets/internal_token"
	expect_only_fault 'empty secret file' \
		"invalid: secrets $host_root/etc/forgejo/secrets"

	make_named_host edited-app-ini
	printf 'EXTRA = 1\n' >>"$host_root/etc/forgejo/app.ini"
	expect_only_fault 'modified app.ini' \
		"invalid: app.ini $host_root/etc/forgejo/app.ini"

	make_named_host no-hosts-entry
	printf '%s\n' '10.0.0.7 printer' >"$host_root/etc/hosts"
	expect_only_fault 'missing hosts entry' \
		"invalid: hosts entry $host_root/etc/hosts"
}

test_installed_files() {
	checksums=usr/local/share/aegis-forgejo/manifest.sha256

	make_named_host deleted-target
	rm -f -- "$host_root/etc/pacman.d/hooks/90-aegis-forgejo-restart.hook"
	expect_only_fault 'deleted installed file' \
		"invalid: installed files $host_root/$checksums"

	make_named_host changed-target
	printf ':\n' >>"$host_root/usr/local/libexec/aegis-forgejo/service.sh"
	expect_only_fault 'modified installed file' \
		"invalid: installed files $host_root/$checksums"

	make_named_host changed-manifest-copy
	printf '644 units /usr/local/share/aegis-forgejo/more\n' \
		>>"$host_root/usr/local/share/aegis-forgejo/manifest"
	expect_only_fault 'modified installed manifest' \
		"invalid: installed files $host_root/$checksums"

	make_named_host no-checksums
	rm -f -- "$host_root/$checksums"
	expect_only_fault 'missing manifest.sha256' \
		"invalid: installed files $host_root/$checksums"

	make_named_host empty-checksums
	: >"$host_root/$checksums"
	expect_only_fault 'empty manifest.sha256' \
		"invalid: installed files $host_root/$checksums"
}

test_units() {
	make_named_host stopped-unit
	set_stub service-active-status 3
	expect_only_fault 'inactive unit' \
		'invalid: unit forgejo.service'

	make_named_host disabled-unit
	set_stub unit-enabled-status 1
	expect_only_fault 'disabled unit' \
		'invalid: unit forgejo.service'
	if logged 'systemctl is-enabled --quiet forgejo.service' &&
		! grep -q '^systemctl is-active' "$host_log"; then
		pass 'status short-circuits unit check after is-enabled fails'
	else
		fail 'status short-circuits unit check after is-enabled fails'
	fi

	make_named_host two-units
	printf '%s\n' 'job.timer enable job' 'manual.service - -' \
		>>"$host_root/usr/local/share/aegis-forgejo/units"
	aegis_forgejo status >"$status_stdout" 2>"$status_stderr" || true
	if grep -qxF 'valid: unit job.timer' "$status_stdout" &&
		! grep -q 'manual.service' "$status_stdout"; then
		pass 'status checks only enabled entries from installed units list'
	else
		fail 'status checks only enabled entries from installed units list'
	fi

	make_named_host no-unit-list
	unit_list=$host_root/usr/local/share/aegis-forgejo/units
	rm -f -- "$unit_list"
	expect_status_run 1 'status exits 1 when installed units list is missing'
	if grep -qxF "invalid: unit list $unit_list" "$status_stdout" &&
		grep -q '^invalid: installed files ' "$status_stdout" &&
		! grep -q ': unit forgejo.service$' "$status_stdout"; then
		pass 'status reports invalid unit list and omits per-unit lines'
	else
		fail 'status reports invalid unit list and omits per-unit lines'
		sed 's/^/    /' "$status_stdout"
	fi
}

test_invalid_instance_config_marks_dependents_unknown() {
	make_named_host invalid-values
	printf 'HTTP_PORT=none\n' >>"$host_root/etc/aegis-forgejo/instance.env"
	snapshot_before=$(snapshot_host)
	expect_status_run 1 'status exits 1 on invalid instance.env'
	expect 'status prints instance validation error to stderr' grep -qF -- \
		'HTTP_PORT must be a port between 1024 and 65535' "$status_stderr"
	if [ "$(grep -vc '^valid: ' "$status_stdout")" -eq 3 ] &&
		[ "$(wc -l <"$status_stdout")" -eq 8 ] &&
		grep -qxF -- \
			"invalid: instance config $host_root/etc/aegis-forgejo/instance.env" \
			"$status_stdout" &&
		grep -qxF -- "unknown: app.ini $host_root/etc/forgejo/app.ini" \
			"$status_stdout" &&
		grep -qxF -- "unknown: hosts entry $host_root/etc/hosts" \
			"$status_stdout"; then
		pass 'status marks app.ini and hosts entry unknown when instance.env is invalid'
	else
		fail 'status marks app.ini and hosts entry unknown when instance.env is invalid'
		sed 's/^/    /' "$status_stdout"
	fi
	expect 'status leaves files unchanged on invalid instance.env' test \
		"$(snapshot_host)" = "$snapshot_before"
}

test_defaults_host_valid
test_named_host_valid
test_invalid_artifacts
test_installed_files
test_units
test_invalid_instance_config_marks_dependents_unknown
finish_tests
