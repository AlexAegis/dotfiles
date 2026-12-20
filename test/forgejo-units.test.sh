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
	expect_lines "$hook" 'the hook restarts a running service after an upgrade' \
		'[Trigger]' 'Operation = Upgrade' 'Type = Package' 'Target = forgejo' \
		'[Action]' 'When = PostTransaction' \
		"Exec = /usr/bin/systemctl try-restart $service_unit"
	if [ "$(grep -c '^Operation = ' "$hook")" -eq 1 ] &&
		[ "$(grep -c '^Target = ' "$hook")" -eq 1 ] &&
		[ "$(grep -c '^Exec = ' "$hook")" -eq 1 ]; then
		pass 'the hook has one operation, one target and one command'
	else
		fail 'the hook has one operation, one target and one command'
	fi
	expect 'the hook restarts the service unit of paths.sh' grep -qxF \
		"aegis_forgejo_service_unit=$service_unit" "$forgejo_resources/paths.sh"
}

test_unit_list() {
	units=$forgejo_resources/units
	malformed_count=$(grep -cvE '^[a-z0-9@-]+\.(service|timer) (enable|-) ([a-z-]+|-)$' \
		"$units" || true)
	if [ -s "$units" ] && [ "$malformed_count" -eq 0 ]; then
		pass 'each line of the unit list has a unit, its enabling and its stamp'
	else
		fail 'each line of the unit list has a unit, its enabling and its stamp'
	fi
	expect 'the unit list enables the service unit' grep -qxF \
		"$service_unit enable -" "$units"
	listed_units=$(cut -d ' ' -f 1 "$units" | grep -vxF "$service_unit" |
		LC_ALL=C sort)
	unit_files=$(find "$forgejo_resources" -type f \
		\( -name '*.service' -o -name '*.timer' \) -printf '%f\n' | LC_ALL=C sort)
	expect 'the unit list names each unit file of the module and no other' \
		test "$listed_units" = "$unit_files"
	expect_lines "$forgejo_resources/tmpfiles.conf" \
		'the tmpfiles file creates the state folder and the lock file' \
		'd /var/lib/aegis-forgejo 0755 root root -' \
		'f /run/aegis-forgejo.lock 0600 root root -'
}

test_manifest_names_the_resources() {
	listed_sources=$({
		cut -d ' ' -f 2 "$forgejo_resources/manifest"
		printf '%s\n' "$module_side_files" | tr ' ' '\n'
	} | LC_ALL=C sort)
	resource_files=$(find "$forgejo_resources" -type f -printf '%P\n' |
		LC_ALL=C sort)
	if [ -n "$resource_files" ] && [ "$listed_sources" = "$resource_files" ]; then
		pass 'the manifest names each resource except the module-side files'
	else
		fail 'the manifest names each resource except the module-side files'
	fi
	not_executable_count=0
	while read -r entry_mode entry_source _; do
		[ "$entry_mode" != 755 ] || [ -x "$forgejo_resources/$entry_source" ] ||
			not_executable_count=$((not_executable_count + 1))
	done <"$forgejo_resources/manifest"
	expect 'each program of the manifest is executable in the module' test \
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
	expect 'each step file is executable and has one call without a guard' \
		test "$faulty_step_count" -eq 0
	expect 'the module has no step file outside the tested list' test \
		"$(find "$forgejo_module" -maxdepth 1 -type f -name '*.sh' -printf '%f\n' |
			LC_ALL=C sort | tr '\n' ' ')" = "$step_files "
	for dispatcher_step in '2.root.sh configure' '3.root.systemctl.sh service'; do
		expect "step ${dispatcher_step%% *} runs ${dispatcher_step#* }" test \
			"$(command_lines "$forgejo_module/${dispatcher_step%% *}")" = \
			"/usr/local/bin/aegis-forgejo ${dispatcher_step#* }"
	done
	expect 'the manifest installs the dispatcher that the steps run' grep -qxF \
		'755 aegis-forgejo /usr/local/bin/aegis-forgejo' \
		"$forgejo_resources/manifest"
	expect 'step 1 installs with manifest.sh' test \
		"$(command_lines "$forgejo_module/1.root.sh")" = \
		'sh ./resources/manifest.sh install'
	expect 'the removal step runs remove.sh' test \
		"$(command_lines "$forgejo_module/r2.root.sh")" = \
		'sh ./resources/remove.sh'
	step_packages=$(packages_of "$forgejo_module/0.root.pacman.sh")
	if [ "$step_packages" = forgejo ] &&
		[ "$(packages_of "$forgejo_module/0.root.pacman.sh.condition")" = \
			"$step_packages" ] &&
		grep -qxF "pacman -S --needed --noconfirm $step_packages" \
			"$forgejo_module/0.root.pacman.sh"; then
		pass 'the package step and its condition name the same package'
	else
		fail 'the package step and its condition name the same package'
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
	expect "the $checked_count scripts have no comment except a directive" \
		test "$commented_count" -eq 0
	expect "the $checked_count scripts have at most 420 lines" test \
		"$long_count" -eq 0
}

test_restart_hook
test_unit_list
test_manifest_names_the_resources
test_step_files
test_source_rules
finish_tests
