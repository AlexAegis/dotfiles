#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

seed_valid_archive() {
	mkdir -p "$host/backup" || exit 1
	chmod 700 "$host/backup" || exit 1
	archive_file=$host/backup/forgejo-20261221T033000Z.tar.zst
	printf 'archive-bytes\n' >"$archive_file"
	chmod 600 "$archive_file" || exit 1
}

make_running_host() {
	make_host "$1"
	seed_valid_archive
	seed_valid_setup_stubs forge-admin packages mirrors
	set_stub service-active-status 0
	write_instance_env ADMIN_NAME=forge-admin ADMIN_EMAIL=admin@mail.test \
		PACKAGE_OWNER=packages MIRROR_OWNER=mirrors \
		CARGO_REGISTRY=private NPM_SCOPE=@private "BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	run_job write-stamp.sh backup >/dev/null || exit 1
	run_job write-stamp.sh mirror-sync >/dev/null || exit 1
}

make_named_host() {
	make_host "$1"
	seed_valid_archive
	seed_valid_setup_stubs forge-admin packages mirrors
	set_stub service-active-status 0
	printf '%s\n' '10.0.0.7 printer' >"$host_root/etc/hosts"
	write_instance_env INSTANCE_URL=http://forge.test:3300 ADMIN_NAME=forge-admin \
		ADMIN_EMAIL=admin@mail.test PACKAGE_OWNER=packages MIRROR_OWNER=mirrors \
		CARGO_REGISTRY=private NPM_SCOPE=@private "BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	run_job write-stamp.sh backup >/dev/null || exit 1
	run_job write-stamp.sh mirror-sync >/dev/null || exit 1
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
valid: route forgejo;\
valid: admin user forge-admin;\
valid: api credential $host_root/etc/credstore.encrypted/aegis-forgejo-api;\
valid: package owner packages;\
valid: mirror owner mirrors;\
valid: github credential $host_root/etc/credstore.encrypted/aegis-forgejo-github;\
valid: archives $host/backup;\
valid: installed files $host_root/usr/local/share/aegis-forgejo/manifest.sha256;\
valid: unit forgejo.service;\
valid: unit aegis-forgejo-backup.timer;\
valid: stamp backup $host_root/var/lib/aegis-forgejo/backup.ok;\
valid: unit aegis-forgejo-mirror-sync.timer;\
valid: stamp mirror-sync $host_root/var/lib/aegis-forgejo/mirror-sync.ok;"
}

