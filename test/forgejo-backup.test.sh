#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

real_date=$(command -v date) || exit 1
real_zstd=$(command -v zstd) || exit 1
real_find=$(command -v find) || exit 1

cat >"$scratch/disable-service.sh" <<'EOF' || exit 1
sleep "$1"
printf '1\n' >"$2/stubs/enabled-forgejo.service"
if [ -n "${3:-}" ]; then
	exec sleep "$3"
fi
EOF

archive_has_expected_files() {
	archive_list=$(tar -I zstd -tf "$1") &&
		printf '%s\n' "$archive_list" | grep -qxF var/lib/forgejo/data/forgejo.db-wal &&
		printf '%s\n' "$archive_list" | grep -qxF etc/forgejo/app.ini &&
		printf '%s\n' "$archive_list" | grep -qxF etc/aegis-forgejo/instance.env &&
		printf '%s\n' "$archive_list" | grep -qxF etc/aegis-forgejo/instance.local.env
}

install_stamp_date_stub() {
	{
		printf '#!/bin/sh\nstub_host="%s"\nreal_date="%s"\n' \
			"$host" "$real_date"
		cat <<'EOF'
if [ "$#" -eq 2 ] && [ "$1" = -u ] && [ "$2" = +%Y%m%dT%H%M%SZ ] &&
	[ -f "$stub_host/stubs/backup-stamp" ]; then
	cat "$stub_host/stubs/backup-stamp"
	exit 0
fi
exec "$real_date" "$@"
EOF
	} >"$host_bin/date" || exit 1
	chmod +x "$host_bin/date" || exit 1
}

make_backup_host() {
	make_host "$1"
	mkdir -p "$host/backup" "$host_root/var/lib/forgejo/data" || exit 1
	printf 'db-bytes\n' >"$host_root/var/lib/forgejo/data/forgejo.db"
	printf 'wal-bytes\n' >"$host_root/var/lib/forgejo/data/forgejo.db-wal"
	write_instance_env HOST_NAME=forge.test BACKUP_KEEP=2 \
		"BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	install_stamp_date_stub
	: >"$host_log"
}

test_backup_validates_before_stopping_service() {
	make_host unset-dir
	mkdir -p "$host_root/var/lib/forgejo/data" || exit 1
	write_instance_env BACKUP_DIR=
	aegis_forgejo configure >/dev/null || exit 1
	: >"$host_log"
	expect_status 1 'backup.sh fails when BACKUP_DIR is unset' run_job backup.sh
	expect 'backup.sh reports unset BACKUP_DIR' output_has 'BACKUP_DIR is not set'
	expect 'backup.sh does not stop forgejo.service when BACKUP_DIR is unset' \
		test ! -s "$host_log"

	make_backup_host invalid-keep
	printf 'existing\n' >"$host/backup/forgejo-20261220T033000Z.tar.zst"
	printf 'stale\n' >"$host/backup/.forgejo-20261220T033000Z.tar.zst.tmp.abc"
	printf 'BACKUP_KEEP=0\n' >>"$host_root/etc/aegis-forgejo/instance.local.env"
	expect_status 1 'backup.sh fails on invalid BACKUP_KEEP' run_job backup.sh
	expect 'backup.sh does not stop forgejo.service on invalid BACKUP_KEEP' \
		test ! -s "$host_log"
	if [ -f "$host/backup/forgejo-20261220T033000Z.tar.zst" ] &&
		[ -f "$host/backup/.forgejo-20261220T033000Z.tar.zst.tmp.abc" ]; then
		pass 'invalid BACKUP_KEEP exits before deleting any archive or temp file'
	else
		fail 'invalid BACKUP_KEEP exits before deleting any archive or temp file'
	fi

	make_backup_host invalid-dir
	write_instance_env BACKUP_DIR=/
	expect_status 1 'backup.sh fails on invalid BACKUP_DIR' run_job backup.sh
	expect 'backup.sh does not stop forgejo.service on invalid BACKUP_DIR' \
		test ! -s "$host_log"
}

