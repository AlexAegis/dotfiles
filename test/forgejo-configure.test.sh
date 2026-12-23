#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

line_number_of() {
	grep -nF -- "$1" "$host_log" | head -n 1 | cut -d: -f1
}

test_first_configure() {
	make_host first
	mkdir -p "$host/backup-parent" || exit 1
	chmod 755 "$host/backup-parent" || exit 1
	auto_backup=$host/backup-parent/forgejo
	mkdir -p "$host_root/etc/aegis-forgejo" || exit 1
	printf 'INSTANCE_URL=http://localhost:3300\nBACKUP_DIR=\n' \
		>"$host_root/etc/aegis-forgejo/instance.env" || exit 1
	printf 'BACKUP_DIR=%s\n' "$auto_backup" \
		>"$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
	chmod 644 "$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
	expect_status 0 'configure succeeds after manifest install and creates BACKUP_DIR' \
		aegis_forgejo configure
	expect 'configure syncs stale instance.env to instance.env.example' cmp -s \
		"$forgejo_resources/instance.env.example" \
		"$host_root/etc/aegis-forgejo/instance.env"
	expect 'configure preserves instance.local.env overrides' grep -qxF \
		"BACKUP_DIR=$auto_backup" \
		"$host_root/etc/aegis-forgejo/instance.local.env"
	if [ -d "$auto_backup" ] && [ "$(stat -c %a "$auto_backup")" = 700 ] &&
		[ "$(stat -c %a "$host/backup-parent")" = 755 ]; then
		pass 'configure creates BACKUP_DIR at mode 700 without tightening parent mode'
	else
		fail 'configure creates BACKUP_DIR at mode 700 without tightening parent mode'
	fi
	expect 'configure runs systemd-tmpfiles on installed config' logged \
		"systemd-tmpfiles --create $host_root/etc/tmpfiles.d/aegis-forgejo.conf"
	expect 'tmpfiles config exists under installed root' test -f \
		"$host_root/etc/tmpfiles.d/aegis-forgejo.conf"
	tmpfiles_at=$(line_number_of 'systemd-tmpfiles --create')
	secrets_at=$(line_number_of 'forgejo generate secret')
	if [ -n "$tmpfiles_at" ] && [ -n "$secrets_at" ] &&
		[ "$tmpfiles_at" -lt "$secrets_at" ]; then
		pass 'configure runs systemd-tmpfiles before generating secrets'
	else
		fail 'configure runs systemd-tmpfiles before generating secrets'
	fi
	expect 'configure writes app.ini' test -s "$host_root/etc/forgejo/app.ini"
	expect 'configure adds default code.alexaegis.hu entry to /etc/hosts' \
		grep -qxF '127.0.0.1 code.alexaegis.hu # aegis-forgejo' \
		"$host_root/etc/hosts"
	expect_status 0 'configure --check succeeds after configure' \
		aegis_forgejo configure --check
	expect_status 0 'configure is idempotent on repeat run' aegis_forgejo configure

	write_instance_env INSTANCE_URL=http://localhost:3300 "BACKUP_DIR=$auto_backup"
	expect_status 0 'configure removes /etc/hosts entry when overridden to localhost' \
		aegis_forgejo configure
	expect 'localhost override leaves no managed /etc/hosts entry' test \
		"$(grep -c '# aegis-forgejo$' "$host_root/etc/hosts" || true)" -eq 0

	umask_backup=$host/new-parent-umask/forgejo
	write_instance_env "BACKUP_DIR=$umask_backup"
	expect_status 0 'configure creates missing backup parent under umask 077 cleanly' \
		sh -c 'umask 077 && exec "$@"' sh env \
		"PATH=$host_bin:$PATH" "AEGIS_FORGEJO_TEST_ROOT=$host_root" \
		AEGIS_FORGEJO_TEST_HEALTH_WAIT_SECONDS=1 \
		AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS=1 \
		"$host_root/usr/local/bin/aegis-forgejo" configure
	expect 'missing backup parent gets mode 755 despite caller umask 077' \
		test "$(stat -c %a "$host/new-parent-umask")" = 755
	expect 'created BACKUP_DIR gets mode 700 despite caller umask 077' \
		test "$(stat -c %a "$umask_backup")" = 700
}

