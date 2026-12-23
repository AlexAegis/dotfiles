#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

cat >"$scratch/load-instance.sh" <<'EOF' || exit 1
. "$1/paths.sh"
. "$1/messages.sh"
. "$1/instance-url.sh"
. "$1/instance.sh"
case ${2:-} in
	--core) aegis_forgejo_load_core_instance || exit 1 ;;
	--client) aegis_forgejo_load_client_instance || exit 1 ;;
	*) aegis_forgejo_load_instance || exit 1 ;;
esac
for key in INSTANCE_URL HTTP_PORT BACKUP_KEEP ADMIN_NAME ADMIN_EMAIL \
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
	write_instance_env "BACKUP_DIR=$host/backup" "$@"
	expect_status 1 "validator rejects $invalid_case" load_instance
	expect "validator error explains $invalid_case" output_has "$message"
}

test_instance_file() {
	make_host instance-file
	expect_status 1 'loader fails when instance.env is missing' load_instance
	expect 'loader reports missing instance.env path' \
		output_has "missing $host_root/etc/aegis-forgejo/instance.env"
	expect_status 1 'instance-file.sh --check fails before creation' \
		run_job instance-file.sh --check
	expect_status 0 'instance-file.sh succeeds' run_job instance-file.sh
	if cmp -s "$forgejo_resources/instance.env.example" \
		"$host_root/etc/aegis-forgejo/instance.env" &&
		[ "$(stat -c %a "$host_root/etc/aegis-forgejo/instance.env")" = 644 ]; then
		pass 'instance-file.sh creates instance.env from example with mode 644'
	else
		fail 'instance-file.sh creates instance.env from example with mode 644'
	fi
	expect_status 0 'instance-file.sh --check succeeds after sync' \
		run_job instance-file.sh --check

	touch -d @1000000000 "$host_root/etc/aegis-forgejo/instance.env" || exit 1
	id_before=$(stat -c '%i %Y %a' "$host_root/etc/aegis-forgejo/instance.env")
	expect_status 0 'repeat instance-file.sh succeeds quietly' \
		run_job instance-file.sh
	expect 'repeat instance-file.sh preserves inode and timestamp when unchanged' \
		test "$(stat -c '%i %Y %a' "$host_root/etc/aegis-forgejo/instance.env")" = \
		"$id_before"

	write_raw_instance_env HTTP_PORT=3411
	expect_status 1 'instance-file.sh --check fails on drifted instance.env' \
		run_job instance-file.sh --check
	expect_status 0 'instance-file.sh updates drifted instance.env' \
		run_job instance-file.sh
	expect 'instance-file.sh syncs drifted instance.env back to example' cmp -s \
		"$forgejo_resources/instance.env.example" \
		"$host_root/etc/aegis-forgejo/instance.env"
	expect_status 2 'instance-file.sh rejects unknown flag' \
		run_job instance-file.sh --bogus

	mkdir -p "$host/sym-target-dir" || exit 1
	rm -f -- "$host_root/etc/aegis-forgejo/instance.env"
	ln -s "$host/sym-target-dir" "$host_root/etc/aegis-forgejo/instance.env" ||
		exit 1
	expect_status 1 'instance-file.sh refuses symlink-to-directory instance.env' \
		run_job instance-file.sh
	expect 'instance-file.sh symlink refusal names instance.env' \
		output_has "refusing symlink config file: $host_root/etc/aegis-forgejo/instance.env"
	expect 'refused symlink-to-directory writes zero files into target dir' \
		test -z "$(find "$host/sym-target-dir" -mindepth 1)"
	rm -f -- "$host_root/etc/aegis-forgejo/instance.env"
	printf 'INSTANCE_URL=x\n' >"$host/sym-target-file"
	ln -s "$host/sym-target-file" "$host_root/etc/aegis-forgejo/instance.env" ||
		exit 1
	expect_status 1 'instance-file.sh refuses symlink-to-file instance.env' \
		run_job instance-file.sh
}