expect_only_fault() {
	fault_name=$1
	fault_line=$2
	snapshot_before=$(snapshot_host)
	expect_status_run 1 "status exits 1 for $fault_name"
	if [ "$(grep -vc '^valid: ' "$status_stdout")" -eq 1 ] &&
		[ "$(wc -l <"$status_stdout")" -eq 19 ] &&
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
	expect_status_run 0 'status succeeds on configured host with all artifacts'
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

test_unset_optional_keys() {
	make_host unset-keys
	set_stub service-active-status 0
	seed_github_credential
	write_instance_env ADMIN_NAME= ADMIN_EMAIL= PACKAGE_OWNER= \
		MIRROR_OWNER= CARGO_REGISTRY= NPM_SCOPE= BACKUP_DIR=
	expect_status 0 'configure succeeds while optional keys are unset' \
		aegis_forgejo configure
	run_job write-stamp.sh backup >/dev/null || exit 1
	run_job write-stamp.sh mirror-sync >/dev/null || exit 1
	expect_status_run 1 'status exits 1 while optional keys are unset'
	if [ "$(grep -vc '^valid: ' "$status_stdout")" -eq 12 ] &&
		grep -qxF 'not set: instance config ADMIN_NAME' "$status_stdout" &&
		grep -qxF 'not set: instance config ADMIN_EMAIL' "$status_stdout" &&
		grep -qxF 'not set: instance config PACKAGE_OWNER' "$status_stdout" &&
		grep -qxF 'not set: instance config MIRROR_OWNER' "$status_stdout" &&
		grep -qxF 'not set: instance config CARGO_REGISTRY' "$status_stdout" &&
		grep -qxF 'not set: instance config NPM_SCOPE' "$status_stdout" &&
		grep -qxF 'not set: instance config BACKUP_DIR' "$status_stdout" &&
		grep -qxF 'not set: admin user' "$status_stdout" &&
		grep -qxF "not set: api credential $host_root/etc/credstore.encrypted/aegis-forgejo-api" \
			"$status_stdout" &&
		grep -qxF 'not set: package owner' "$status_stdout" &&
		grep -qxF 'not set: mirror owner' "$status_stdout" &&
		grep -qxF 'not set: archives' "$status_stdout"; then
		pass 'status reports all seven unset keys and five dependent items as not set'
	else
		fail 'status reports all seven unset keys and five dependent items as not set'
		sed 's/^/    /' "$status_stdout"
	fi
}

test_invalid_artifacts() {
	make_named_host no-state-dir
	rm -f -- "$host_root/var/lib/aegis-forgejo/backup.ok" \
		"$host_root/var/lib/aegis-forgejo/mirror-sync.ok"
	rmdir "$host_root/var/lib/aegis-forgejo" || exit 1
	snapshot_before=$(snapshot_host)
	expect_status_run 1 'status exits 1 for missing state directory'
	if grep -qxF "invalid: state directory $host_root/var/lib/aegis-forgejo" \
		"$status_stdout" &&
		grep -qxF "invalid: stamp backup $host_root/var/lib/aegis-forgejo/backup.ok" \
			"$status_stdout"; then
		pass 'status reports missing state directory and backup stamp'
	else
		fail 'status reports missing state directory and backup stamp'
		sed 's/^/    /' "$status_stdout"
	fi
	expect 'status leaves files unchanged on missing state directory' test \
		"$(snapshot_host)" = "$snapshot_before"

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

	make_named_host no-backup-stamp
	rm -f -- "$host_root/var/lib/aegis-forgejo/backup.ok"
	expect_only_fault 'missing backup stamp' \
		"invalid: stamp backup $host_root/var/lib/aegis-forgejo/backup.ok"

	make_named_host no-mirror-stamp
	rm -f -- "$host_root/var/lib/aegis-forgejo/mirror-sync.ok"
	expect_only_fault 'missing mirror sync stamp' \
		"invalid: stamp mirror-sync $host_root/var/lib/aegis-forgejo/mirror-sync.ok"

	make_named_host stale-backup-stamp
	touch -d @1000000000 "$host_root/var/lib/aegis-forgejo/backup.ok" || exit 1
	expect_only_fault 'stale backup stamp' \
		"invalid: stamp backup $host_root/var/lib/aegis-forgejo/backup.ok"

	make_named_host future-backup-stamp
	touch -d '2099-01-01 00:00:00 UTC' \
		"$host_root/var/lib/aegis-forgejo/backup.ok" || exit 1
	expect_only_fault 'future-dated backup stamp' \
		"invalid: stamp backup $host_root/var/lib/aegis-forgejo/backup.ok"

	make_named_host bad-stamp-mode
	chmod 600 "$host_root/var/lib/aegis-forgejo/backup.ok" || exit 1
	expect_only_fault 'mode 600 backup stamp' \
		"invalid: stamp backup $host_root/var/lib/aegis-forgejo/backup.ok"

	make_named_host bad-state-mode
	chmod 700 "$host_root/var/lib/aegis-forgejo" || exit 1
	expect_only_fault 'mode 700 state directory' \
		"invalid: state directory $host_root/var/lib/aegis-forgejo"

	make_named_host bad-lock-mode
	chmod 644 "$host_root/run/aegis-forgejo.lock" || exit 1
	expect_only_fault 'mode 644 lock file' \
		"invalid: lock file $host_root/run/aegis-forgejo.lock"

	make_named_host bad-backup-dir-mode
	chmod 755 "$host/backup" || exit 1
	expect_only_fault 'mode 755 backup directory' \
		"invalid: archives $host/backup"

	make_named_host bad-archive-mode
	chmod 644 "$host/backup/forgejo-20261221T033000Z.tar.zst" || exit 1
	expect_only_fault 'mode 644 archive file' \
		"invalid: archives $host/backup"

	make_named_host no-archive
	rm -f -- "$host/backup/forgejo-20261221T033000Z.tar.zst"
	expect_only_fault 'missing archive file' \
		"invalid: archives $host/backup"

	make_named_host find-error-archives
	bad_arch=$host/backup/forgejo-20261222T033000Z.tar.zst
	printf 'bad\n' >"$bad_arch"
	chmod 644 "$bad_arch" || exit 1
	write_stub "$host_bin/find" <<'EOF'
printf 'forgejo-20261221T033000Z.tar.zst\n'
exit 1
EOF
	expect_only_fault 'incomplete archive directory scan' \
		"invalid: archives $host/backup"
	rm -f -- "$host_bin/find"

	make_named_host sort-error-archives
	bad_arch=$host/backup/forgejo-20261222T033000Z.tar.zst
	printf 'bad\n' >"$bad_arch"
	chmod 644 "$bad_arch" || exit 1
	write_stub "$host_bin/sort" <<'EOF'
printf 'forgejo-20261221T033000Z.tar.zst\n'
exit 2
EOF
	expect_only_fault 'failing sort cannot hide invalid archive mode' \
		"invalid: archives $host/backup"
	rm -f -- "$host_bin/sort"
}

test_installed_files_and_units() {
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

	make_named_host stopped-unit
	set_stub active-forgejo.service 3
	expect_only_fault 'inactive forgejo.service' \
		'invalid: unit forgejo.service'

	make_named_host stopped-timer
	set_stub active-aegis-forgejo-backup.timer 3
	expect_only_fault 'inactive backup timer' \
		'invalid: unit aegis-forgejo-backup.timer'

	make_named_host disabled-unit
	set_stub enabled-forgejo.service 1
	expect_only_fault 'disabled forgejo.service' \
		'invalid: unit forgejo.service'
	if logged 'systemctl is-enabled --quiet forgejo.service' &&
		! grep -q '^systemctl is-active --quiet forgejo.service$' "$host_log"; then
		pass 'status short-circuits unit check after is-enabled fails'
	else
		fail 'status short-circuits unit check after is-enabled fails'
	fi

	make_named_host two-units
	printf '%s\n' 'job.timer enable job' 'manual.service - -' \
		>>"$host_root/usr/local/share/aegis-forgejo/units"
	aegis_forgejo status >"$status_stdout" 2>"$status_stderr" || true
	if grep -qxF 'valid: unit job.timer' "$status_stdout" &&
		grep -qxF "invalid: stamp job $host_root/var/lib/aegis-forgejo/job.ok" \
			"$status_stdout" &&
		! grep -q 'manual.service' "$status_stdout"; then
		pass 'status checks enabled units and stamp columns from installed units list'
	else
		fail 'status checks enabled units and stamp columns from installed units list'
	fi

	make_named_host no-unit-list
	unit_list=$host_root/usr/local/share/aegis-forgejo/units
	rm -f -- "$unit_list"
	expect_status_run 1 'status exits 1 when installed units list is missing'
	if grep -qxF "invalid: unit list $unit_list" "$status_stdout" &&
		grep -q '^invalid: installed files ' "$status_stdout" &&
		! grep -q ': unit forgejo.service$' "$status_stdout" &&
		! grep -q ': stamp ' "$status_stdout"; then
		pass 'status reports invalid unit list and omits per-unit and stamp lines'
	else
		fail 'status reports invalid unit list and omits per-unit and stamp lines'
		sed 's/^/    /' "$status_stdout"
	fi
}

test_invalid_instance_config_marks_dependents_unknown() {
	make_named_host invalid-values
	printf 'HTTP_PORT=none\n' >>"$host_root/etc/aegis-forgejo/instance.local.env"
	snapshot_before=$(snapshot_host)
	expect_status_run 1 'status exits 1 on invalid instance.local.env'
	expect 'status prints instance validation error to stderr' grep -qF -- \
		'HTTP_PORT must be a port between 1024 and 65535' "$status_stderr"
	if [ "$(grep -vc '^valid: ' "$status_stdout")" -eq 10 ] &&
		[ "$(wc -l <"$status_stdout")" -eq 20 ] &&
		grep -qxF -- \
			"invalid: instance config $host_root/etc/aegis-forgejo/instance.env" \
			"$status_stdout" &&
		grep -qxF -- "unknown: app.ini $host_root/etc/forgejo/app.ini" \
			"$status_stdout" &&
		grep -qxF -- "unknown: hosts entry $host_root/etc/hosts" \
			"$status_stdout" &&
		grep -qxF -- 'unknown: route forgejo' "$status_stdout" &&
		grep -qxF -- 'unknown: admin user' "$status_stdout" &&
		grep -qxF -- \
			"unknown: api credential $host_root/etc/credstore.encrypted/aegis-forgejo-api" \
			"$status_stdout" &&
		grep -qxF -- 'unknown: package owner' "$status_stdout" &&
		grep -qxF -- 'unknown: mirror owner' "$status_stdout" &&
		grep -qxF -- 'unknown: release account' "$status_stdout" &&
		grep -qxF -- 'unknown: archives' "$status_stdout"; then
		pass 'status marks all dependent items unknown when instance.local.env is invalid'
	else
		fail 'status marks all dependent items unknown when instance.local.env is invalid'
		sed 's/^/    /' "$status_stdout"
	fi
	expect 'status leaves files unchanged on invalid instance.local.env' test \
		"$(snapshot_host)" = "$snapshot_before"

	make_named_host drifted-instance-env
	printf 'INSTANCE_URL=http://stale.test:3300\n' >"$host_root/etc/aegis-forgejo/instance.env"
	expect_status_run 1 'status exits 1 when managed instance.env drifted'
	expect 'drifted instance.env marks instance config invalid' grep -qxF -- \
		"invalid: instance config $host_root/etc/aegis-forgejo/instance.env" \
		"$status_stdout"
	expect 'drifted instance.env marks dependent app.ini unknown' grep -qxF -- \
		"unknown: app.ini $host_root/etc/forgejo/app.ini" "$status_stdout"

	make_named_host bad-local-mode
	chmod 600 "$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
	expect_status_run 1 'status exits 1 when instance.local.env has mode 600'
	expect 'mode 600 instance.local.env marks instance config invalid' grep -qxF -- \
		"invalid: instance config $host_root/etc/aegis-forgejo/instance.env" \
		"$status_stdout"
	chmod 666 "$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
	expect_status_run 1 'status exits 1 when instance.local.env has mode 666'
	expect 'mode 666 instance.local.env prints permissions error' grep -qF -- \
		'invalid permissions or owner' "$status_stderr"
}

test_defaults_host_valid
test_named_host_valid
test_unset_optional_keys
test_invalid_artifacts
test_installed_files_and_units
test_invalid_instance_config_marks_dependents_unknown
finish_tests
