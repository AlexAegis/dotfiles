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
	expect_status 1 'check fails before initial install' \
		run_manifest "$forgejo_resources/manifest.sh" check
	expect_status 0 'install succeeds' \
		run_manifest "$forgejo_resources/manifest.sh" install
	expect 'install writes every file with expected content and mode' test \
		"$(count_wrong_entries)" -eq 0
	expect 'install copies manifest to share directory' cmp -s \
		"$forgejo_resources/manifest" "$(installed_copy)"
	expect_status 0 'manifest.sha256 verifies all installed files' \
		sha256sum --check --quiet --strict "$(installed_copy).sha256"
	expect 'manifest.sha256 covers every target plus installed manifest' \
		test "$(wc -l <"$(installed_copy).sha256")" -eq \
		"$(($(wc -l <"$forgejo_resources/manifest") + 1))"
	expect 'install leaves no temporary dotfiles' test -z \
		"$(find "$host_root" -name '.*')"
	expect_status 0 'check succeeds after install' \
		run_manifest "$forgejo_resources/manifest.sh" check
}

test_check_detects_drift() {
	hook=$host_root/etc/pacman.d/hooks/90-aegis-forgejo-restart.hook
	printf 'changed\n' >>"$hook"
	expect_status 1 'check detects modified file content' \
		run_manifest "$forgejo_resources/manifest.sh" check
	run_manifest "$forgejo_resources/manifest.sh" install || exit 1
	chmod 600 "$hook" || exit 1
	expect_status 1 'check detects modified file mode' \
		run_manifest "$forgejo_resources/manifest.sh" check
	run_manifest "$forgejo_resources/manifest.sh" install || exit 1
	rm -f -- "$hook"
	expect_status 1 'check detects deleted file' \
		run_manifest "$forgejo_resources/manifest.sh" check
	run_manifest "$forgejo_resources/manifest.sh" install || exit 1
	rm -f -- "$(installed_copy)"
	expect_status 1 'check detects missing installed manifest' \
		run_manifest "$forgejo_resources/manifest.sh" check
	run_manifest "$forgejo_resources/manifest.sh" install || exit 1
	expect_status 0 'reinstall repairs all drift' \
		run_manifest "$forgejo_resources/manifest.sh" check
	expect_status 2 'unknown manifest.sh subcommand exits 2' \
		run_manifest "$forgejo_resources/manifest.sh" verify
}

test_step_and_condition() {
	make_empty_host step
	expect_status 0 'step 1 condition requests run before install' \
		in_module sh -c '. ./1.root.sh.condition'
	expect_status 0 'step 1 succeeds' in_module sh ./1.root.sh
	expect 'step 1 installs all manifest files' test "$(count_wrong_entries)" -eq 0
	expect_status 1 'step 1 condition skips run after install' \
		in_module sh -c '. ./1.root.sh.condition'
	rm -f -- "$(installed_copy).sha256"
	expect_status 0 'step 1 condition requests run when manifest.sha256 is missing' \
		in_module sh -c '. ./1.root.sh.condition'
	in_module sh ./1.root.sh || exit 1
	sed '1s/^................/0000000000000000/' "$(installed_copy).sha256" \
		>"$scratch/stale-checksums" || exit 1
	cp -- "$scratch/stale-checksums" "$(installed_copy).sha256" || exit 1
	expect_status 0 'step 1 condition requests run when manifest.sha256 is stale' \
		in_module sh -c '. ./1.root.sh.condition'
	in_module sh ./1.root.sh || exit 1
	expect_status 1 'step 1 condition skips run after checksum repair' \
		in_module sh -c '. ./1.root.sh.condition'
	rm -f -- "$(installed_copy)"
	expect_status 0 'step 1 condition requests run when installed manifest is missing' \
		in_module sh -c '. ./1.root.sh.condition'

	: >"$host_log"
	expect_status 1 'step 0 condition skips run when forgejo package is installed' \
		in_module sh -c '. ./0.root.pacman.sh.condition'
	expect 'step 0 condition queries each package of the module' logged \
		'pacman -Q forgejo libnotify jq cocogitto release-plz'
	set_stub pacman-status 1
	expect_status 0 'step 0 condition requests run when forgejo package is absent' \
		in_module sh -c '. ./0.root.pacman.sh.condition'
}

