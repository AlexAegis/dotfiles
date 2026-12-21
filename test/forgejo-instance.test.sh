#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

cat >"$scratch/load-instance.sh" <<'EOF' || exit 1
. "$1/paths.sh"
. "$1/messages.sh"
. "$1/instance.sh"
case ${2:-} in
	--core) aegis_forgejo_load_core_instance || exit 1 ;;
	--client) aegis_forgejo_load_client_instance || exit 1 ;;
	*) aegis_forgejo_load_instance || exit 1 ;;
esac
for key in HOST_NAME HTTP_PORT BACKUP_KEEP ADMIN_NAME ADMIN_EMAIL \
	PACKAGE_OWNER MIRROR_OWNER CARGO_REGISTRY NPM_SCOPE BACKUP_DIR; do
	printf '%s=%s\n' "$key" "$(aegis_forgejo_instance_value "$key")"
done
printf 'unset:%s\n' "$aegis_forgejo_unset_keys"
if [ -n "${2:-}" ] && [ "$2" != --core ] && [ "$2" != --client ]; then
	aegis_forgejo_require_instance_value "$2"
fi
EOF

load_instance() {
	run_in_host sh "$scratch/load-instance.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo"
}

load_instance_arg() {
	run_in_host sh "$scratch/load-instance.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" "$1"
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
	if output_has HOST_NAME=localhost && output_has HTTP_PORT=3300 &&
		output_has BACKUP_KEEP=14; then
		pass 'example supplies default HOST_NAME, HTTP_PORT and BACKUP_KEEP'
	else
		fail 'example supplies default HOST_NAME, HTTP_PORT and BACKUP_KEEP'
	fi
	expect 'unset keys list records all seven non-defaulted keys' output_has \
		'unset: ADMIN_NAME ADMIN_EMAIL PACKAGE_OWNER MIRROR_OWNER CARGO_REGISTRY NPM_SCOPE BACKUP_DIR'
	expect_status 1 'require_instance_value fails when BACKUP_DIR is unset' \
		load_instance_arg BACKUP_DIR
	expect 'require_instance_value reports unset key' \
		output_has 'BACKUP_DIR is not set'

	write_instance_env '# older config missing newer keys' '' HOST_NAME=forge.test
	expect_status 0 'instance.env omitting newer keys passes' load_instance
	if output_has HOST_NAME=forge.test && output_has HTTP_PORT=3300 &&
		output_has BACKUP_KEEP=14 && output_has ADMIN_NAME= &&
		output_has 'unset: ADMIN_NAME ADMIN_EMAIL PACKAGE_OWNER MIRROR_OWNER CARGO_REGISTRY NPM_SCOPE BACKUP_DIR'; then
		pass 'omitted keys inherit defaults from instance.env.example'
	else
		fail 'omitted keys inherit defaults from instance.env.example'
	fi

	expect_status 0 'loader succeeds when matching env vars are exported' \
		run_in_host aegis_forgejo_instance_HTTP_PORT=1 HTTP_PORT=2 \
		sh "$scratch/load-instance.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo"
	expect 'loader ignores exported environment variables' output_has HTTP_PORT=3300

	mkdir -p "$host/backup" || exit 1
	write_instance_env HOST_NAME=forge-1.home.test HTTP_PORT=65535 \
		BACKUP_KEEP=1 ADMIN_NAME=forge_admin ADMIN_EMAIL=admin+forge@mail.test \
		PACKAGE_OWNER=packages MIRROR_OWNER=mirror-1 CARGO_REGISTRY=private \
		NPM_SCOPE=@private-scope "BACKUP_DIR=$host/backup"
	expect_status 0 'complete valid config passes' load_instance_arg BACKUP_DIR
	if output_has HOST_NAME=forge-1.home.test &&
		output_has ADMIN_NAME=forge_admin &&
		output_has NPM_SCOPE=@private-scope &&
		output_has "BACKUP_DIR=$host/backup" &&
		grep -qxF 'unset:' "$command_output"; then
		pass 'complete config leaves no unset keys and returns all values'
	else
		fail 'complete config leaves no unset keys and returns all values'
	fi
	write_instance_env HTTP_PORT=1024 BACKUP_KEEP=999999 \
		ADMIN_NAME=a PACKAGE_OWNER=b CARGO_REGISTRY=c NPM_SCOPE=@x
	expect_status 0 'boundary port, BACKUP_KEEP and single-char names pass' \
		load_instance

	mkdir -p "$host_root/var/lib/forgejo-backups" "$host/unsearchable" || exit 1
	write_instance_env "BACKUP_DIR=$host_root/var/lib/forgejo-backups"
	expect_status 0 'sibling directory sharing prefix with work dir passes' \
		load_instance

	chmod 000 "$host/unsearchable" || exit 1
	write_instance_env "BACKUP_DIR=$host/unsearchable"
	expect_status 0 'non-root reader resolves mode 000 BACKUP_DIR' load_instance
	chmod 700 "$host/unsearchable" || exit 1

	write_instance_env "BACKUP_DIR=$host/not-on-this-host" \
		PACKAGE_OWNER=pkgs CARGO_REGISTRY=priv NPM_SCOPE=@priv
	expect_status 0 'core loader allows missing non-default BACKUP_DIR for host move' \
		load_instance_arg --core
	expect_status 0 'client loader validates client keys without resolving BACKUP_DIR' \
		load_instance_arg --client
	expect_status 1 'full loader still rejects missing BACKUP_DIR' load_instance
	write_instance_env "BACKUP_DIR=$host/not-on-this-host" NPM_SCOPE=bad-scope
	expect_status 1 'client loader rejects invalid client key' \
		load_instance_arg --client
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
	mkdir -p "$host_root/var/lib/forgejo/data" "$host_root/etc/forgejo" \
		"$host/backup" || exit 1
	ln -s "$host_root/var/lib/forgejo/data" "$host/link-into-work" || exit 1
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
	expect_invalid 'empty BACKUP_KEEP' 'BACKUP_KEEP is empty' BACKUP_KEEP=
	expect_invalid 'BACKUP_KEEP 0' \
		'BACKUP_KEEP must be an integer from 1 to 999999' BACKUP_KEEP=0
	expect_invalid 'BACKUP_KEEP with leading zero' \
		'BACKUP_KEEP must be an integer from 1 to 999999' BACKUP_KEEP=07
	expect_invalid 'BACKUP_KEEP above 999999' \
		'BACKUP_KEEP must be an integer from 1 to 999999' BACKUP_KEEP=1000000
	expect_invalid 'ADMIN_NAME with space' \
		'ADMIN_NAME must use letters, digits, - and _' 'ADMIN_NAME=forge admin'
	expect_invalid 'PACKAGE_OWNER starting like option' \
		'PACKAGE_OWNER must use letters, digits, - and _' PACKAGE_OWNER=--admin
	expect_invalid 'MIRROR_OWNER trailing hyphen' \
		'MIRROR_OWNER must use letters, digits, - and _' MIRROR_OWNER=mirror-
	expect_invalid 'CARGO_REGISTRY with slash' \
		'CARGO_REGISTRY must use letters, digits, - and _' CARGO_REGISTRY=a/b
	expect_invalid 'ADMIN_EMAIL without @' \
		'ADMIN_EMAIL is not a valid email address' ADMIN_EMAIL=admin.mail.test
	expect_invalid 'ADMIN_EMAIL without domain dot' \
		'ADMIN_EMAIL is not a valid email address' ADMIN_EMAIL=admin@localhost
	expect_invalid 'NPM_SCOPE without @' \
		'NPM_SCOPE must start with @' NPM_SCOPE=private
	expect_invalid 'NPM_SCOPE with uppercase letter' \
		'NPM_SCOPE must start with @' NPM_SCOPE=@Private
	expect_invalid 'relative BACKUP_DIR' 'BACKUP_DIR is not an absolute path' \
		BACKUP_DIR=backups
	expect_invalid 'missing BACKUP_DIR' \
		'BACKUP_DIR does not exist or is not a directory' \
		"BACKUP_DIR=$host/missing-dir"
	expect_invalid 'root BACKUP_DIR' 'BACKUP_DIR must not be /' BACKUP_DIR=/
	expect_invalid 'path resolving to root BACKUP_DIR' \
		'BACKUP_DIR must not be /' BACKUP_DIR=/usr/..
	expect_invalid 'BACKUP_DIR equal to config directory' \
		'BACKUP_DIR must not be inside backed-up directory' \
		"BACKUP_DIR=$host_root/etc/forgejo"
	expect_invalid 'BACKUP_DIR inside work directory' \
		'BACKUP_DIR must not be inside backed-up directory' \
		"BACKUP_DIR=$host_root/var/lib/forgejo/data"
	expect_invalid 'symlink BACKUP_DIR pointing into work directory' \
		'BACKUP_DIR must not be inside backed-up directory' \
		"BACKUP_DIR=$host/link-into-work"
	expect_invalid 'BACKUP_DIR equal to instance directory' \
		'BACKUP_DIR must not be inside backed-up directory' \
		"BACKUP_DIR=$host_root/etc/aegis-forgejo"
	expect_invalid 'BACKUP_DIR containing backed-up directory' \
		'BACKUP_DIR must not contain backed-up directory' \
		"BACKUP_DIR=$host_root/etc"
	printf 'not-a-dir\n' >"$host/regular-file"
	expect_invalid 'regular file as BACKUP_DIR' \
		'BACKUP_DIR does not exist or is not a directory' \
		"BACKUP_DIR=$host/regular-file"
	expect_invalid 'unknown key' ':2: unknown key SSH_PORT' \
		HTTP_PORT=3411 SSH_PORT=22
	expect_invalid 'line without =' ':1: expected KEY=value' HTTP_PORT
	expect_invalid 'key with space before =' 'unknown key HTTP_PORT ' \
		'HTTP_PORT = 3411'

	write_instance_env HTTP_PORT=none HOST_NAME=- BACKUP_KEEP=0 NPM_SCOPE=bad
	load_instance >"$command_output" 2>&1
	expect 'validator reports all invalid values in one pass' test \
		"$(grep -c 'instance.env: ' "$command_output")" -eq 4
}

test_instance_file
test_defaults
test_example_defines_all_keys
test_invalid_values
finish_tests
