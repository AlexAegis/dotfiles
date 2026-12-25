#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

remove_module() {
	run_in_host env -u SUDO_USER -u XDG_CONFIG_HOME "HOME=$host/home" \
		sh "$forgejo_resources/remove.sh"
}

make_installed_host() {
	make_host "$1"
	printf '%s\n' '10.0.0.7 printer' >"$host_root/etc/hosts"
	write_instance_env INSTANCE_URL=http://forge.test:3300 "BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	mkdir -p "$host_root/var/lib/forgejo/data" || exit 1
	printf 'data\n' >"$host_root/var/lib/forgejo/data/forgejo.db"
	: >"$host_log"
}

installed_file_count() {
	find "$host_root/usr/local" "$host_root/etc/tmpfiles.d" \
		"$host_root/etc/pacman.d" "$host_root/etc/systemd" -type f | wc -l
}

kept_data_intact() {
	cmp -s "$forgejo_resources/instance.env.example" \
		"$host_root/etc/aegis-forgejo/instance.env" &&
		grep -qxF INSTANCE_URL=http://forge.test:3300 \
			"$host_root/etc/aegis-forgejo/instance.local.env" &&
		[ -s "$host_root/etc/forgejo/app.ini" ] &&
		[ "$(find "$host_root/etc/forgejo/secrets" -type f | wc -l)" -eq 4 ] &&
		[ "$(cat "$host_root/var/lib/forgejo/data/forgejo.db")" = data ]
}

test_removal() {
	make_installed_host removal
	expect 'all 51 managed files exist before removal' test \
		"$(installed_file_count)" -eq 51
	expect_status 0 'remove.sh succeeds' remove_module
	expect 'remove.sh stops and disables forgejo.service' logged \
		'systemctl disable --now forgejo.service'
	expect 'remove.sh stops and disables aegis-forgejo-backup.timer' logged \
		'systemctl disable --now aegis-forgejo-backup.timer'
	expect 'remove.sh stops static aegis-forgejo-backup.service without disable' \
		logged 'systemctl stop aegis-forgejo-backup.service'
	expect 'remove.sh does not call disable on static aegis-forgejo-backup.service' \
		not_logged 'systemctl disable --now aegis-forgejo-backup.service'
	expect 'remove.sh stops and disables aegis-forgejo-mirror-sync.timer' logged \
		'systemctl disable --now aegis-forgejo-mirror-sync.timer'
	expect 'remove.sh stops static aegis-forgejo-mirror-sync.service' logged \
		'systemctl stop aegis-forgejo-mirror-sync.service'
	timer_line=$(grep -nFx 'systemctl disable --now aegis-forgejo-backup.timer' \
		"$host_log" | head -n 1 | cut -d: -f1)
	service_line=$(grep -nFx 'systemctl disable --now forgejo.service' \
		"$host_log" | head -n 1 | cut -d: -f1)
	static_line=$(grep -nFx 'systemctl stop aegis-forgejo-backup.service' \
		"$host_log" | head -n 1 | cut -d: -f1)
	if [ -n "$timer_line" ] && [ -n "$service_line" ] && [ -n "$static_line" ] &&
		[ "$timer_line" -lt "$service_line" ] &&
		[ "$service_line" -lt "$static_line" ]; then
		pass 'remove.sh stops timers, then enabled services, then static units'
	else
		fail 'remove.sh stops timers, then enabled services, then static units'
	fi
	expect 'remove.sh reloads systemd units after manifest removal' logged \
		'systemctl daemon-reload'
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
		output_has "  $host_root/etc/aegis-forgejo/instance.local.env" &&
		output_has "  $host_root/etc/credstore.encrypted/aegis-forgejo-api" &&
		output_has "  $host_root/etc/credstore.encrypted/aegis-forgejo-github" &&
		output_has '  backup archives' &&
		output_has '  forgejo, libnotify, jq, cocogitto and release-plz packages' &&
		output_has '  user npm and cargo tokens'; then
		pass 'remove.sh lists preserved paths, credentials, archives, packages and tokens'
	else
		fail 'remove.sh lists preserved paths, credentials, archives, packages and tokens'
	fi
	expect 'remove.sh names no token file that does not exist' \
		output_lacks 'publish-token'
	expect_status 0 'repeat remove.sh succeeds when already removed' \
		remove_module
}