test_backup_retention_and_cleanup() {
	make_backup_host retention
	chmod 755 "$host/backup" || exit 1
	printf 'stale\n' >"$host/backup/.forgejo-20260101T000000Z.tar.zst.tmp.abc"
	printf 'keep-me\n' >"$host/backup/notes.txt"

	set_stub check-lock-on-start 1
	set_stub backup-stamp 20261221T033000Z
	expect_status 0 'first backup succeeds' run_job backup.sh
	archive1=$host/backup/forgejo-20261221T033000Z.tar.zst
	expect 'first backup prints Created backup line' \
		output_has "Created backup: $archive1"
	expect 'backup stops forgejo.service' logged 'systemctl stop forgejo.service'
	expect 'backup restarts enabled forgejo.service before releasing lock' \
		logged 'systemctl start forgejo.service'
	expect 'backup still holds lock when restarting forgejo.service' \
		logged 'lock-held-on-start'
	expect 'backup sets BACKUP_DIR mode 700' test \
		"$(stat -c %a "$host/backup")" = 700
	expect 'backup sets archive mode 600' test "$(stat -c %a "$archive1")" = 600
	expect 'backup removes stale temporary archive' test \
		! -e "$host/backup/.forgejo-20260101T000000Z.tar.zst.tmp.abc"
	expect 'backup preserves foreign files in BACKUP_DIR' test \
		"$(cat "$host/backup/notes.txt")" = keep-me
	expect 'archive contains forgejo.db-wal, app.ini and instance.env' \
		archive_has_expected_files "$archive1"

	: >"$host_log"
	expect_status 1 'same-second duplicate archive name is refused' \
		run_job backup.sh
	expect 'duplicate refusal occurs before stopping forgejo.service' \
		test ! -s "$host_log"

	set_stub backup-stamp 20261222T033000Z
	expect_status 0 'second backup succeeds' run_job backup.sh
	archive2=$host/backup/forgejo-20261222T033000Z.tar.zst
	expect 'two backups stay within BACKUP_KEEP=2' test \
		-f "$archive1" -a -f "$archive2"

	set_stub backup-stamp 20261223T033000Z
	expect_status 0 'third backup succeeds and prunes oldest' run_job backup.sh
	archive3=$host/backup/forgejo-20261223T033000Z.tar.zst
	if [ ! -e "$archive1" ] && [ -f "$archive2" ] && [ -f "$archive3" ] &&
		[ -f "$host/backup/notes.txt" ]; then
		pass 'retention deletes only oldest archive and preserves foreign files'
	else
		fail 'retention deletes only oldest archive and preserves foreign files'
	fi

	make_backup_host back-to-back
	rm -f -- "$host_bin/date"
	expect_status 0 'back-to-back first backup succeeds' run_job backup.sh
	expect_status 0 'back-to-back second backup waits a second and succeeds' \
		run_job backup.sh
	expect 'back-to-back backups keep two distinct archives' test \
		"$(find "$host/backup" -maxdepth 1 -type f -name 'forgejo-*.tar.zst' | wc -l)" \
		-eq 2
}

