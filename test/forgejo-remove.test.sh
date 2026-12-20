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

kept_data_intact() {
	[ "$(cat "$host_root/etc/aegis-forgejo/instance.env")" = \
		HOST_NAME=forge.test ] &&
		[ -s "$host_root/etc/forgejo/app.ini" ] &&
		[ "$(find "$host_root/etc/forgejo/secrets" -type f | wc -l)" -eq 4 ] &&
		[ "$(cat "$host_root/var/lib/forgejo/data/forgejo.db")" = data ]
}

test_removal() {
	make_installed_host removal
	expect 'all 20 managed files exist before removal' test \
		"$(installed_file_count)" -eq 20
	expect_status 0 'remove.sh succeeds' remove_module
	expect 'remove.sh stops and disables forgejo.service' logged \
		'systemctl disable --now forgejo.service'
	expect 'remove.sh removes managed hosts entry and keeps existing lines' test \
		"$(cat "$host_root/etc/hosts")" = '10.0.0.7 printer'
	if [ "$(installed_file_count)" -eq 0 ] &&
		[ ! -e "$host_root/usr/local/libexec/aegis-forgejo" ] &&
		[ ! -e "$host_root/usr/local/share/aegis-forgejo" ] &&
		[ ! -e "$host_root/var/lib/aegis-forgejo" ]; then
		pass 'remove.sh deletes installed files and empty managed directories'
	else
		fail 'remove.sh deletes installed files and empty managed directories'
	fi
	expect 'remove.sh preserves data, config and secrets' \
		kept_data_intact
	if output_has "  $host_root/var/lib/forgejo" &&
		output_has "  $host_root/etc/forgejo" &&
		output_has "  $host_root/etc/aegis-forgejo/instance.env" &&
		output_has '  forgejo package'; then
		pass 'remove.sh lists preserved paths and package'
	else
		fail 'remove.sh lists preserved paths and package'
	fi
	expect_status 0 'repeat remove.sh succeeds when already removed' \
		remove_module
}

test_failed_unit_disable_preserves_files() {
	make_installed_host failing-stop
	set_stub disable-status 1
	snapshot_before=$(snapshot_host)
	expect_status 1 'remove.sh fails when systemctl disable fails' remove_module
	expect 'remove.sh error notes that no files were removed' \
		output_has 'cannot stop and disable forgejo.service (no files removed)'
	expect 'remove.sh leaves all files unchanged when unit disable fails' \
		test "$(snapshot_host)" = "$snapshot_before"
}

test_missing_unit_is_skipped() {
	make_installed_host unknown-unit
	set_stub unit-load-state not-found
	expect_status 0 'remove.sh succeeds when unit LoadState is not-found' \
		remove_module
	if ! grep -q '^systemctl disable' "$host_log" &&
		[ "$(installed_file_count)" -eq 0 ]; then
		pass 'remove.sh skips missing unit and deletes installed files'
	else
		fail 'remove.sh skips missing unit and deletes installed files'
	fi
}

test_installed_units_list() {
	make_installed_host installed-list
	printf '%s\n' 'job.timer enable job' \
		>>"$host_root/usr/local/share/aegis-forgejo/units"
	expect_status 0 'remove.sh succeeds with extra unit in installed list' \
		remove_module
	if logged 'systemctl disable --now job.timer' &&
		logged 'systemctl disable --now forgejo.service'; then
		pass 'remove.sh disables every unit in installed list'
	else
		fail 'remove.sh disables every unit in installed list'
	fi

	make_installed_host module-list
	rm -f -- "$host_root/usr/local/share/aegis-forgejo/units"
	expect_status 0 'remove.sh succeeds when installed units list is missing' \
		remove_module
	expect 'remove.sh falls back to module units list' \
		logged 'systemctl disable --now forgejo.service'
}

test_removal_with_invalid_instance_env() {
	make_installed_host invalid-values
	printf 'HTTP_PORT=none\n' >"$host_root/etc/aegis-forgejo/instance.env"
	printf 'stamp\n' >"$host_root/var/lib/aegis-forgejo/kept.ok"
	expect_status 0 'remove.sh succeeds even with invalid instance.env' \
		remove_module
	if [ "$(installed_file_count)" -eq 0 ] &&
		[ "$(cat "$host_root/etc/hosts")" = '10.0.0.7 printer' ] &&
		[ -s "$host_root/var/lib/aegis-forgejo/kept.ok" ]; then
		pass 'remove.sh deletes managed files and keeps non-empty state directory'
	else
		fail 'remove.sh deletes managed files and keeps non-empty state directory'
	fi
}

test_removal
test_failed_unit_disable_preserves_files
test_missing_unit_is_skipped
test_installed_units_list
test_removal_with_invalid_instance_env
finish_tests