test_defaults() {
	make_host defaults
	mkdir -p "$host/backup" || exit 1
	run_job instance-file.sh >/dev/null || exit 1
	expect_status 0 'core loader passes with module defaults' \
		load_instance_arg --core
	if output_has INSTANCE_URL=https://code.alexaegis.hu &&
		output_has HTTP_PORT=3300 &&
		output_has BACKUP_KEEP=14 && output_has ADMIN_NAME=AlexAegis &&
		output_has ADMIN_EMAIL=alexaegis@pm.me &&
		output_has PACKAGE_OWNER=packages && output_has MIRROR_OWNER=mirrors &&
		output_has CARGO_REGISTRY=aegis && output_has NPM_SCOPE=@alexaegis-private &&
		output_has BACKUP_DIR=/var/backups/forgejo; then
		pass 'example supplies all ten committed instance defaults'
	else
		fail 'example supplies all ten committed instance defaults'
	fi

	write_instance_env "BACKUP_DIR=$host/backup"
	expect_status 0 'local BACKUP_DIR override passes full validation with zero unset keys' \
		load_instance_arg BACKUP_DIR
	if output_has INSTANCE_URL=https://code.alexaegis.hu &&
		output_has ADMIN_NAME=AlexAegis &&
		output_has "BACKUP_DIR=$host/backup" &&
		grep -qxF 'unset:' "$command_output"; then
		pass 'instance.local.env overlays instance.env cleanly'
	else
		fail 'instance.local.env overlays instance.env cleanly'
	fi

	write_instance_env ADMIN_NAME= ADMIN_EMAIL= PACKAGE_OWNER= MIRROR_OWNER= \
		CARGO_REGISTRY= NPM_SCOPE= BACKUP_DIR=
	expect_status 0 'clearing all seven non-core keys in instance.local.env passes' \
		load_instance
	expect 'unset keys list records all seven cleared non-core keys' output_has \
		'unset: ADMIN_NAME ADMIN_EMAIL PACKAGE_OWNER MIRROR_OWNER CARGO_REGISTRY NPM_SCOPE BACKUP_DIR'
	expect_status 1 'require_instance_value fails when BACKUP_DIR is cleared' \
		load_instance_arg BACKUP_DIR
	expect 'require_instance_value reports unset key naming instance.local.env' \
		output_has "$host_root/etc/aegis-forgejo/instance.local.env: BACKUP_DIR is not set"

	write_instance_env '# local override' '' INSTANCE_URL=http://forge.test:3300 \
		"BACKUP_DIR=$host/backup"
	expect_status 0 'instance.local.env with comments and single override passes' \
		load_instance
	if output_has INSTANCE_URL=http://forge.test:3300 &&
		output_has HTTP_PORT=3300 &&
		output_has BACKUP_KEEP=14 && output_has ADMIN_NAME=AlexAegis; then
		pass 'omitted local keys inherit defaults from instance.env'
	else
		fail 'omitted local keys inherit defaults from instance.env'
	fi

	expect_status 0 'loader succeeds when matching env vars are exported' \
		run_in_host aegis_forgejo_instance_HTTP_PORT=1 HTTP_PORT=2 \
		sh "$scratch/load-instance.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo"
	expect 'loader ignores exported environment variables' output_has HTTP_PORT=3300

	write_instance_env INSTANCE_URL=http://forge-1.home.test:65535 HTTP_PORT=65535 \
		BACKUP_KEEP=1 ADMIN_NAME=forge_admin ADMIN_EMAIL=admin+forge@mail.test \
		PACKAGE_OWNER=packages MIRROR_OWNER=mirror-1 CARGO_REGISTRY=private \
		NPM_SCOPE=@private-scope "BACKUP_DIR=$host/backup"
	expect_status 0 'complete valid config passes' load_instance_arg BACKUP_DIR
	if output_has INSTANCE_URL=http://forge-1.home.test:65535 &&
		output_has ADMIN_NAME=forge_admin &&
		output_has NPM_SCOPE=@private-scope &&
		output_has "BACKUP_DIR=$host/backup" &&
		grep -qxF 'unset:' "$command_output"; then
		pass 'complete config leaves no unset keys and returns all values'
	else
		fail 'complete config leaves no unset keys and returns all values'
	fi
	write_instance_env HTTP_PORT=1024 BACKUP_KEEP=999999 \
		ADMIN_NAME=a PACKAGE_OWNER=b CARGO_REGISTRY=c NPM_SCOPE=@x \
		"BACKUP_DIR=$host/backup"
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
	write_instance_env INSTANCE_URL=https://forge.test
	printf '%s\n' INSTANCE_URL=http://localhost:3300 >"$installed_example"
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
		"$host/backup" "$host/outside-dir" || exit 1
	ln -s "$host_root/var/lib/forgejo/data" "$host/link-into-work" || exit 1
	ln -s "$host/outside-dir" "$host/link-outside" || exit 1
	expect_invalid 'the old host name key' ':2: unknown key HOST_NAME' \
		HOST_NAME=forge.test
	expect_invalid 'empty address' 'INSTANCE_URL is empty' INSTANCE_URL=
	for bad_url in 'https://forge test' https://-forge.test https://forge..test \
		https://127.0.0.1 https:// https://Forge.test https://user@forge.test \
		https://forge.test/ https://forge.test/git https://forge.test:443 \
		https://forge.test:3300 http://forge.test http://forge.test:3400 \
		http://forge.test:3300/ http://:3300 http://a:b:3300 forge.test \
		HTTPS://forge.test ssh://forge.test "https://$(printf '%064d' 0).test"; do
		expect_invalid "address $bad_url" \
			"INSTANCE_URL must be https://<host> or http://<host>:3300, with a lowercase host name: $bad_url" \
			"INSTANCE_URL=$bad_url"
	done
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
		'BACKUP_DIR must not contain . or .. path segments' BACKUP_DIR=/usr/..
	expect_invalid 'BACKUP_DIR with dot segment' \
		'BACKUP_DIR must not contain . or .. path segments' \
		"BACKUP_DIR=$host/link-outside/."
	expect_invalid 'BACKUP_DIR with trailing .. segment' \
		'BACKUP_DIR must not contain . or .. path segments' \
		"BACKUP_DIR=$host/outside-dir/missing/.."
	expect_invalid 'BACKUP_DIR equal to config directory' \
		'BACKUP_DIR must not be inside backed-up directory' \
		"BACKUP_DIR=$host_root/etc/forgejo"
	expect_invalid 'BACKUP_DIR inside work directory' \
		'BACKUP_DIR must not be inside backed-up directory' \
		"BACKUP_DIR=$host_root/var/lib/forgejo/data"
	expect_invalid 'symlink BACKUP_DIR pointing into work directory' \
		'BACKUP_DIR must not be inside backed-up directory' \
		"BACKUP_DIR=$host/link-into-work"
	expect_invalid 'symlink BACKUP_DIR pointing outside work directory' \
		'BACKUP_DIR must not be a symlink' \
		"BACKUP_DIR=$host/link-outside"
	expect_invalid 'trailing-slash symlink BACKUP_DIR' \
		'BACKUP_DIR must not be a symlink' \
		"BACKUP_DIR=$host/link-outside/"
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
	expect_invalid 'unknown key' ':3: unknown key SSH_PORT' \
		HTTP_PORT=3411 SSH_PORT=22
	expect_invalid 'line without =' ':2: expected KEY=value' HTTP_PORT
	expect_invalid 'key with space before =' 'unknown key HTTP_PORT ' \
		'HTTP_PORT = 3411'

	write_instance_env "BACKUP_DIR=$host/backup" \
		HTTP_PORT=none INSTANCE_URL=- BACKUP_KEEP=0 NPM_SCOPE=bad
	load_instance >"$command_output" 2>&1
	expect 'validator reports all invalid values in one pass naming instance.local.env' \
		test "$(grep -c 'instance.local.env: ' "$command_output")" -eq 4

	rm -f -- "$host_root/etc/aegis-forgejo/instance.local.env"
	printf 'INSTANCE_URL=https://forge.test\n' >"$host/real-local.env"
	ln -s "$host/real-local.env" "$host_root/etc/aegis-forgejo/instance.local.env" ||
		exit 1
	expect_status 1 'loader refuses symlink instance.local.env' load_instance
	expect 'symlink refusal names instance.local.env' \
		output_has "refusing symlink config file: $host_root/etc/aegis-forgejo/instance.local.env"

	rm -f -- "$host_root/etc/aegis-forgejo/instance.local.env"
	write_instance_env "BACKUP_DIR=$host/backup"
	chmod 666 "$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
	expect_status 1 'loader refuses mode 666 instance.local.env' load_instance
	expect 'mode 666 refusal reports invalid permissions' \
		output_has "invalid permissions or owner on $host_root/etc/aegis-forgejo/instance.local.env"
	chmod 600 "$host_root/etc/aegis-forgejo/instance.local.env" || exit 1
	expect_status 1 'loader refuses mode 600 instance.local.env' load_instance

	write_instance_env "BACKUP_DIR=$host/backup"
	real_stat=$(command -v stat)
	{
		printf '#!/bin/sh\nreal_stat="%s"\ntarget_local="%s"\n' \
			"$real_stat" "$host_root/etc/aegis-forgejo/instance.local.env"
		cat <<'EOF'
for arg in "$@"; do
	[ "$arg" != "$target_local" ] || exit 1
done
exec "$real_stat" "$@"
EOF
	} >"$host_bin/stat" || exit 1
	chmod +x "$host_bin/stat" || exit 1
	expect_status 1 'loader fails when stat fails on instance.local.env' \
		load_instance
	rm -f -- "$host_bin/stat"
	expect 'stat failure reports cannot stat instance.local.env' \
		output_has "cannot stat $host_root/etc/aegis-forgejo/instance.local.env"

	weird_root="$scratch/root};printf INJECTED;#"
	mkdir -p "$weird_root/usr/local/share/aegis-forgejo" \
		"$weird_root/etc/aegis-forgejo" || exit 1
	cp "$forgejo_resources/instance.env.example" \
		"$weird_root/usr/local/share/aegis-forgejo/instance.env.example" || exit 1
	cp "$forgejo_resources/instance.env.example" \
		"$weird_root/etc/aegis-forgejo/instance.env" || exit 1
	chmod 644 "$weird_root/etc/aegis-forgejo/instance.env" || exit 1
	expect_status 0 'loader does not evaluate shell syntax in AEGIS_FORGEJO_TEST_ROOT' \
		env "PATH=$host_bin:$PATH" "AEGIS_FORGEJO_TEST_ROOT=$weird_root" \
		sh "$scratch/load-instance.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" --core
	expect 'metacharacters in AEGIS_FORGEJO_TEST_ROOT execute nothing' \
		output_lacks INJECTED
}

test_instance_file
test_defaults
test_example_defines_all_keys
test_invalid_values
finish_tests