test_configure_stops_at_first_failure() {
	make_host invalid-value
	write_instance_env HTTP_PORT=none BACKUP_DIR=
	expect_status 1 'configure fails on invalid instance.local.env' \
		aegis_forgejo configure
	if grep -q 'systemd-tmpfiles' "$host_log" ||
		[ -e "$host_root/etc/forgejo" ]; then
		fail 'configure aborts before later steps on invalid instance.local.env'
	else
		pass 'configure aborts before later steps on invalid instance.local.env'
	fi

	make_host unsafe-backup-dirs
	mkdir -p "$host_root/var/lib/forgejo" "$host_root/etc/forgejo" \
		"$host/outside-target/sub" || exit 1
	chmod 755 "$host/outside-target" "$host/outside-target/sub" || exit 1
	ln -s "$host/outside-target" "$host/sym-backup" || exit 1
	printf 'x\n' >"$host/file-backup"
	for bad_backup in / "$host_root/etc/forgejo" "$host_root/etc" \
		"$host/sym-backup" "$host/sym-backup/" "$host/sym-backup/." \
		"$host/outside-target/missing/.." "$host/outside-target/sub/.." \
		"$host/file-backup"; do
		: >"$host_log"
		write_instance_env "BACKUP_DIR=$bad_backup"
		expect_status 1 "configure refuses unsafe BACKUP_DIR: $bad_backup" \
			aegis_forgejo configure
		expect "unsafe BACKUP_DIR aborts before systemd-tmpfiles: $bad_backup" \
			test ! -s "$host_log"
	done
	expect 'unsafe BACKUP_DIR leaves outside-target mode untouched at 755' \
		test "$(stat -c %a "$host/outside-target")" = 755
	expect 'unsafe .. BACKUP_DIR does not create missing subdirectory' \
		test ! -e "$host/outside-target/missing"

	make_host failing-tmpfiles
	write_instance_env "BACKUP_DIR=$host/backup"
	set_stub tmpfiles-status 1
	expect_status 1 'configure fails when systemd-tmpfiles fails' \
		aegis_forgejo configure
	expect 'configure skips secrets when systemd-tmpfiles fails' \
		test ! -e "$host_root/etc/forgejo"

	make_host failing-generator
	write_instance_env INSTANCE_URL=http://forge.test:3300 "BACKUP_DIR=$host/backup"
	set_stub generator-mode fails
	expect_status 1 'configure fails when secret generation fails' \
		aegis_forgejo configure
	if [ -e "$host_root/etc/forgejo/app.ini" ] || [ -e "$host_root/etc/hosts" ]; then
		fail 'configure skips app.ini and /etc/hosts when secret generation fails'
	else
		pass 'configure skips app.ini and /etc/hosts when secret generation fails'
	fi
}

test_configure_requires_template_and_example() {
	for needed_file in app.ini.in instance.env.example; do
		make_host "missing-$needed_file"
		mv "$host_root/usr/local/share/aegis-forgejo/$needed_file" \
			"$host/$needed_file" || exit 1
		expect_status 1 "configure fails when $needed_file is missing" \
			aegis_forgejo configure
		if [ "$(cat "$command_output")" = "aegis-forgejo: missing \
$host_root/usr/local/share/aegis-forgejo/$needed_file" ] &&
			[ ! -e "$host_root/etc/aegis-forgejo" ] && [ ! -s "$host_log" ]; then
			pass "configure makes no changes when $needed_file is missing"
		else
			fail "configure makes no changes when $needed_file is missing"
		fi
		expect "configure writes missing $needed_file error only to stderr" \
			test -z "$(aegis_forgejo configure 2>/dev/null)"
	done
}

test_check_failures() {
	make_host check
	write_instance_env "BACKUP_DIR=$host/backup"
	rm -f -- "$host_root/etc/aegis-forgejo/instance.env"
	expect_status 1 'configure --check fails before initial configure' \
		aegis_forgejo configure --check
	aegis_forgejo configure >/dev/null 2>&1 || exit 1
	printf 'INSTANCE_URL=http://drifted.test:3300\n' \
		>"$host_root/etc/aegis-forgejo/instance.env"
	expect_status 1 'configure --check fails when managed instance.env drifts' \
		aegis_forgejo configure --check
	aegis_forgejo configure >/dev/null 2>&1 || exit 1
	: >"$host_root/etc/forgejo/secrets/jwt_secret"
	expect_status 1 'configure --check fails on empty secret file' \
		aegis_forgejo configure --check
	expect 'configure --check reports empty secret path' \
		output_has "$host_root/etc/forgejo/secrets/jwt_secret"
	aegis_forgejo configure >/dev/null 2>&1 || exit 1
	printf 'EXTRA = 1\n' >>"$host_root/etc/forgejo/app.ini"
	expect_status 1 'configure --check fails when app.ini differs from template' \
		aegis_forgejo configure --check
}

