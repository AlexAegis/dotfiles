#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

service_unit=forgejo.service
step_files='0.root.pacman.sh 1.root.sh 2.root.sh 3.root.systemctl.sh 4.user.systemctl.sh 5.root.sh 6.user.sh r0.user.sh r1.user.systemctl.sh r2.root.sh'
module_side_files='health-timer.sh manifest manifest.sh remove.sh'

expect_lines() {
	file=$1
	expectation=$2
	shift 2
	missing_count=0
	for line in "$@"; do
		grep -Fxq -- "$line" "$file" || {
			printf '    missing line: %s\n' "$line"
			missing_count=$((missing_count + 1))
		}
	done
	expect "$expectation" test "$missing_count" -eq 0
}

command_lines() {
	grep -v -e '^#' -e '^[[:space:]]*$' "$1"
}

packages_of() {
	sed -n 's/^.*pacman -[A-Za-z]* \(--[a-z]* \)*\([a-z0-9 -]*[a-z0-9]\).*$/\2/p' "$1"
}

test_restart_hook() {
	hook=$forgejo_resources/hooks/90-aegis-forgejo-restart.hook
	expect_lines "$hook" 'restart hook runs try-restart on forgejo upgrade' \
		'[Trigger]' 'Operation = Upgrade' 'Type = Package' 'Target = forgejo' \
		'[Action]' 'When = PostTransaction' \
		"Exec = /usr/bin/systemctl try-restart $service_unit"
	if [ "$(grep -c '^Operation = ' "$hook")" -eq 1 ] &&
		[ "$(grep -c '^Target = ' "$hook")" -eq 1 ] &&
		[ "$(grep -c '^Exec = ' "$hook")" -eq 1 ]; then
		pass 'restart hook defines single operation, target and exec'
	else
		fail 'restart hook defines single operation, target and exec'
	fi
	expect 'restart hook unit matches paths.sh' grep -qxF \
		"aegis_forgejo_service_unit=$service_unit" "$forgejo_resources/paths.sh"
}

test_systemd_units() {
	expect_lines "$forgejo_resources/aegis-forgejo-backup.service" \
		'backup service defines oneshot, backup, stamp and resume hooks' \
		'Type=oneshot' \
		'ExecStart=/usr/local/libexec/aegis-forgejo/backup.sh' \
		'ExecStartPost=/usr/local/libexec/aegis-forgejo/write-stamp.sh backup' \
		'ExecStopPost=/usr/local/libexec/aegis-forgejo/resume.sh' \
		'TimeoutStartSec=45min' \
		'TimeoutStopSec=35min'

	expect_lines "$forgejo_resources/aegis-forgejo-backup.timer" \
		'backup timer runs nightly with Persistent=true' \
		'OnCalendar=*-*-* 03:30:00' \
		'Persistent=true' \
		'WantedBy=timers.target'

	expect_lines "$forgejo_resources/aegis-forgejo-mirror-sync.service" \
		'mirror sync service gets lock and credentials as a dynamic user' \
		'Wants=network-online.target' \
		'After=network-online.target forgejo.service' \
		'Type=oneshot' \
		'DynamicUser=true' \
		'OpenFile=/run/aegis-forgejo.lock:aegis-forgejo-lock:read-only' \
		'LoadCredentialEncrypted=forgejo-api:/etc/credstore.encrypted/aegis-forgejo-api' \
		'LoadCredentialEncrypted=forgejo-github:/etc/credstore.encrypted/aegis-forgejo-github' \
		'ExecStart=/usr/local/libexec/aegis-forgejo/mirror-sync.sh' \
		'ExecStartPost=+/usr/local/libexec/aegis-forgejo/write-stamp.sh mirror-sync' \
		'TimeoutStartSec=4h'

	expect_lines "$forgejo_resources/aegis-forgejo-mirror-sync.timer" \
		'mirror sync timer runs daily with Persistent=true' \
		'OnCalendar=*-*-* 05:00:00' \
		'Persistent=true' \
		'WantedBy=timers.target'

	expect_lines "$forgejo_resources/user/aegis-forgejo-health.service" \
		'health user service runs aegis-forgejo-health --notify after graphical session' \
		'After=graphical-session.target' \
		'Type=oneshot' \
		'ExecStart=/usr/local/bin/aegis-forgejo-health --notify'

	expect_lines "$forgejo_resources/user/aegis-forgejo-health.timer" \
		'health user timer runs daily with Persistent=true' \
		'OnCalendar=daily' \
		'Persistent=true' \
		'WantedBy=timers.target'
}

