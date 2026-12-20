#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

line_number_of() {
	grep -nF -- "$1" "$host_log" | head -n 1 | cut -d: -f1
}

test_first_configure() {
	make_host first
	expect_status 0 'configure passes on a host with the installed files' \
		aegis_forgejo configure
	expect 'configure creates instance.env from the example' cmp -s \
		"$forgejo_resources/instance.env.example" \
		"$host_root/etc/aegis-forgejo/instance.env"
	expect 'configure applies the tmpfiles file of the module' logged \
		"systemd-tmpfiles --create $host_root/etc/tmpfiles.d/aegis-forgejo.conf"
	expect 'the applied tmpfiles file is an installed file' test -f \
		"$host_root/etc/tmpfiles.d/aegis-forgejo.conf"
	tmpfiles_at=$(line_number_of 'systemd-tmpfiles --create')
	secrets_at=$(line_number_of 'forgejo generate secret')
	if [ -n "$tmpfiles_at" ] && [ -n "$secrets_at" ] &&
		[ "$tmpfiles_at" -lt "$secrets_at" ]; then
		pass 'configure applies the tmpfiles file before it creates the secrets'
	else
		fail 'configure applies the tmpfiles file before it creates the secrets'
	fi
	expect 'configure writes app.ini' test -s "$host_root/etc/forgejo/app.ini"
	expect 'configure adds no hosts file for localhost' \
		test ! -e "$host_root/etc/hosts"
	expect_status 0 'configure --check passes after configure' \
		aegis_forgejo configure --check
	expect_status 0 'a second configure passes' aegis_forgejo configure
}

test_configure_stops_at_first_failure() {
	make_host invalid-value
	write_instance_env HTTP_PORT=none
	expect_status 1 'configure fails for an invalid instance value' \
		aegis_forgejo configure
	if grep -q 'systemd-tmpfiles' "$host_log" ||
		[ -e "$host_root/etc/forgejo" ]; then
		fail 'configure runs no later job after an invalid instance value'
	else
		pass 'configure runs no later job after an invalid instance value'
	fi

	make_host failing-tmpfiles
	set_answer tmpfiles-status 1
	expect_status 1 'configure fails when systemd-tmpfiles fails' \
		aegis_forgejo configure
	expect 'configure creates no secret after a failed systemd-tmpfiles' \
		test ! -e "$host_root/etc/forgejo"

	make_host failing-generator
	write_instance_env HOST_NAME=forge.test
	set_answer generator-mode fails
	expect_status 1 'configure fails when the secret generator fails' \
		aegis_forgejo configure
	if [ -e "$host_root/etc/forgejo/app.ini" ] || [ -e "$host_root/etc/hosts" ]; then
		fail 'configure writes no app.ini and no hosts line after a failed secret'
	else
		pass 'configure writes no app.ini and no hosts line after a failed secret'
	fi
}

test_configure_needs_template_and_example() {
	for needed_file in app.ini.in instance.env.example; do
		make_host "missing-$needed_file"
		mv "$host_root/usr/local/share/aegis-forgejo/$needed_file" \
			"$host/$needed_file" || exit 1
		expect_status 1 "configure refuses without $needed_file" \
			aegis_forgejo configure
		if [ "$(cat "$command_output")" = "aegis-forgejo: missing \
$host_root/usr/local/share/aegis-forgejo/$needed_file" ] &&
			[ ! -e "$host_root/etc/aegis-forgejo" ] && [ ! -s "$host_log" ]; then
			pass "configure changes nothing without $needed_file"
		else
			fail "configure changes nothing without $needed_file"
		fi
		expect "configure without $needed_file prints only to the standard error" \
			test -z "$(aegis_forgejo configure 2>/dev/null)"
	done
}

test_check_refusals() {
	make_host check
	expect_status 1 'configure --check fails before the first configure' \
		aegis_forgejo configure --check
	aegis_forgejo configure >/dev/null 2>&1 || exit 1
	: >"$host_root/etc/forgejo/secrets/jwt_secret"
	expect_status 1 'configure --check fails for an empty secret file' \
		aegis_forgejo configure --check
	expect 'configure --check names the empty secret file' \
		output_has "$host_root/etc/forgejo/secrets/jwt_secret"
	aegis_forgejo configure >/dev/null 2>&1 || exit 1
	printf 'EXTRA = 1\n' >>"$host_root/etc/forgejo/app.ini"
	expect_status 1 'configure --check fails for an app.ini that is no render' \
		aegis_forgejo configure --check
}

missing_library_message() {
	printf 'aegis-forgejo: missing %s\n' \
		"$host_root/usr/local/bin/../libexec/aegis-forgejo"
}

test_command_needs_its_library_folder() {
	make_host no-entry-library
	library_dir=$host_root/usr/local/libexec/aegis-forgejo
	chmod 000 "$library_dir" || exit 1
	expect_status 1 'the command refuses a library folder that it cannot enter' \
		aegis_forgejo status
	chmod 755 "$library_dir" || exit 1
	expect 'the command names the library folder that it cannot enter' test \
		"$(cat "$command_output")" = "$(missing_library_message)"

	make_host missing-library
	mv "$host_root/usr/local/libexec/aegis-forgejo" "$host/library" || exit 1
	expect_status 1 'the command refuses without its library folder' \
		aegis_forgejo status
	expect 'the command names the missing library folder' test \
		"$(cat "$command_output")" = "$(missing_library_message)"
}

test_usage_and_install_errors() {
	make_host usage
	expect_status 2 'no command is a usage error' aegis_forgejo
	expect_status 2 'an unknown command is a usage error' aegis_forgejo restore
	expect_status 2 'an unknown option of configure is a usage error' \
		aegis_forgejo configure --force
	expect_status 2 'an argument of service is a usage error' \
		aegis_forgejo service now
	expect 'a usage error starts no command' test ! -s "$host_log"

	mkdir -p "$host/alone/bin" || exit 1
	cp "$forgejo_resources/aegis-forgejo" "$host/alone/bin/aegis-forgejo" ||
		exit 1
	expect_status 1 'the dispatcher fails without its installed jobs' \
		run_in_host "$host/alone/bin/aegis-forgejo" status
	expect 'the dispatcher names the missing folder' \
		output_has "missing $host/alone/bin/../libexec/aegis-forgejo"
}

test_read_only_commands_need_root_outside_a_test_root() {
	make_host no-test-root
	for read_only_command in status 'configure --check'; do
		# shellcheck disable=SC2086
		expect_status 1 "$read_only_command needs root without a test root" \
			env -u AEGIS_FORGEJO_TEST_ROOT "PATH=$host_bin:$PATH" \
			"$host_root/usr/local/bin/aegis-forgejo" $read_only_command
		expect "$read_only_command says that it needs root" \
			output_has "$read_only_command needs root"
	done
}

test_first_configure
test_configure_stops_at_first_failure
test_configure_needs_template_and_example
test_check_refusals
test_command_needs_its_library_folder
test_usage_and_install_errors
test_read_only_commands_need_root_outside_a_test_root
finish_tests
