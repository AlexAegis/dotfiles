#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

app_ini_identity() {
	stat -c '%i %Y %a' "$host_root/etc/forgejo/app.ini"
}

write_expected_sample() {
	cat >"$host/expected-app.ini" <<EOF
RUN_USER = $(id -un)
WORK_PATH = $host_root/var/lib/forgejo

[server]
HTTP_ADDR = 127.0.0.1
HTTP_PORT = 3411
DOMAIN = forge.test
ROOT_URL = http://forge.test:3411/
DISABLE_SSH = true
LFS_START_SERVER = true
LFS_JWT_SECRET_URI = file:$host_root/etc/forgejo/secrets/lfs_jwt_secret

[database]
DB_TYPE = sqlite3

[security]
INSTALL_LOCK = true
SECRET_KEY_URI = file:$host_root/etc/forgejo/secrets/secret_key
INTERNAL_TOKEN_URI = file:$host_root/etc/forgejo/secrets/internal_token

[oauth2]
JWT_SECRET_URI = file:$host_root/etc/forgejo/secrets/jwt_secret

[service]
DISABLE_REGISTRATION = true
REQUIRE_SIGNIN_VIEW = true

[actions]
ENABLED = false

[cron.update_checker]
ENABLED = false

[log]
MODE = file
LEVEL = Info
ROOT_PATH = $host_root/var/log/forgejo
EOF
}

test_sample_render() {
	make_host 'sample & host|name'
	mkdir -p "$host_root/etc/forgejo" || exit 1
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411
	write_expected_sample || exit 1
	expect_status 1 'check fails before initial render' \
		run_job render-app-ini.sh --check
	expect 'check creates no app.ini' test ! -e "$host_root/etc/forgejo/app.ini"
	expect_status 0 'render-app-ini.sh succeeds' run_job render-app-ini.sh
	expect 'rendered app.ini matches expected output' cmp \
		"$host/expected-app.ini" "$host_root/etc/forgejo/app.ini"
	expect 'app.ini has mode 660' test \
		"$(stat -c %a "$host_root/etc/forgejo/app.ini")" = 660
	if grep -qxF 'LFS_START_SERVER = true' "$host_root/etc/forgejo/app.ini" &&
		! grep -qi 'migrations' "$host_root/etc/forgejo/app.ini"; then
		pass 'rendered app.ini enables LFS and omits [migrations]'
	else
		fail 'rendered app.ini enables LFS and omits [migrations]'
	fi
	expect 'render leaves no temporary files' test \
		"$(find "$host_root/etc/forgejo" -mindepth 1 | wc -l)" -eq 1
}

test_idempotent_render() {
	touch -d @1000000000 "$host_root/etc/forgejo/app.ini" || exit 1
	identity_before=$(app_ini_identity)
	expect_status 0 'repeat render succeeds' run_job render-app-ini.sh
	if cmp -s "$host/expected-app.ini" "$host_root/etc/forgejo/app.ini" &&
		[ "$(app_ini_identity)" = "$identity_before" ]; then
		pass 'repeat render preserves app.ini inode and timestamp'
	else
		fail 'repeat render preserves app.ini inode and timestamp'
	fi
	expect_status 0 'check succeeds on up-to-date app.ini' \
		run_job render-app-ini.sh --check
}

test_changed_inputs() {
	write_instance_env INSTANCE_URL=http://forge.test:3412 HTTP_PORT=3412
	expect_status 1 'check fails after instance.env changes' \
		run_job render-app-ini.sh --check
	expect 'check error reports app.ini mismatch' \
		output_has "$host_root/etc/forgejo/app.ini does not match rendered template"
	expect 'failed check leaves app.ini unchanged' cmp -s "$host/expected-app.ini" \
		"$host_root/etc/forgejo/app.ini"
	expect_status 0 'render succeeds after instance.env changes' \
		run_job render-app-ini.sh
	expect 'render updates ROOT_URL in app.ini' \
		grep -qxF 'ROOT_URL = http://forge.test:3412/' \
		"$host_root/etc/forgejo/app.ini"

	printf 'WORK_PATH = /elsewhere\n' >>"$host_root/etc/forgejo/app.ini"
	expect_status 1 'check detects extra line appended to app.ini' \
		run_job render-app-ini.sh --check
	run_job render-app-ini.sh >/dev/null || exit 1
	expect 'render overwrites extra line in app.ini' test \
		"$(grep -c '^WORK_PATH' "$host_root/etc/forgejo/app.ini")" -eq 1
}

test_render_errors() {
	rendered_before=$(cat "$host_root/etc/forgejo/app.ini")
	printf 'KEY = @UNKNOWN_VALUE@\n' \
		>>"$host_root/usr/local/share/aegis-forgejo/app.ini.in"
	expect_status 1 'render fails on undefined placeholder' \
		run_job render-app-ini.sh
	expect 'render error names undefined placeholder' \
		output_has 'undefined placeholder @UNKNOWN_VALUE@'
	rm -f -- "$host_root/usr/local/share/aegis-forgejo/app.ini.in"
	expect_status 1 'render fails when template is missing' \
		run_job render-app-ini.sh
	write_instance_env HTTP_PORT=none
	expect_status 1 'render fails on invalid instance.env' \
		run_job render-app-ini.sh
	expect 'failed render preserves existing app.ini' test \
		"$(cat "$host_root/etc/forgejo/app.ini")" = "$rendered_before"
	expect_status 2 'unknown render-app-ini.sh flag exits 2' \
		run_job render-app-ini.sh --print
}

test_sample_render
test_idempotent_render
test_changed_inputs
test_render_errors
finish_tests