test_kept_token_files() {
	make_installed_host token-files
	mkdir -p "$host/home/.config/aegis-forgejo" "$host/xdg/aegis-forgejo" \
		"$host/sudo-home/.config/aegis-forgejo" || exit 1
	printf '%s\n' "$stub_secret" \
		>"$host/home/.config/aegis-forgejo/publish-token"
	printf '%s\n' "$stub_secret" >"$host/xdg/aegis-forgejo/read-token"
	printf '%s\n' "$stub_secret" \
		>"$host/sudo-home/.config/aegis-forgejo/publish-token"
	write_stub "$host_bin/getent" <<'EOF'
[ "$1 $2" = 'passwd caller' ] || exit 2
printf 'caller:x:1000:1000::%s/sudo-home:/bin/sh\n' "$stub_host"
EOF
	expect_status 0 'remove.sh succeeds with a token file' remove_module
	expect 'remove.sh names the token file in the home folder' output_has \
		"  publish token in $host/home/.config/aegis-forgejo/publish-token (delete the token in Forgejo under Settings, Applications, then this file)"
	expect 'remove.sh prints no token' output_lacks "$stub_secret"
	expect_status 0 'remove.sh succeeds with XDG_CONFIG_HOME' \
		run_in_host env "HOME=$host/home" "XDG_CONFIG_HOME=$host/xdg" \
		SUDO_USER=caller sh "$forgejo_resources/remove.sh"
	expect 'remove.sh names the token file in XDG_CONFIG_HOME' output_has \
		"  read token in $host/xdg/aegis-forgejo/read-token "
	expect_status 0 'remove.sh succeeds under sudo' \
		run_in_host env -u XDG_CONFIG_HOME "HOME=$host/home" \
		SUDO_USER=caller sh "$forgejo_resources/remove.sh"
	expect 'remove.sh names the token file of the user who called sudo' \
		output_has \
		"  publish token in $host/sudo-home/.config/aegis-forgejo/publish-token "
}

test_removal_while_backup_unit_triggers_resume() {
	make_installed_host resume-hook
	set_stub enabled-forgejo.service 0
	set_stub update-enabled-on-disable 1
	set_stub resume-on-stop-backup 1
	expect_status 0 'remove.sh completes without deadlock when stop runs resume.sh' \
		remove_module
	expect 'resume.sh triggered during removal does not restart forgejo.service' \
		not_logged 'systemctl start forgejo.service'
}

test_failed_unit_disable_preserves_files() {
	make_installed_host failing-stop
	set_stub disable-status 1
	snapshot_before=$(snapshot_host)
	expect_status 1 'remove.sh fails when systemctl disable fails' remove_module
	expect 'remove.sh error notes that no files were removed' \
		output_has 'cannot stop and disable aegis-forgejo-backup.timer (no files removed)'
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
		logged 'systemctl disable --now aegis-forgejo-backup.timer' &&
		logged 'systemctl disable --now forgejo.service'; then
		pass 'remove.sh disables every unit in installed list'
	else
		fail 'remove.sh disables every unit in installed list'
	fi

	make_installed_host module-list
	rm -f -- "$host_root/usr/local/share/aegis-forgejo/units"
	expect_status 0 'remove.sh succeeds when installed units list is missing' \
		remove_module
	if logged 'systemctl disable --now forgejo.service' &&
		logged 'systemctl disable --now aegis-forgejo-backup.timer'; then
		pass 'remove.sh falls back to module units list'
	else
		fail 'remove.sh falls back to module units list'
	fi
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
test_kept_token_files
test_removal_while_backup_unit_triggers_resume
test_failed_unit_disable_preserves_files
test_missing_unit_is_skipped
test_installed_units_list
test_removal_with_invalid_instance_env
finish_tests
