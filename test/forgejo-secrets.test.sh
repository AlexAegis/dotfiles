#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

secret_names='internal_token jwt_secret lfs_jwt_secret secret_key'

secret_file() {
	printf '%s\n' "$host_root/etc/forgejo/secrets/$1"
}

secret_identity() {
	stat -c '%i %Y %a %s' "$(secret_file "$1")"
}

hidden_secret_files() {
	find "$host_root/etc/forgejo/secrets" -mindepth 1 -name '.*'
}

test_initial_secret_generation() {
	make_host first
	expect_status 1 'check fails before secrets exist' \
		run_job secrets.sh --check
	expect 'check creates no /etc/forgejo directory' test ! -e \
		"$host_root/etc/forgejo"
	expect_status 0 'secrets.sh succeeds' run_job secrets.sh
	expect 'secrets.sh creates all four secret files from template' test \
		"$(find "$host_root/etc/forgejo/secrets" -mindepth 1 -printf '%f\n' |
			LC_ALL=C sort | tr '\n' ' ')" = "$secret_names "
	wrong_file_count=0
	for secret_name in $secret_names; do
		generator_key=$(printf '%s\n' "$secret_name" | tr '[:lower:]' '[:upper:]')
		if [ "$(cat "$(secret_file "$secret_name")")" != \
			"$stub_secret-$generator_key" ] ||
			[ "$(stat -c %a "$(secret_file "$secret_name")")" != 640 ] ||
			! logged "forgejo generate secret $generator_key"; then
			wrong_file_count=$((wrong_file_count + 1))
		fi
	done
	expect 'each secret file has generated content and mode 640' \
		test "$wrong_file_count" -eq 0
	expect 'secrets directory has mode 750' test \
		"$(stat -c %a "$host_root/etc/forgejo/secrets")" = 750
	expect 'secrets.sh leaves no temporary files' test -z "$(hidden_secret_files)"
	expect_status 0 'check succeeds after initial generation' \
		run_job secrets.sh --check
}

test_existing_preserved_and_empty_regenerated() {
	touch -d @1000000000 "$(secret_file secret_key)" || exit 1
	identity_before=$(secret_identity secret_key)
	: >"$(secret_file jwt_secret)"
	: >"$host_log"
	expect_status 1 'check fails on empty secret file' \
		run_job secrets.sh --check
	expect 'check reports empty secret path' \
		output_has "missing or empty secret: $(secret_file jwt_secret)"
	expect 'check leaves empty secret file untouched' test ! -s \
		"$(secret_file jwt_secret)"
	expect_status 0 'secrets.sh regenerates empty secret file' run_job secrets.sh
	expect 'empty jwt_secret receives new generated value' test \
		"$(cat "$(secret_file jwt_secret)")" = "$stub_secret-JWT_SECRET"
	expect 'existing secret_key inode and timestamp stay unchanged' test \
		"$(secret_identity secret_key)" = "$identity_before"
	expect 'secrets.sh invokes generator only for empty file' test \
		"$(cat "$host_log")" = 'forgejo generate secret JWT_SECRET'
}

test_failed_generator_leaves_no_files() {
	for generator_mode in fails silent; do
		make_host "generator-$generator_mode"
		set_stub generator-mode "$generator_mode"
		expect_status 1 "secrets.sh fails when generator mode is $generator_mode" \
			run_job secrets.sh
		expect "secrets.sh error names failed secret in $generator_mode mode" \
			output_has 'cannot generate secret '
		expect "generator mode $generator_mode leaves no secret files" test -z \
			"$(find "$host_root/etc/forgejo/secrets" -mindepth 1)"
	done

	make_host missing-template
	rm -f -- "$host_root/usr/local/share/aegis-forgejo/app.ini.in"
	expect_status 1 'secrets.sh fails when template is missing' run_job secrets.sh
	expect 'secrets.sh invokes no generator when template is missing' test ! -s \
		"$host_log"
}

test_secret_leak_guard() {
	make_host scan
	run_job secrets.sh || exit 1
	if [ -s "$host_log" ] && ! logs_expose_secret "$scratch"; then
		pass 'stubbed command logs contain no secret values'
	else
		fail 'stubbed command logs contain no secret values'
	fi
	mkdir -p "$scratch/exposed" || exit 1
	printf 'curl --header token:%s-TOKEN\n' "$stub_secret" \
		>"$scratch/exposed/commands.log"
	expect 'secret scanner detects leaked secret in command log' \
		logs_expose_secret "$scratch/exposed"
	rm -rf -- "${scratch:?}/exposed"
}

test_initial_secret_generation
test_existing_preserved_and_empty_regenerated
test_failed_generator_leaves_no_files
test_secret_leak_guard
finish_tests