test_failed_tar_preserves_archives_and_cleans_temp() {
	make_backup_host failing-tar
	set_stub backup-stamp 20261221T033000Z
	run_job backup.sh >/dev/null || exit 1
	archive1=$host/backup/forgejo-20261221T033000Z.tar.zst

	write_stub "$host_bin/tar" <<'EOF'
exit 1
EOF
	: >"$host_log"
	set_stub check-lock-on-start 1
	set_stub backup-stamp 20261222T033000Z
	expect_status 1 'backup.sh fails when tar fails' run_job backup.sh
	expect 'failed tar restarts enabled forgejo.service' \
		logged 'systemctl start forgejo.service'
	expect 'failed tar still holds lock while restarting forgejo.service' \
		logged 'lock-held-on-start'
	if [ -f "$archive1" ] &&
		[ -z "$(find "$host/backup" -maxdepth 1 -name '.forgejo-*')" ]; then
		pass 'failed tar keeps existing archive and cleans up temp file'
	else
		fail 'failed tar keeps existing archive and cleans up temp file'
	fi

	rm -f -- "$host_bin/tar"
	{
		printf '#!/bin/sh\nreal_zstd="%s"\n' "$real_zstd"
		cat <<'EOF'
if [ "${1:-}" = -t ]; then
	exit 1
fi
exec "$real_zstd" "$@"
EOF
	} >"$host_bin/zstd" || exit 1
	chmod +x "$host_bin/zstd" || exit 1
	set_stub backup-stamp 20261223T033000Z
	expect_status 1 'backup.sh fails when zstd -t fails after compression' \
		run_job backup.sh
	expect 'zstd -t failure reports zstd check failure' \
		output_has 'archive failed zstd check'
	if [ -f "$archive1" ] &&
		[ ! -e "$host/backup/forgejo-20261223T033000Z.tar.zst" ] &&
		[ -z "$(find "$host/backup" -maxdepth 1 -name '.forgejo-*')" ]; then
		pass 'failed zstd -t keeps existing archive and cleans up temp file'
	else
		fail 'failed zstd -t keeps existing archive and cleans up temp file'
	fi
	rm -f -- "$host_bin/zstd"

	make_backup_host unvalidatable
	write_instance_env HOST_NAME=forge.test BACKUP_KEEP=1 \
		"BACKUP_DIR=$host/backup"
	set_stub backup-stamp 20261221T033000Z
	run_job backup.sh >/dev/null || exit 1
	good_keep1=$host/backup/forgejo-20261221T033000Z.tar.zst
	ln "$host_root/etc/forgejo/app.ini" "$host_root/var/lib/forgejo/data/hl" ||
		exit 1
	set_stub backup-stamp 20261222T033000Z
	expect_status 1 'backup.sh refuses un-restorable archive with cross-subtree hardlink' \
		run_job backup.sh
	expect 'backup refusal reports unsafe hardlink target' \
		output_has 'unsafe hardlink target in archive'
	if [ -f "$good_keep1" ] &&
		[ ! -e "$host/backup/forgejo-20261222T033000Z.tar.zst" ] &&
		[ -z "$(find "$host/backup" -maxdepth 1 -name '.forgejo-*')" ]; then
		pass 'un-restorable backup preserves last good archive under BACKUP_KEEP=1'
	else
		fail 'un-restorable backup preserves last good archive under BACKUP_KEEP=1'
	fi
	rm -f -- "$host_root/var/lib/forgejo/data/hl"

	make_backup_host restart-fail
	write_instance_env HOST_NAME=forge.test BACKUP_KEEP=1 \
		"BACKUP_DIR=$host/backup"
	set_stub backup-stamp 20261221T033000Z
	run_job backup.sh >/dev/null || exit 1
	kept_prev=$host/backup/forgejo-20261221T033000Z.tar.zst
	set_stub start-status 1
	set_stub backup-stamp 20261222T033000Z
	expect_status 1 'backup.sh fails when restarting forgejo.service fails' \
		run_job backup.sh
	expect 'failed restart preserves previous archive under BACKUP_KEEP=1' \
		test -f "$kept_prev"

	make_backup_host find-fail
	{
		printf '#!/bin/sh\nreal_find="%s"\n' "$real_find"
		cat <<'EOF'
case " $* " in
	*' -printf %f\n '*)
		printf 'forgejo-20261221T033000Z.tar.zst\n'
		exit 1
		;;
esac
exec "$real_find" "$@"
EOF
	} >"$host_bin/find" || exit 1
	chmod +x "$host_bin/find" || exit 1
	set_stub backup-stamp 20261221T033000Z
	expect_status 1 'backup.sh fails when retention find exits non-zero' \
		run_job backup.sh
	expect 'retention find failure reports listing error' \
		output_has 'cannot list backup directory'
	rm -f -- "$host_bin/find"

	make_backup_host sort-fail
	write_instance_env HOST_NAME=forge.test BACKUP_KEEP=1 \
		"BACKUP_DIR=$host/backup"
	set_stub backup-stamp 20261221T033000Z
	run_job backup.sh >/dev/null || exit 1
	kept_sort=$host/backup/forgejo-20261221T033000Z.tar.zst
	write_stub "$host_bin/sort" <<'EOF'