test_unit_list() {
	units=$forgejo_resources/units
	malformed_count=$(grep -cvE '^[a-z0-9@-]+\.(service|timer) (enable|-) ([a-z-]+|-)$' \
		"$units" || true)
	if [ -s "$units" ] && [ "$malformed_count" -eq 0 ]; then
		pass 'units list entries match expected three-column schema'
	else
		fail 'units list entries match expected three-column schema'
	fi
	expect 'units list enables forgejo.service' grep -qxF \
		"$service_unit enable -" "$units"
	expect 'units list enables aegis-forgejo-backup.timer with backup stamp' \
		grep -qxF 'aegis-forgejo-backup.timer enable backup' "$units"
	expect 'units list enables aegis-forgejo-mirror-sync.timer with mirror-sync stamp' \
		grep -qxF 'aegis-forgejo-mirror-sync.timer enable mirror-sync' "$units"
	expect 'units list keeps aegis-forgejo-mirror-sync.service static' \
		grep -qxF 'aegis-forgejo-mirror-sync.service - -' "$units"
	listed_units=$(cut -d ' ' -f 1 "$units" | grep -vxF "$service_unit" |
		LC_ALL=C sort)
	unit_files=$(find "$forgejo_resources" -maxdepth 1 -type f \
		\( -name '*.service' -o -name '*.timer' \) -printf '%f\n' | LC_ALL=C sort)
	expect 'units list matches system unit files shipped in resources' \
		test "$listed_units" = "$unit_files"

	stamp_mismatch_count=0
	while read -r unit_name _ unit_stamp _; do
		[ "$unit_stamp" != - ] || continue
		service_file=$forgejo_resources/${unit_name%.timer}.service
		if ! grep -Exq -- \
			"ExecStartPost=\+?/usr/local/libexec/aegis-forgejo/write-stamp\.sh $unit_stamp" \
			"$service_file"; then
			printf '    stamp mismatch for %s (%s)\n' "$unit_name" "$unit_stamp"
			stamp_mismatch_count=$((stamp_mismatch_count + 1))
		fi
	done <"$units"
	expect 'unit stamp names match ExecStartPost write-stamp.sh arguments' \
		test "$stamp_mismatch_count" -eq 0

	expect_lines "$forgejo_resources/tmpfiles.conf" \
		'tmpfiles.conf defines state directory and lock file' \
		'd /var/lib/aegis-forgejo 0755 root root -' \
		'f /run/aegis-forgejo.lock 0600 root root -'
}

test_manifest_covers_resources() {
	listed_sources=$({
		cut -d ' ' -f 2 "$forgejo_resources/manifest"
		printf '%s\n' "$module_side_files" | tr ' ' '\n'
	} | LC_ALL=C sort)
	resource_files=$(find "$forgejo_resources" -type f -printf '%P\n' |
		LC_ALL=C sort)
	if [ -n "$resource_files" ] && [ "$listed_sources" = "$resource_files" ]; then
		pass 'manifest covers every resource file except module-side files'
	else
		fail 'manifest covers every resource file except module-side files'
	fi
	not_executable_count=0
	while read -r entry_mode entry_source _; do
		[ "$entry_mode" != 755 ] || [ -x "$forgejo_resources/$entry_source" ] ||
			not_executable_count=$((not_executable_count + 1))
	done <"$forgejo_resources/manifest"
	expect 'every 755 manifest entry is executable in repo' test \
		"$not_executable_count" -eq 0
}

