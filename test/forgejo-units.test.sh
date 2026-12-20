#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

service_unit=forgejo.service
step_files='0.root.pacman.sh 1.root.sh 2.root.sh 3.root.systemctl.sh r2.root.sh'
module_side_files='manifest manifest.sh remove.sh'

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
	sed -n 's/^.*pacman -[A-Za-z]* \(--[a-z]* \)*\([a-z0-9 ]*[a-z0-9]\).*$/\2/p' "$1"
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
	listed_units=$(cut -d ' ' -f 1 "$units" | grep -vxF "$service_unit" |
		LC_ALL=C sort)
	unit_files=$(find "$forgejo_resources" -type f \
		\( -name '*.service' -o -name '*.timer' \) -printf '%f\n' | LC_ALL=C sort)
	expect 'units list matches unit files shipped in resources' \
		test "$listed_units" = "$unit_files"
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
	for dispatcher_step in '2.root.sh configure' '3.root.systemctl.sh service'; do
		expect "step ${dispatcher_step%% *} invokes ${dispatcher_step#* }" test \
			"$(command_lines "$forgejo_module/${dispatcher_step%% *}")" = \
			"/usr/local/bin/aegis-forgejo ${dispatcher_step#* }"
	done
	expect 'manifest installs aegis-forgejo dispatcher' grep -qxF \
		'755 aegis-forgejo /usr/local/bin/aegis-forgejo' \
		"$forgejo_resources/manifest"
	expect 'step 1 runs manifest.sh install' test \
		"$(command_lines "$forgejo_module/1.root.sh")" = \
		'sh ./resources/manifest.sh install'
	expect 'removal step runs remove.sh' test \
		"$(command_lines "$forgejo_module/r2.root.sh")" = \
		'sh ./resources/remove.sh'
	step_packages=$(packages_of "$forgejo_module/0.root.pacman.sh")
	if [ "$step_packages" = forgejo ] &&
		[ "$(packages_of "$forgejo_module/0.root.pacman.sh.condition")" = \
			"$step_packages" ] &&
		grep -qxF "pacman -S --needed --noconfirm $step_packages" \
			"$forgejo_module/0.root.pacman.sh"; then
		pass 'pacman step and condition target forgejo package'
	else
		fail 'pacman step and condition target forgejo package'
	fi
}

test_source_rules() {
	commented_count=0
	long_count=0
	checked_count=0
	for source_file in "$forgejo_module"/*.sh "$forgejo_module"/*.condition \
		"$forgejo_resources"/*.sh "$forgejo_resources/aegis-forgejo" \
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
	expect "all $checked_count scripts have no non-directive comments" \
		test "$commented_count" -eq 0
	expect "all $checked_count scripts are within 420 lines" test \
		"$long_count" -eq 0
}

test_restart_hook
test_unit_list
test_manifest_covers_resources
test_step_files
test_source_rules
finish_tests
