#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

remove_module() {
	run_in_host sh "$forgejo_resources/remove.sh"
}

make_installed_host() {
	make_host "$1"
	printf '%s\n' '10.0.0.7 printer' >"$host_root/etc/hosts"
	write_instance_env HOST_NAME=forge.test
	aegis_forgejo configure >/dev/null || exit 1
	mkdir -p "$host_root/var/lib/forgejo/data" || exit 1
	printf 'data\n' >"$host_root/var/lib/forgejo/data/forgejo.db"
	: >"$host_log"
}

installed_file_count() {
	find "$host_root/usr/local" "$host_root/etc/tmpfiles.d" \
		"$host_root/etc/pacman.d" -type f | wc -l
}

kept_data_is_complete() {
	[ "$(cat "$host_root/etc/aegis-forgejo/instance.env")" = \
		HOST_NAME=forge.test ] &&
		[ -s "$host_root/etc/forgejo/app.ini" ] &&
		[ "$(find "$host_root/etc/forgejo/secrets" -type f | wc -l)" -eq 4 ] &&
		[ "$(cat "$host_root/var/lib/forgejo/data/forgejo.db")" = data ]
}

test_removal() {
	make_installed_host removal
	expect 'the host has the installed files before the removal' test \
		"$(installed_file_count)" -eq 20
	expect_status 0 'remove.sh passes' remove_module
	expect 'remove.sh stops and disables the unit of the list' logged \
		'systemctl disable --now forgejo.service'
	expect 'remove.sh removes the hosts line and keeps the other lines' test \
		"$(cat "$host_root/etc/hosts")" = '10.0.0.7 printer'
	if [ "$(installed_file_count)" -eq 0 ] &&
		[ ! -e "$host_root/usr/local/libexec/aegis-forgejo" ] &&
		[ ! -e "$host_root/usr/local/share/aegis-forgejo" ] &&
		[ ! -e "$host_root/var/lib/aegis-forgejo" ]; then
		pass 'remove.sh removes the installed files and the empty folders'
	else
		fail 'remove.sh removes the installed files and the empty folders'
	fi
	expect 'remove.sh keeps the data, the configuration and the secrets' \
		kept_data_is_complete
	if output_has "  $host_root/var/lib/forgejo" &&
		output_has "  $host_root/etc/forgejo" &&
		output_has "  $host_root/etc/aegis-forgejo/instance.env" &&
		output_has '  the forgejo package'; then
		pass 'remove.sh prints what stays'
	else
		fail 'remove.sh prints what stays'
	fi
	expect_status 0 'a second remove.sh passes with nothing installed' \
		remove_module
}

test_failing_unit_stop_removes_no_file() {
	make_installed_host failing-stop
	set_answer disable-status 1
	snapshot_before=$(snapshot_host)
	expect_status 1 'remove.sh fails when a unit does not stop' remove_module
	expect 'remove.sh says that it removed no file' \
		output_has 'cannot stop and disable forgejo.service, no file removed'
	expect 'remove.sh with a failing unit stop removes no file and no line' \
		test "$(snapshot_host)" = "$snapshot_before"
}

test_unknown_unit_is_skipped() {
	make_installed_host unknown-unit
	set_answer unit-load-state not-found
	expect_status 0 'remove.sh passes when systemd does not know the unit' \
		remove_module
	if ! grep -q '^systemctl disable' "$host_log" &&
		[ "$(installed_file_count)" -eq 0 ]; then
		pass 'remove.sh disables no unknown unit and removes the files'
	else
		fail 'remove.sh disables no unknown unit and removes the files'
	fi
}

test_units_of_the_installed_list() {
	make_installed_host installed-list
	printf '%s\n' 'job.timer enable job' \
		>>"$host_root/usr/local/share/aegis-forgejo/units"
	expect_status 0 'remove.sh passes with a unit that only the host lists' \
		remove_module
	if logged 'systemctl disable --now job.timer' &&
		logged 'systemctl disable --now forgejo.service'; then
		pass 'remove.sh stops and disables each unit of the installed list'
	else
		fail 'remove.sh stops and disables each unit of the installed list'
	fi

	make_installed_host module-list
	rm -f -- "$host_root/usr/local/share/aegis-forgejo/units"
	expect_status 0 'remove.sh passes without an installed unit list' \
		remove_module
	expect 'remove.sh reads the unit list of the module without an installed one' \
		logged 'systemctl disable --now forgejo.service'
}

test_removal_with_invalid_instance_values() {
	make_installed_host invalid-values
	printf 'HTTP_PORT=none\n' >"$host_root/etc/aegis-forgejo/instance.env"
	printf 'stamp\n' >"$host_root/var/lib/aegis-forgejo/kept.ok"
	expect_status 0 'remove.sh passes with invalid instance values' \
		remove_module
	if [ "$(installed_file_count)" -eq 0 ] &&
		[ "$(cat "$host_root/etc/hosts")" = '10.0.0.7 printer' ] &&
		[ -s "$host_root/var/lib/aegis-forgejo/kept.ok" ]; then
		pass 'remove.sh removes the files and keeps a state folder with a file'
	else
		fail 'remove.sh removes the files and keeps a state folder with a file'
	fi
}

test_removal
test_failing_unit_stop_removes_no_file
test_unknown_unit_is_skipped
test_units_of_the_installed_list
test_removal_with_invalid_instance_values
finish_tests