printf '%s\n' forgejo-20261221T033000Z.tar.zst forgejo-20261222T033000Z.tar.zst
exit 2
EOF
	set_stub backup-stamp 20261222T033000Z
	expect_status 1 'backup.sh fails when retention sort exits non-zero' \
		run_job backup.sh
	expect 'retention sort failure reports sort error' \
		output_has 'cannot sort backup archives'
	expect 'retention sort failure deletes no archive' test -f "$kept_sort"
	rm -f -- "$host_bin/sort"
}

test_resume_and_stamp_and_dispatcher() {
	make_backup_host resume
	set_stub enabled-forgejo.service 0
	expect_status 0 'resume.sh succeeds when forgejo.service is enabled' \
		run_job resume.sh
	expect 'resume.sh starts enabled forgejo.service' logged \
		'systemctl start forgejo.service'

	: >"$host_log"
	set_stub enabled-forgejo.service 1
	expect_status 0 'resume.sh succeeds when forgejo.service is disabled' \
		run_job resume.sh
	expect 'resume.sh skips starting disabled forgejo.service' \
		not_logged_regex '^systemctl start '

	: >"$host_log"
	set_stub enabled-forgejo.service 0
	set_stub backup-stamp 20261224T033000Z
	expect_status 0 'backup completes and restarts enabled service under lock' \
		run_job backup.sh
	expect_status 1 'later resume timeout under competing lock cannot undo restart' \
		run_in_host flock "$host_root/run/aegis-forgejo.lock" \
		"$host_root/usr/local/libexec/aegis-forgejo/resume.sh"
	expect 'enabled service was already started before lock release' logged \
		'systemctl start forgejo.service'

	: >"$host_log"
	set_stub enabled-forgejo.service 0
	expect_status 1 'resume.sh times out without starting while lock stays busy' \
		run_in_host flock "$host_root/run/aegis-forgejo.lock" \
		"$host_root/usr/local/libexec/aegis-forgejo/resume.sh"
	expect 'locked resume.sh never calls systemctl start' \
		not_logged_regex '^systemctl start '

	: >"$host_log"
	set_stub enabled-forgejo.service 0
	run_in_host flock "$host_root/run/aegis-forgejo.lock" \
		sh "$scratch/disable-service.sh" 1 "$host" &
	holder_pid=$!
	sleep 0.2
	expect_status 0 'resume.sh waits for lock and observes disable transition' \
		run_in_host env AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS=5 \
		"$host_root/usr/local/libexec/aegis-forgejo/resume.sh"
	wait "$holder_pid" || exit 1
	expect 'resume.sh skips start when service disabled under lock' \
		not_logged_regex '^systemctl start '

	: >"$host_log"
	set_stub enabled-forgejo.service 0
	flock -F "$host_root/run/aegis-forgejo.lock" \
		sh "$scratch/disable-service.sh" 0.5 "$host" 4 >/dev/null 2>&1 &
	holder_pid=$!
	sleep 0.1
	expect_status 0 'resume.sh exits during held lock when service is disabled' \
		run_in_host env AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS=2 \
		"$host_root/usr/local/libexec/aegis-forgejo/resume.sh"
	expect 'resume.sh exited before lock holder released lock' \
		kill -0 "$holder_pid"
	kill "$holder_pid" 2>/dev/null || true
	wait "$holder_pid" 2>/dev/null || true
	expect 'lock holder released lock immediately on kill' \
		flock -n "$host_root/run/aegis-forgejo.lock" true
	expect 'tick-disabled resume.sh never calls systemctl start' \
		not_logged_regex '^systemctl start '

	: >"$host_log"
	set_stub enabled-forgejo.service 0
	write_stub "$host_bin/flock" <<'EOF'
exit 65
EOF
	started_at=$(date +%s)
	expect_status 1 'resume.sh fails immediately on non-contention flock error' \
		run_in_host env AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS=5 \
		"$host_root/usr/local/libexec/aegis-forgejo/resume.sh"
	expect 'non-contention flock error exits without waiting for timeout' test \
		"$(($(date +%s) - started_at))" -lt 2
	expect 'non-contention flock error reports flock exit status' \
		output_has '(flock exit 65)'
	rm -f -- "$host_bin/flock"

	expect_status 0 'write-stamp.sh writes backup.ok' \
		run_job write-stamp.sh backup
	expect 'backup.ok has mode 644 and non-empty timestamp' test \
		-s "$host_root/var/lib/aegis-forgejo/backup.ok" -a \
		"$(stat -c %a "$host_root/var/lib/aegis-forgejo/backup.ok")" = 644
	expect_status 2 'write-stamp.sh rejects invalid stamp name' \
		run_job write-stamp.sh ../bad
	expect_status 2 'write-stamp.sh rejects multi-line stamp name' \
		run_job write-stamp.sh "$(printf 'backup\nevil')"
	expect 'multi-line stamp name creates no extra stamp file' test \
		"$(find "$host_root/var/lib/aegis-forgejo" -maxdepth 1 -type f | wc -l)" \
		-eq 1

	set_stub next-invocation-id inv-123
	set_stub journal-output 'Created backup: /var/backups/forgejo-test.tar.zst'
	expect_status 0 'aegis-forgejo backup starts backup unit and prints log' \
		aegis_forgejo backup
	expect 'aegis-forgejo backup invokes systemctl start on backup unit' \
		logged 'systemctl start aegis-forgejo-backup.service'
	expect 'aegis-forgejo backup prints invocation journal output' \
		output_has 'Created backup: /var/backups/forgejo-test.tar.zst'

	rm -f -- "$host/stubs/next-invocation-id"
	set_stub invocation-id inv-123
	set_stub journal-output 'Created backup: /var/backups/old.tar.zst'
	expect_status 0 'aegis-forgejo backup succeeds with explicit message when id unchanged' \
		aegis_forgejo backup
	expect 'unchanged id success emits explicit result instead of empty output' \
		output_has 'Backup unit succeeded: aegis-forgejo-backup.service'

	set_stub start-status 1
	set_stub next-invocation-id inv-124
	set_stub journal-output 'aegis-forgejo: BACKUP_DIR is not set'
	expect_status 1 'aegis-forgejo backup exits 1 when backup unit fails' \
		aegis_forgejo backup
	expect 'aegis-forgejo backup prints failure journal output' \
		output_has 'aegis-forgejo: BACKUP_DIR is not set'

	rm -f -- "$host/stubs/next-invocation-id"
	set_stub invocation-id inv-123
	set_stub journal-output 'Created backup: /var/backups/stale-old-run.tar.zst'
	expect_status 1 'aegis-forgejo backup exits 1 when start fails before new run' \
		aegis_forgejo backup
	expect 'stale InvocationID does not print previous run log' \
		output_lacks 'stale-old-run'

	set_stub show-fail-once 1
	set_stub invocation-id inv-123
	set_stub journal-output 'OLD JOURNAL ENTRY'
	expect_status 1 'aegis-forgejo backup exits 1 when initial InvocationID lookup fails' \
		aegis_forgejo backup
	expect 'failed initial lookup never prints previous InvocationID log' \
		output_lacks 'OLD JOURNAL ENTRY'
}

test_backup_validates_before_stopping_service
test_backup_retention_and_cleanup
test_failed_tar_preserves_archives_and_cleans_temp
test_resume_and_stamp_and_dispatcher
finish_tests
