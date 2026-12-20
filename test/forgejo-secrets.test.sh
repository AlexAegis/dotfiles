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

test_first_run_creates_each_secret() {
	make_host first
	expect_status 1 'the check fails before the first run' \
		run_job secrets.sh --check
	expect 'the check creates no folder' test ! -e "$host_root/etc/forgejo"
	expect_status 0 'secrets.sh passes' run_job secrets.sh
	expect 'secrets.sh creates one file for each secret of the template' test \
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
	expect 'each secret file has the output of its generator and the mode 640' \
		test "$wrong_file_count" -eq 0
	expect 'the folder of the secrets has the mode 750' test \
		"$(stat -c %a "$host_root/etc/forgejo/secrets")" = 750
	expect 'secrets.sh leaves no temporary file' test -z "$(hidden_secret_files)"
	expect_status 0 'the check passes after the first run' \
		run_job secrets.sh --check
}

test_valid_file_stays_and_empty_file_is_replaced() {
	touch -d @1000000000 "$(secret_file secret_key)" || exit 1
	identity_before=$(secret_identity secret_key)
	: >"$(secret_file jwt_secret)"
	: >"$host_log"
	expect_status 1 'the check fails for an empty secret file' \
		run_job secrets.sh --check
	expect 'the check names the empty secret file' \
		output_has "$(secret_file jwt_secret) is missing or empty"
	expect 'the check keeps the empty secret file' test ! -s \
		"$(secret_file jwt_secret)"
	expect_status 0 'secrets.sh passes with one empty file' run_job secrets.sh
	expect 'secrets.sh replaces an empty secret file' test \
		"$(cat "$(secret_file jwt_secret)")" = "$stub_secret-JWT_SECRET"
	expect 'secrets.sh keeps a valid secret file' test \
		"$(secret_identity secret_key)" = "$identity_before"
	expect 'secrets.sh runs the generator only for the empty file' test \
		"$(cat "$host_log")" = 'forgejo generate secret JWT_SECRET'
}

test_failed_generator_leaves_no_file() {
	for generator_mode in fails silent; do
		make_host "generator-$generator_mode"
		set_answer generator-mode "$generator_mode"
		expect_status 1 "secrets.sh fails with a generator that $generator_mode" \
			run_job secrets.sh
		expect "a generator that $generator_mode leaves no file" test -z \
			"$(find "$host_root/etc/forgejo/secrets" -mindepth 1)"
	done

	make_host missing-template
	rm -f -- "$host_root/usr/local/share/aegis-forgejo/app.ini.in"
	expect_status 1 'secrets.sh fails without the template' run_job secrets.sh
	expect 'secrets.sh without the template runs no generator' test ! -s \
		"$host_log"
}

test_secret_scan_of_the_stub_arguments() {
	make_host scan
	run_job secrets.sh || exit 1
	if [ -s "$host_log" ] && ! logs_expose_secret "$scratch"; then
		pass 'no argument of a stubbed command contains a secret'
	else
		fail 'no argument of a stubbed command contains a secret'
	fi
	mkdir -p "$scratch/exposed" || exit 1
	printf 'curl --header token:%s-TOKEN\n' "$stub_secret" \
		>"$scratch/exposed/commands.log"
	expect 'the scan finds a secret in a recorded argument' \
		logs_expose_secret "$scratch/exposed"
	rm -rf -- "${scratch:?}/exposed"
}

test_first_run_creates_each_secret
test_valid_file_stays_and_empty_file_is_replaced
test_failed_generator_leaves_no_file
test_secret_scan_of_the_stub_arguments
finish_tests