missing_library_message() {
	printf 'aegis-forgejo: missing %s\n' \
		"$host_root/usr/local/bin/../libexec/aegis-forgejo"
}

test_dispatcher_requires_libexec_dir() {
	make_host no-entry-library
	library_dir=$host_root/usr/local/libexec/aegis-forgejo
	chmod 000 "$library_dir" || exit 1
	expect_status 1 'dispatcher fails when libexec directory is not searchable' \
		aegis_forgejo status
	chmod 755 "$library_dir" || exit 1
	expect 'dispatcher reports unsearchable libexec directory' test \
		"$(cat "$command_output")" = "$(missing_library_message)"

	make_host missing-library
	mv "$host_root/usr/local/libexec/aegis-forgejo" "$host/library" || exit 1
	expect_status 1 'dispatcher fails when libexec directory is missing' \
		aegis_forgejo status
	expect 'dispatcher reports missing libexec directory' test \
		"$(cat "$command_output")" = "$(missing_library_message)"
}

test_usage_and_install_errors() {
	make_host usage
	expect_status 2 'missing subcommand exits 2' aegis_forgejo
	expect_status 2 'unknown subcommand exits 2' aegis_forgejo unknown-command
	expect_status 2 'unknown configure flag exits 2' \
		aegis_forgejo configure --force
	expect_status 2 'unexpected service argument exits 2' \
		aegis_forgejo service now
	expect_status 2 'unknown setup flag exits 2' \
		aegis_forgejo setup --force
	expect_status 2 'extra setup argument exits 2' \
		aegis_forgejo setup --no-prompt extra
	expect_status 2 'token without role exits 2' \
		aegis_forgejo token
	expect_status 2 'token with invalid role exits 2' \
		aegis_forgejo token admin
	expect_status 2 'unexpected password argument exits 2' \
		aegis_forgejo password secret
	expect_status 2 'unexpected backup argument exits 2' \
		aegis_forgejo backup now
	expect_status 2 'export without directory exits 2' \
		aegis_forgejo export
	expect_status 2 'export with flag argument exits 2' \
		aegis_forgejo export -h
	expect_status 2 'export with extra argument exits 2' \
		aegis_forgejo export /tmp/out extra
	expect_status 2 'restore without archive exits 2' \
		aegis_forgejo restore
	expect_status 2 'restore --verify without archive exits 2' \
		aegis_forgejo restore --verify
	expect_status 2 'restore with short flag exits 2' \
		aegis_forgejo restore -h
	expect_status 2 'restore with dash archive exits 2' \
		aegis_forgejo restore -
	expect_status 2 'restore --verify with unknown option exits 2' \
		aegis_forgejo restore --verify --unknown
	expect_status 2 'restore --verify with dash archive exits 2' \
		aegis_forgejo restore --verify -
	expect_status 2 'restore with unknown option exits 2' \
		aegis_forgejo restore --force /tmp/a.tar.zst
	expect_status 2 'restore with extra argument exits 2' \
		aegis_forgejo restore /tmp/a.tar.zst extra
	expect 'usage errors invoke no commands' test ! -s "$host_log"

	mkdir -p "$host/alone/bin" || exit 1
	cp "$forgejo_resources/aegis-forgejo" "$host/alone/bin/aegis-forgejo" ||
		exit 1
	expect_status 1 'standalone dispatcher fails without installed scripts' \
		run_in_host "$host/alone/bin/aegis-forgejo" status
	expect 'standalone dispatcher reports missing libexec path' \
		output_has "missing $host/alone/bin/../libexec/aegis-forgejo"
}

test_read_only_commands_require_root_without_test_root() {
	make_host no-test-root
	for read_only_command in status 'configure --check' backup \
		'restore --verify /tmp/archive.tar.zst' 'export /tmp/out'; do
		# shellcheck disable=SC2086
		expect_status 1 "$read_only_command fails without root or test root" \
			env -u AEGIS_FORGEJO_TEST_ROOT "PATH=$host_bin:$PATH" \
			"$host_root/usr/local/bin/aegis-forgejo" $read_only_command
		expected_prefix=$read_only_command
		case $read_only_command in
			'restore --verify '*) expected_prefix='restore --verify' ;;
			'export '*) expected_prefix='export' ;;
		esac
		expect "$expected_prefix reports root requirement" \
			output_has "$expected_prefix requires root"
	done
}

test_first_configure
test_configure_stops_at_first_failure
test_configure_requires_template_and_example
test_check_failures
test_dispatcher_requires_libexec_dir
test_usage_and_install_errors
test_read_only_commands_require_root_without_test_root
finish_tests
