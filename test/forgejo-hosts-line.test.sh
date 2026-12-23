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

test_custom_hostname_entry() {
	make_host name
	printf '%s\n' '127.0.0.1 localhost' '# local names' '10.0.0.7 printer' \
		>"$host_root/etc/hosts"
	chmod 600 "$host_root/etc/hosts" || exit 1
	write_instance_env INSTANCE_URL=http://forge.test:3300
	expect_status 1 'check fails before entry is added' \
		run_job hosts-line.sh --check
	expect 'check error prints expected entry' output_has \
		"$host_root/etc/hosts: expected single entry: 127.0.0.1 forge.test # aegis-forgejo"
	expect_status 0 'hosts-line.sh succeeds for custom hostname' \
		run_job hosts-line.sh
	expect_hosts 'hosts-line.sh appends entry and preserves existing lines' \
		'127.0.0.1 localhost' '# local names' '10.0.0.7 printer' \
		'127.0.0.1 forge.test # aegis-forgejo'
	expect 'hosts-line.sh preserves /etc/hosts mode' test \
		"$(stat -c %a "$host_root/etc/hosts")" = 600
	expect_status 0 'check succeeds when entry is present' \
		run_job hosts-line.sh --check

	touch -d @1000000000 "$host_root/etc/hosts" || exit 1
	identity_before=$(hosts_identity)
	expect_status 0 'repeat hosts-line.sh run succeeds' run_job hosts-line.sh
	expect 'repeat run leaves /etc/hosts inode and timestamp unchanged' test \
		"$(hosts_identity)" = "$identity_before"

	write_instance_env INSTANCE_URL=http://forge-2.test:3300
	expect_status 1 'check fails after hostname changes' \
		run_job hosts-line.sh --check
	run_job hosts-line.sh || exit 1
	expect_hosts 'changed hostname replaces managed entry' '127.0.0.1 localhost' \
		'# local names' '10.0.0.7 printer' \
		'127.0.0.1 forge-2.test # aegis-forgejo'

	write_instance_env INSTANCE_URL=http://localhost:3300
	expect_status 1 'check fails when managed entry exists for localhost' \
		run_job hosts-line.sh --check
	expect 'check error reports unexpected tag' output_has \
		'has unexpected # aegis-forgejo entry'
	run_job hosts-line.sh || exit 1
	expect_hosts 'switching to localhost removes managed entry' \
		'127.0.0.1 localhost' '# local names' '10.0.0.7 printer'
	expect_status 0 'check succeeds for localhost without managed entry' \
		run_job hosts-line.sh --check
	expect 'hosts-line.sh leaves no temporary files' test \
		"$(find "$host_root/etc" -maxdepth 1 -name 'hosts*' | wc -l)" -eq 1
}

test_repairs() {
	make_host repairs
	write_instance_env INSTANCE_URL=http://forge.test:3300
	printf '%s\n' '127.0.0.1 old.test # aegis-forgejo' '10.0.0.7 printer' \
		'127.0.0.1 forge.test # aegis-forgejo  ' '10.0.0.8 scanner' \
		>"$host_root/etc/hosts"
	expect_status 1 'check fails when duplicate tagged entries exist' \
		run_job hosts-line.sh --check
	run_job hosts-line.sh || exit 1
	expect_hosts 'hosts-line.sh deduplicates tagged entries and keeps lines between them' \
		'10.0.0.7 printer' '10.0.0.8 scanner' \
		'127.0.0.1 forge.test # aegis-forgejo'

	printf '127.0.0.1 localhost' >"$host_root/etc/hosts"
	run_job hosts-line.sh || exit 1
	expect_hosts 'hosts-line.sh handles file without trailing newline' \
		'127.0.0.1 localhost' '127.0.0.1 forge.test # aegis-forgejo'

	printf '%s\n' '10.0.0.7 printer' >"$host/linked-hosts"
	ln -sf "$host/linked-hosts" "$host_root/etc/hosts" || exit 1
	run_job hosts-line.sh || exit 1
	if [ -L "$host_root/etc/hosts" ] && [ ! -L "$host/linked-hosts" ]; then
		expect_hosts 'hosts-line.sh updates symlink target without replacing symlink' \
			'10.0.0.7 printer' '127.0.0.1 forge.test # aegis-forgejo'
	else
		fail 'hosts-line.sh updates symlink target without replacing symlink'
	fi

	rm -f -- "$host_root/etc/hosts"
	run_job hosts-line.sh || exit 1
	expect_hosts 'hosts-line.sh creates missing /etc/hosts for custom hostname' \
		'127.0.0.1 forge.test # aegis-forgejo'
	expect 'newly created /etc/hosts has mode 644' test \
		"$(stat -c %a "$host_root/etc/hosts")" = 644
}

test_removal() {
	make_host removal
	printf '%s\n' '10.0.0.7 printer' '127.0.0.1 forge.test # aegis-forgejo' \
		>"$host_root/etc/hosts"
	write_instance_env HTTP_PORT=none
	expect_status 1 'hosts-line.sh fails on invalid instance.env' \
		run_job hosts-line.sh
	expect_status 0 'hosts-line.sh --remove succeeds despite invalid instance.env' \
		run_job hosts-line.sh --remove
	expect_hosts 'hosts-line.sh --remove deletes only tagged entry' \
		'10.0.0.7 printer'
	expect_status 2 'unknown hosts-line.sh flag exits 2' \
		run_job hosts-line.sh --add
}

test_custom_hostname_entry
test_repairs
test_removal
finish_tests
