#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

installed_copy() {
	printf '%s\n' "$host_root/usr/local/share/aegis-forgejo/manifest"
}

run_manifest() {
	manifest_script=$1
	shift
	run_in_host sh "$manifest_script" "$@"
}

in_module() {
	(cd "$forgejo_module" && run_in_host "$@")
}

copy_module() {
	module_copy=$host/module
	cp -R "$forgejo_resources" "$module_copy" || exit 1
}

count_wrong_entries() {
	wrong_entry_count=0
	while read -r entry_mode entry_source entry_target; do
		if ! cmp -s "$forgejo_resources/$entry_source" "$host_root$entry_target" ||
			[ "$(stat -c %a "$host_root$entry_target")" != "$entry_mode" ]; then
			wrong_entry_count=$((wrong_entry_count + 1))
		fi
	done <"$forgejo_resources/manifest"
	printf '%s\n' "$wrong_entry_count"
}

test_install_and_check() {
	make_empty_host install
	expect_status 1 'the check reports a difference before the install' \
		run_manifest "$forgejo_resources/manifest.sh" check
	expect_status 0 'the install passes' \
		run_manifest "$forgejo_resources/manifest.sh" install
	expect 'the install gives each file its content and mode' test \
		"$(count_wrong_entries)" -eq 0
	expect 'the install writes a copy of the manifest' cmp -s \
		"$forgejo_resources/manifest" "$(installed_copy)"
	expect_status 0 'the checksum list of the install matches the files' \
		sha256sum --check --quiet --strict "$(installed_copy).sha256"
	expect 'the checksum list names each target and the copy of the manifest' \
		test "$(wc -l <"$(installed_copy).sha256")" -eq \
		"$(($(wc -l <"$forgejo_resources/manifest") + 1))"
	expect 'the install leaves no temporary file' test -z \
		"$(find "$host_root" -name '.*')"
	expect_status 0 'the check reports no difference after the install' \
		run_manifest "$forgejo_resources/manifest.sh" check
}

test_check_finds_each_difference() {
	hook=$host_root/etc/pacman.d/hooks/90-aegis-forgejo-restart.hook
	printf 'changed\n' >>"$hook"
	expect_status 1 'the check reports a changed file' \
		run_manifest "$forgejo_resources/manifest.sh" check
	run_manifest "$forgejo_resources/manifest.sh" install || exit 1
	chmod 600 "$hook" || exit 1
	expect_status 1 'the check reports a changed mode' \
		run_manifest "$forgejo_resources/manifest.sh" check
	run_manifest "$forgejo_resources/manifest.sh" install || exit 1
	rm -f -- "$hook"
	expect_status 1 'the check reports a missing file' \
		run_manifest "$forgejo_resources/manifest.sh" check
	run_manifest "$forgejo_resources/manifest.sh" install || exit 1
	rm -f -- "$(installed_copy)"
	expect_status 1 'the check reports a missing copy of the manifest' \
		run_manifest "$forgejo_resources/manifest.sh" check
	run_manifest "$forgejo_resources/manifest.sh" install || exit 1
	expect_status 0 'the install repairs each difference' \
		run_manifest "$forgejo_resources/manifest.sh" check
	expect_status 2 'an unknown command of manifest.sh is a usage error' \
		run_manifest "$forgejo_resources/manifest.sh" verify
}

test_step_and_condition() {
	make_empty_host step
	expect_status 0 'the condition of step 1 runs the step before the install' \
		in_module sh -c '. ./1.root.sh.condition'
	expect_status 0 'step 1 passes' in_module sh ./1.root.sh
	expect 'step 1 installs each file' test "$(count_wrong_entries)" -eq 0
	expect_status 1 'the condition of step 1 skips the step after the install' \
		in_module sh -c '. ./1.root.sh.condition'
	rm -f -- "$(installed_copy).sha256"
	expect_status 0 'the condition of step 1 runs the step without the checksum list' \
		in_module sh -c '. ./1.root.sh.condition'
	in_module sh ./1.root.sh || exit 1
	sed '1s/^................/0000000000000000/' "$(installed_copy).sha256" \
		>"$scratch/stale-checksums" || exit 1
	cp -- "$scratch/stale-checksums" "$(installed_copy).sha256" || exit 1
	expect_status 0 'the condition of step 1 runs the step with a stale checksum list' \
		in_module sh -c '. ./1.root.sh.condition'
	in_module sh ./1.root.sh || exit 1
	expect_status 1 'the condition of step 1 skips the step after the repair' \
		in_module sh -c '. ./1.root.sh.condition'
	rm -f -- "$(installed_copy)"
	expect_status 0 'the condition of step 1 runs the step after a difference' \
		in_module sh -c '. ./1.root.sh.condition'

	: >"$host_log"
	expect_status 1 'the condition of step 0 skips the step with the package' \
		in_module sh -c '. ./0.root.pacman.sh.condition'
	expect 'the condition of step 0 asks pacman for the package' logged \
		'pacman -Q forgejo'
	set_answer pacman-status 1
	expect_status 0 'the condition of step 0 runs the step without the package' \
		in_module sh -c '. ./0.root.pacman.sh.condition'
}