test_dropped_target_is_pruned() {
	make_host departed
	copy_module
	grep -v 'restart.hook' "$forgejo_resources/manifest" >"$module_copy/manifest"
	printf '644 units /usr/local/share/aegis-forgejo/new-units\n' \
		>>"$module_copy/manifest"
	expect_status 1 'check detects manifest change' \
		run_manifest "$module_copy/manifest.sh" check
	expect_status 0 'install succeeds with updated manifest' \
		run_manifest "$module_copy/manifest.sh" install
	if [ ! -e "$host_root/etc/pacman.d/hooks/90-aegis-forgejo-restart.hook" ] &&
		[ -e "$host_root/usr/local/share/aegis-forgejo/new-units" ] &&
		[ -e "$host_root/usr/local/bin/aegis-forgejo" ] &&
		cmp -s "$module_copy/manifest" "$(installed_copy)" &&
		! grep -q 'restart.hook' "$(installed_copy).sha256" &&
		grep -q 'new-units$' "$(installed_copy).sha256" &&
		sha256sum --check --quiet --strict "$(installed_copy).sha256"; then
		pass 'install prunes dropped targets and installs new ones'
	else
		fail 'install prunes dropped targets and installs new ones'
	fi
	expect_status 0 'check succeeds after manifest update' \
		run_manifest "$module_copy/manifest.sh" check
}

test_malformed_manifest_rejected() {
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
		expect_status 2 "check rejects malformed line: $malformed_line" \
			run_manifest "$module_copy/manifest.sh" check
		expect "check error explains malformed line: $malformed_line" \
			output_has ': expected "mode source target"'
		expect_status 2 "install rejects malformed line: $malformed_line" \
			run_manifest "$module_copy/manifest.sh" install
		expect "rejected install for '$malformed_line' writes no files" \
			test ! -e "$host_root/usr/local"
	done

	make_host malformed-copy
	printf '644 units\n' >>"$(installed_copy)"
	snapshot_before=$(snapshot_host)
	expect_status 2 'remove rejects malformed installed manifest' \
		run_manifest "$forgejo_resources/manifest.sh" remove
	expect_status 2 'install rejects malformed installed manifest' \
		run_manifest "$forgejo_resources/manifest.sh" install
	expect 'rejected remove and install leave files unchanged' test \
		"$(snapshot_host)" = "$snapshot_before"
}

test_removal_reads_installed_manifest() {
	make_host removal
	copy_module
	printf '644 units /usr/local/share/aegis-forgejo/not-installed\n' \
		>"$module_copy/manifest"
	printf 'foreign\n' >"$host_root/usr/local/share/aegis-forgejo/foreign"
	printf 'foreign\n' >"$host_root/etc/tmpfiles.d/other.conf"
	expect_status 0 'manifest remove succeeds' \
		run_manifest "$module_copy/manifest.sh" remove
	if [ "$(find "$host_root/usr/local" "$host_root/etc" -type f |
		LC_ALL=C sort | tr '\n' ' ')" = \
		"$host_root/etc/tmpfiles.d/other.conf \
$host_root/usr/local/share/aegis-forgejo/foreign " ] &&
		[ ! -e "$host_root/usr/local/libexec/aegis-forgejo" ]; then
		pass 'remove deletes only targets from installed manifest'
	else
		fail 'remove deletes only targets from installed manifest'
	fi
	expect_status 0 'repeat manifest remove succeeds when nothing is installed' \
		run_manifest "$forgejo_resources/manifest.sh" remove
	expect 'repeat manifest remove reports missing installed manifest' \
		output_has 'No installed manifest'
}

test_install_and_check
test_check_detects_drift
test_step_and_condition
test_dropped_target_is_pruned
test_malformed_manifest_rejected
test_removal_reads_installed_manifest
finish_tests