test_step_files() {
	faulty_step_count=0
	for step_file in $step_files; do
		if [ ! -x "$forgejo_module/$step_file" ] ||
			[ "$(command_lines "$forgejo_module/$step_file" | wc -l)" -ne 1 ] ||
			command_lines "$forgejo_module/$step_file" |
			grep -qE '(^|[[:space:]])(if|\[|test|exit)([[:space:]]|$)|&&|\|\|'; then
			printf '    faulty step file: %s\n' "$step_file"
			faulty_step_count=$((faulty_step_count + 1))
		fi
	done
	expect 'every step script is executable with one unguarded command' \
		test "$faulty_step_count" -eq 0
	expect 'module contains no untested step scripts' test \
		"$(find "$forgejo_module" -maxdepth 1 -type f -name '*.sh' -printf '%f\n' |
			LC_ALL=C sort | tr '\n' ' ')" = "$step_files "
	for dispatcher_step in '2.root.sh configure' '3.root.systemctl.sh service' \
		'5.root.sh setup'; do
		expect "step ${dispatcher_step%% *} invokes ${dispatcher_step#* }" test \
			"$(command_lines "$forgejo_module/${dispatcher_step%% *}")" = \
			"/usr/local/bin/aegis-forgejo ${dispatcher_step#* }"
	done
	expect 'step 6 invokes aegis-forgejo-client apply --auto-login' test \
		"$(command_lines "$forgejo_module/6.user.sh")" = \
		'/usr/local/bin/aegis-forgejo-client apply --auto-login'
	expect 'removal step r0 invokes aegis-forgejo-client remove' test \
		"$(command_lines "$forgejo_module/r0.user.sh")" = \
		'/usr/local/bin/aegis-forgejo-client remove'
	expect 'manifest installs aegis-forgejo dispatcher' grep -qxF \
		'755 aegis-forgejo /usr/local/bin/aegis-forgejo' \
		"$forgejo_resources/manifest"
	expect 'manifest installs aegis-forgejo-client CLI' grep -qxF \
		'755 aegis-forgejo-client /usr/local/bin/aegis-forgejo-client' \
		"$forgejo_resources/manifest"
	expect 'manifest installs aegis-forgejo-health CLI' grep -qxF \
		'755 aegis-forgejo-health /usr/local/bin/aegis-forgejo-health' \
		"$forgejo_resources/manifest"
	expect 'step 1 runs manifest.sh install' test \
		"$(command_lines "$forgejo_module/1.root.sh")" = \
		'sh ./resources/manifest.sh install'
	expect 'step 4 enables user health timer' test \
		"$(command_lines "$forgejo_module/4.user.systemctl.sh")" = \
		'sh ./resources/health-timer.sh enable'
	expect 'removal step r1 disables user health timer' test \
		"$(command_lines "$forgejo_module/r1.user.systemctl.sh")" = \
		'sh ./resources/health-timer.sh disable'
	expect 'removal step r2 runs remove.sh' test \
		"$(command_lines "$forgejo_module/r2.root.sh")" = \
		'sh ./resources/remove.sh'
	step_packages=$(packages_of "$forgejo_module/0.root.pacman.sh")
	if [ "$step_packages" = 'forgejo libnotify jq cocogitto release-plz' ] &&
		[ "$(packages_of "$forgejo_module/0.root.pacman.sh.condition")" = \
			"$step_packages" ] &&
		grep -qxF "pacman -S --needed --noconfirm $step_packages" \
			"$forgejo_module/0.root.pacman.sh"; then
		pass 'pacman step and condition target the same packages'
	else
		fail 'pacman step and condition target the same packages'
	fi
	# shellcheck disable=SC2016
	expect_lines "$forgejo_module/.dependencies" \
		'module dependencies list curl, xdg, python, full-check and rust' \
		curl xdg python full-check 'rust ? [ "$pacman" ]'
}

test_source_rules() {
	commented_count=0
	long_count=0
	checked_count=0
	for source_file in "$forgejo_module"/*.sh "$forgejo_module"/*.condition \
		"$forgejo_resources"/*.sh "$forgejo_resources/aegis-forgejo" \
		"$forgejo_resources/aegis-forgejo-client" \
		"$forgejo_resources/aegis-forgejo-health" \
		"$repo_root"/test/forgejo-*.sh; do
		checked_count=$((checked_count + 1))
		if grep -n '^[[:space:]]*#' "$source_file" |
			grep -qvE '^[0-9]+:[[:space:]]*#( shellcheck |!/bin/sh$)'; then
			printf '    comment in: %s\n' "$source_file"
			commented_count=$((commented_count + 1))
		fi
		if [ "$(wc -l <"$source_file")" -gt 420 ]; then
			printf '    more than 420 lines: %s\n' "$source_file"
			long_count=$((long_count + 1))
		fi
	done
	for py_file in "$forgejo_resources"/*.py "$repo_root"/test/forgejo-*.py; do
		checked_count=$((checked_count + 1))
		if grep -n '^[[:space:]]*#' "$py_file" |
			grep -qvE '^[0-9]+:[[:space:]]*#!/usr/bin/env python3$'; then
			printf '    comment in: %s\n' "$py_file"
			commented_count=$((commented_count + 1))
		fi
		if [ "$(wc -l <"$py_file")" -gt 420 ]; then
			printf '    more than 420 lines: %s\n' "$py_file"
			long_count=$((long_count + 1))
		fi
	done
	expect "all $checked_count scripts have no non-directive comments" \
		test "$commented_count" -eq 0
	expect "all $checked_count scripts are within 420 lines" test \
		"$long_count" -eq 0
}

test_restart_hook
test_systemd_units
test_unit_list
test_manifest_covers_resources
test_step_files
test_source_rules
finish_tests
