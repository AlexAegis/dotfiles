#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

hosts_identity() {
	stat -c '%i %Y %a' "$host_root/etc/hosts"
}

expect_hosts() {
	expectation=$1
	shift
	if [ "$(cat "$host_root/etc/hosts")" = "$(printf '%s\n' "$@")" ]; then
		pass "$expectation"
	else
		fail "$expectation"
		sed 's/^/    /' "$host_root/etc/hosts"
	fi
}

test_line_of_a_name() {
	make_host name
	printf '%s\n' '127.0.0.1 localhost' '# local names' '10.0.0.7 printer' \
		>"$host_root/etc/hosts"
	chmod 600 "$host_root/etc/hosts" || exit 1
	write_instance_env HOST_NAME=forge.test
	expect_status 1 'the check fails before the line exists' \
		run_job hosts-line.sh --check
	expect 'the check names the line that the hosts file lacks' output_has \
		'does not contain exactly the line: 127.0.0.1 forge.test # aegis-forgejo'
	expect_status 0 'hosts-line.sh passes for a name' run_job hosts-line.sh
	expect_hosts 'hosts-line.sh adds one line and keeps the other lines' \
		'127.0.0.1 localhost' '# local names' '10.0.0.7 printer' \
		'127.0.0.1 forge.test # aegis-forgejo'
	expect 'hosts-line.sh keeps the mode of the hosts file' test \
		"$(stat -c %a "$host_root/etc/hosts")" = 600
	expect_status 0 'the check passes for the line of the name' \
		run_job hosts-line.sh --check

	touch -d @1000000000 "$host_root/etc/hosts" || exit 1
	identity_before=$(hosts_identity)
	expect_status 0 'a second run passes' run_job hosts-line.sh
	expect 'a second run adds no line and keeps the file' test \
		"$(hosts_identity)" = "$identity_before"

	write_instance_env HOST_NAME=forge-2.test
	expect_status 1 'the check fails after a new name' \
		run_job hosts-line.sh --check
	run_job hosts-line.sh || exit 1
	expect_hosts 'a new name replaces the old line' '127.0.0.1 localhost' \
		'# local names' '10.0.0.7 printer' \
		'127.0.0.1 forge-2.test # aegis-forgejo'

	write_instance_env HOST_NAME=localhost
	expect_status 1 'the check fails for a line that localhost does not need' \
		run_job hosts-line.sh --check
	expect 'the check names the tag of the line that must go' output_has \
		'contains a line with # aegis-forgejo'
	run_job hosts-line.sh || exit 1
	expect_hosts 'the name localhost removes the line' '127.0.0.1 localhost' \
		'# local names' '10.0.0.7 printer'
	expect_status 0 'the check passes for localhost without a line' \
		run_job hosts-line.sh --check
	expect 'hosts-line.sh leaves no temporary file' test \
		"$(find "$host_root/etc" -maxdepth 1 -name 'hosts*' | wc -l)" -eq 1
}

test_repairs() {
	make_host repairs
	write_instance_env HOST_NAME=forge.test
	printf '%s\n' '127.0.0.1 old.test # aegis-forgejo' '10.0.0.7 printer' \
		'127.0.0.1 forge.test # aegis-forgejo  ' '10.0.0.8 scanner' \
		>"$host_root/etc/hosts"
	expect_status 1 'the check fails for two lines with the tag' \
		run_job hosts-line.sh --check
	run_job hosts-line.sh || exit 1
	expect_hosts 'hosts-line.sh keeps the lines between two lines with the tag' \
		'10.0.0.7 printer' '10.0.0.8 scanner' \
		'127.0.0.1 forge.test # aegis-forgejo'

	printf '127.0.0.1 localhost' >"$host_root/etc/hosts"
	run_job hosts-line.sh || exit 1
	expect_hosts 'hosts-line.sh adds the line after a last line without newline' \
		'127.0.0.1 localhost' '127.0.0.1 forge.test # aegis-forgejo'

	printf '%s\n' '10.0.0.7 printer' >"$host/linked-hosts"
	ln -sf "$host/linked-hosts" "$host_root/etc/hosts" || exit 1
	run_job hosts-line.sh || exit 1
	if [ -L "$host_root/etc/hosts" ] && [ ! -L "$host/linked-hosts" ]; then
		expect_hosts 'hosts-line.sh changes the target of a linked hosts file' \
			'10.0.0.7 printer' '127.0.0.1 forge.test # aegis-forgejo'
	else
		fail 'hosts-line.sh changes the target of a linked hosts file'
	fi

	rm -f -- "$host_root/etc/hosts"
	run_job hosts-line.sh || exit 1
	expect_hosts 'hosts-line.sh creates a missing hosts file for a name' \
		'127.0.0.1 forge.test # aegis-forgejo'
	expect 'a created hosts file has the mode 644' test \
		"$(stat -c %a "$host_root/etc/hosts")" = 644
}

test_removal() {
	make_host removal
	printf '%s\n' '10.0.0.7 printer' '127.0.0.1 forge.test # aegis-forgejo' \
		>"$host_root/etc/hosts"
	write_instance_env HTTP_PORT=none
	expect_status 1 'hosts-line.sh fails for an invalid instance value' \
		run_job hosts-line.sh
	expect_status 0 'the removal passes with an invalid instance value' \
		run_job hosts-line.sh --remove
	expect_hosts 'the removal deletes only the line with the tag' \
		'10.0.0.7 printer'
	expect_status 2 'an unknown option of hosts-line.sh is a usage error' \
		run_job hosts-line.sh --add
}

test_line_of_a_name
test_repairs
test_removal
finish_tests