test_departed_entry_is_removed() {
	make_host departed
	copy_module
	grep -v 'restart.hook' "$forgejo_resources/manifest" >"$module_copy/manifest"
	printf '644 units /usr/local/share/aegis-forgejo/new-units\n' \
		>>"$module_copy/manifest"
	expect_status 1 'the check reports a changed manifest' \
		run_manifest "$module_copy/manifest.sh" check
	expect_status 0 'the install passes with a changed manifest' \
		run_manifest "$module_copy/manifest.sh" install
	if [ ! -e "$host_root/etc/pacman.d/hooks/90-aegis-forgejo-restart.hook" ] &&
		[ -e "$host_root/usr/local/share/aegis-forgejo/new-units" ] &&
		[ -e "$host_root/usr/local/bin/aegis-forgejo" ] &&
		cmp -s "$module_copy/manifest" "$(installed_copy)" &&
		! grep -q 'restart.hook' "$(installed_copy).sha256" &&
		grep -q 'new-units$' "$(installed_copy).sha256" &&
		sha256sum --check --quiet --strict "$(installed_copy).sha256"; then
		pass 'the install removes a target that left the manifest and adds a new one'
	else
		fail 'the install removes a target that left the manifest and adds a new one'
	fi
	expect_status 0 'the check passes for the changed manifest' \
		run_manifest "$module_copy/manifest.sh" check
}

test_one_reader_refuses_a_malformed_line() {
	malformed_count=0
	for malformed_line in '644 units' \
		'644 units /usr/local/share/aegis-forgejo/units extra' \
		'rw units /usr/local/share/aegis-forgejo/units' \
		'644 units usr/local/share/aegis-forgejo/units' \
		'644 units /usr/local/share/../../etc/units' \
		'644 ../units /usr/local/share/aegis-forgejo/units' \
		'644 units /usr/local/share/aegis-forgejo/'; do
		malformed_count=$((malformed_count + 1))
		make_empty_host "malformed-$malformed_count"
		copy_module
		printf '%s\n' "$malformed_line" >>"$module_copy/manifest"
		expect_status 2 "the check refuses the line: $malformed_line" \
			run_manifest "$module_copy/manifest.sh" check
		expect_status 2 "the install refuses the line: $malformed_line" \
			run_manifest "$module_copy/manifest.sh" install
		expect "the refused install of '$malformed_line' installs no file" \
			test ! -e "$host_root/usr/local"
	done

	make_host malformed-copy
	printf '644 units\n' >>"$(installed_copy)"
	snapshot_before=$(snapshot_host)
	expect_status 2 'the removal refuses a malformed installed copy' \
		run_manifest "$forgejo_resources/manifest.sh" remove
	expect_status 2 'the install refuses a malformed installed copy' \
		run_manifest "$forgejo_resources/manifest.sh" install
	expect 'a refused removal and a refused install change no file' test \
		"$(snapshot_host)" = "$snapshot_before"
}

test_removal_reads_the_installed_copy() {
	make_host removal
	copy_module
	printf '644 units /usr/local/share/aegis-forgejo/not-installed\n' \
		>"$module_copy/manifest"
	printf 'foreign\n' >"$host_root/usr/local/share/aegis-forgejo/foreign"
	printf 'foreign\n' >"$host_root/etc/tmpfiles.d/other.conf"
	expect_status 0 'the removal passes' \
		run_manifest "$module_copy/manifest.sh" remove
	if [ "$(find "$host_root/usr/local" "$host_root/etc" -type f |
		LC_ALL=C sort | tr '\n' ' ')" = \
		"$host_root/etc/tmpfiles.d/other.conf \
$host_root/usr/local/share/aegis-forgejo/foreign " ] &&
		[ ! -e "$host_root/usr/local/libexec/aegis-forgejo" ]; then
		pass 'the removal deletes the targets of the installed copy and no other'
	else
		fail 'the removal deletes the targets of the installed copy and no other'
	fi
	expect_status 0 'a removal with nothing installed passes' \
		run_manifest "$forgejo_resources/manifest.sh" remove
	expect 'a removal with nothing installed says so' \
		output_has 'No installed manifest'
}

test_install_and_check
test_check_finds_each_difference
test_step_and_condition
test_departed_entry_is_removed
test_one_reader_refuses_a_malformed_line
test_removal_reads_the_installed_copy
finish_tests
