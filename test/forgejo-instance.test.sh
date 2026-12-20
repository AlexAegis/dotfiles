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
	expect_status 1 "validator rejects $invalid_case" load_instance
	expect "validator error explains $invalid_case" output_has "$message"
}

test_instance_file() {
	make_host instance-file
	expect_status 1 'loader fails when instance.env is missing' load_instance
	expect 'loader reports missing instance.env path' \
		output_has "missing $host_root/etc/aegis-forgejo/instance.env"
	expect_status 0 'instance-file.sh succeeds' run_job instance-file.sh
	if cmp -s "$forgejo_resources/instance.env.example" \
		"$host_root/etc/aegis-forgejo/instance.env" &&
		[ "$(stat -c %a "$host_root/etc/aegis-forgejo/instance.env")" = 644 ]; then
		pass 'instance-file.sh creates instance.env from example with mode 644'
	else
		fail 'instance-file.sh creates instance.env from example with mode 644'
	fi
	write_instance_env HTTP_PORT=3411
	run_job instance-file.sh || exit 1
	expect 'instance-file.sh preserves existing instance.env' test \
		"$(cat "$host_root/etc/aegis-forgejo/instance.env")" = HTTP_PORT=3411
}

test_defaults() {
	make_host defaults
	run_job instance-file.sh >/dev/null || exit 1
	expect_status 0 'example config passes validation' load_instance
	if output_has HOST_NAME=localhost && output_has HTTP_PORT=3300; then
		pass 'example supplies default HOST_NAME and HTTP_PORT'
	else
		fail 'example supplies default HOST_NAME and HTTP_PORT'
	fi

	write_instance_env '# older config missing HTTP_PORT' '' HOST_NAME=forge.test
	expect_status 0 'instance.env omitting optional keys passes' \
		load_instance
	if output_has HOST_NAME=forge.test && output_has HTTP_PORT=3300; then
		pass 'omitted keys inherit defaults from instance.env.example'
	else
		fail 'omitted keys inherit defaults from instance.env.example'
	fi

	expect_status 0 'loader succeeds when matching env vars are exported' \
		run_in_host aegis_forgejo_instance_HTTP_PORT=1 HTTP_PORT=2 \
		sh "$scratch/load-instance.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo"
	expect 'loader ignores exported environment variables' output_has HTTP_PORT=3300

	write_instance_env HOST_NAME=forge-1.home.test HTTP_PORT=65535
	expect_status 0 'multi-label hostname and port 65535 pass' \
		load_instance
	expect 'loader returns values from instance.env' output_has \
		HOST_NAME=forge-1.home.test
	write_instance_env HTTP_PORT=1024
	expect_status 0 'port 1024 passes validation' \
		load_instance
}

test_example_defines_all_keys() {
	make_host example
	installed_example=$host_root/usr/local/share/aegis-forgejo/instance.env.example
	write_instance_env HOST_NAME=forge.test
	printf '%s\n' HOST_NAME=localhost >"$installed_example"
	expect_status 1 'loader fails when example omits a required key' \
		load_instance
	expect 'loader reports missing default key' \
		output_has "$installed_example: missing default for HTTP_PORT"
	expect_status 1 'exported env var cannot satisfy missing example default' \
		run_in_host aegis_forgejo_instance_HTTP_PORT=3411 \
		sh "$scratch/load-instance.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo"
	rm -f -- "$installed_example"
	expect_status 1 'loader fails when example file is missing' load_instance
	expect 'loader reports missing example path' \
		output_has "missing $installed_example"
}

test_invalid_values() {
	make_host invalid
	expect_invalid 'empty hostname' 'HOST_NAME is empty' HOST_NAME=
	expect_invalid 'hostname with space' 'HOST_NAME is not a valid hostname' \
		'HOST_NAME=forge test'
	expect_invalid 'hostname with leading hyphen' \
		'HOST_NAME is not a valid hostname' HOST_NAME=-forge.test
	expect_invalid 'hostname with empty label' \
		'HOST_NAME is not a valid hostname' HOST_NAME=forge..test
	expect_invalid 'IPv4 address as hostname' 'HOST_NAME is not a valid hostname' \
		HOST_NAME=127.0.0.1
	expect_invalid 'non-numeric port' \
		'HTTP_PORT must be a port between 1024 and 65535' HTTP_PORT=http
	expect_invalid 'port 0' 'HTTP_PORT must be a port between 1024 and 65535' \
		HTTP_PORT=0
	expect_invalid 'port 80' 'HTTP_PORT must be a port between 1024 and 65535' \
		HTTP_PORT=80
	expect_invalid 'port 1023' 'HTTP_PORT must be a port between 1024 and 65535' \
		HTTP_PORT=1023
	expect_invalid 'port above 65535' \
		'HTTP_PORT must be a port between 1024 and 65535' HTTP_PORT=65536
	expect_invalid 'port with leading zero' \
		'HTTP_PORT must be a port between 1024 and 65535' HTTP_PORT=03300
	expect_invalid 'empty port' 'HTTP_PORT is empty' HTTP_PORT=
	expect_invalid 'unknown key' ':2: unknown key SSH_PORT' \
		HTTP_PORT=3411 SSH_PORT=22
	expect_invalid 'line without =' ':1: expected KEY=value' HTTP_PORT
	expect_invalid 'key with space before =' 'unknown key HTTP_PORT ' \
		'HTTP_PORT = 3411'

	write_instance_env HTTP_PORT=none HOST_NAME=-
	load_instance >"$command_output" 2>&1
	expect 'validator reports all invalid values in one pass' test \
		"$(grep -c 'instance.env: ' "$command_output")" -eq 2
}

test_instance_file
test_defaults
test_example_defines_all_keys
test_invalid_values
finish_tests
