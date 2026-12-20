#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

cat >"$scratch/load-instance.sh" <<'EOF' || exit 1
. "$1/paths.sh"
. "$1/messages.sh"
. "$1/instance.sh"
aegis_forgejo_load_instance || exit 1
for key in HOST_NAME HTTP_PORT; do
	printf '%s=%s\n' "$key" "$(aegis_forgejo_instance_value "$key")"
done
EOF

load_instance() {
	run_in_host sh "$scratch/load-instance.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo"
}

expect_invalid() {
	invalid_case=$1
	message=$2
	shift 2
	write_instance_env "$@"
	expect_status 1 "the validator refuses $invalid_case" load_instance
	expect "the validator names the fault of $invalid_case" output_has "$message"
}

test_instance_file() {
	make_host instance-file
	expect_status 1 'the loader fails without instance.env' load_instance
	expect 'the loader names the missing instance.env' \
		output_has "missing $host_root/etc/aegis-forgejo/instance.env"
	expect_status 0 'instance-file.sh passes' run_job instance-file.sh
	if cmp -s "$forgejo_resources/instance.env.example" \
		"$host_root/etc/aegis-forgejo/instance.env" &&
		[ "$(stat -c %a "$host_root/etc/aegis-forgejo/instance.env")" = 644 ]; then
		pass 'instance-file.sh creates instance.env from the example with mode 644'
	else
		fail 'instance-file.sh creates instance.env from the example with mode 644'
	fi
	write_instance_env HTTP_PORT=3411
	run_job instance-file.sh || exit 1
	expect 'instance-file.sh keeps an existing instance.env' test \
		"$(cat "$host_root/etc/aegis-forgejo/instance.env")" = HTTP_PORT=3411
}

test_defaults() {
	make_host defaults
	run_job instance-file.sh >/dev/null || exit 1
	expect_status 0 'the example values pass the validator' load_instance
	if output_has HOST_NAME=localhost && output_has HTTP_PORT=3300; then
		pass 'the example gives the defaults of host name and port'
	else
		fail 'the example gives the defaults of host name and port'
	fi

	write_instance_env '# a file of an earlier version' '' HOST_NAME=forge.test
	expect_status 0 'an instance.env without a key of the example passes' \
		load_instance
	if output_has HOST_NAME=forge.test && output_has HTTP_PORT=3300; then
		pass 'a key that instance.env lacks gets the default of the example'
	else
		fail 'a key that instance.env lacks gets the default of the example'
	fi

	expect_status 0 'the loader passes with a value of the same name exported' \
		run_in_host aegis_forgejo_instance_HTTP_PORT=1 HTTP_PORT=2 \
		sh "$scratch/load-instance.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo"
	expect 'the loader ignores exported variables' output_has HTTP_PORT=3300

	write_instance_env HOST_NAME=forge-1.home.test HTTP_PORT=65535
	expect_status 0 'a host name with labels and the highest port pass' \
		load_instance
	expect 'the loader returns the values of instance.env' output_has \
		HOST_NAME=forge-1.home.test
	write_instance_env HTTP_PORT=1024
	expect_status 0 'the lowest port that the service can bind passes' \
		load_instance
}

test_example_names_each_key() {
	make_host example
	installed_example=$host_root/usr/local/share/aegis-forgejo/instance.env.example
	write_instance_env HOST_NAME=forge.test
	printf '%s\n' HOST_NAME=localhost >"$installed_example"
	expect_status 1 'the loader fails for an example without a known key' \
		load_instance
	expect 'the loader names the key that the example lacks' \
		output_has "$installed_example: no key HTTP_PORT"
	expect_status 1 'an exported variable does not replace a key of the example' \
		run_in_host aegis_forgejo_instance_HTTP_PORT=3411 \
		sh "$scratch/load-instance.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo"
	rm -f -- "$installed_example"
	expect_status 1 'the loader fails without the example' load_instance
	expect 'the loader names the missing example' \
		output_has "missing $installed_example"
}

test_invalid_values() {
	make_host invalid
	expect_invalid 'an empty host name' 'HOST_NAME is empty' HOST_NAME=
	expect_invalid 'a host name with a space' 'HOST_NAME is not a host name' \
		'HOST_NAME=forge test'
	expect_invalid 'a host name with a leading hyphen' \
		'HOST_NAME is not a host name' HOST_NAME=-forge.test
	expect_invalid 'a host name with an empty label' \
		'HOST_NAME is not a host name' HOST_NAME=forge..test
	expect_invalid 'an address as host name' 'HOST_NAME is not a host name' \
		HOST_NAME=127.0.0.1
	expect_invalid 'a port that is no number' 'HTTP_PORT is not a port number' \
		HTTP_PORT=http
	expect_invalid 'the port 0' 'HTTP_PORT is not a port number' HTTP_PORT=0
	expect_invalid 'the port 80' 'HTTP_PORT is not a port number from 1024' \
		HTTP_PORT=80
	expect_invalid 'the port 1023' 'HTTP_PORT is not a port number from 1024' \
		HTTP_PORT=1023
	expect_invalid 'a port above 65535' 'HTTP_PORT is not a port number' \
		HTTP_PORT=65536
	expect_invalid 'a port with a leading zero' \
		'HTTP_PORT is not a port number' HTTP_PORT=03300
	expect_invalid 'an empty port' 'HTTP_PORT is empty' HTTP_PORT=
	expect_invalid 'an unknown key' 'line 2: unknown key SSH_PORT' \
		HTTP_PORT=3411 SSH_PORT=22
	expect_invalid 'a line without =' 'line 1: not KEY=value' HTTP_PORT
	expect_invalid 'a key with a space before =' 'unknown key HTTP_PORT ' \
		'HTTP_PORT = 3411'

	write_instance_env HTTP_PORT=none HOST_NAME=-
	load_instance >"$command_output" 2>&1
	expect 'the validator reports each invalid value of one file' test \
		"$(grep -c 'instance.env: ' "$command_output")" -eq 2
}

test_instance_file
test_defaults
test_example_names_each_key
test_invalid_values
finish_tests
