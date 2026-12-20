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
	write_instance_env HOST_NAME=forge.test HTTP_PORT=3411
	write_expected_sample || exit 1
	expect_status 1 'the check fails before the first render' \
		run_job render-app-ini.sh --check
	expect 'the check writes no app.ini' test ! -e "$host_root/etc/forgejo/app.ini"
	expect_status 0 'the render passes for the sample' run_job render-app-ini.sh
	expect 'the render equals the expected file of the sample' cmp \
		"$host/expected-app.ini" "$host_root/etc/forgejo/app.ini"
	expect 'app.ini has the mode 660' test \
		"$(stat -c %a "$host_root/etc/forgejo/app.ini")" = 660
	if grep -qxF 'LFS_START_SERVER = true' "$host_root/etc/forgejo/app.ini" &&
		! grep -qi 'migrations' "$host_root/etc/forgejo/app.ini"; then
		pass 'the render starts the LFS server and has no [migrations] key'
	else
		fail 'the render starts the LFS server and has no [migrations] key'
	fi
	expect 'the render leaves no temporary file' test \
		"$(find "$host_root/etc/forgejo" -mindepth 1 | wc -l)" -eq 1
}

test_second_render_keeps_the_file() {
	touch -d @1000000000 "$host_root/etc/forgejo/app.ini" || exit 1
	identity_before=$(app_ini_identity)
	expect_status 0 'a second render passes' run_job render-app-ini.sh
	if cmp -s "$host/expected-app.ini" "$host_root/etc/forgejo/app.ini" &&
		[ "$(app_ini_identity)" = "$identity_before" ]; then
		pass 'a second render writes the same content and keeps the file time'
	else
		fail 'a second render writes the same content and keeps the file time'
	fi
	expect_status 0 'the check passes for a rendered app.ini' \
		run_job render-app-ini.sh --check
}

test_changed_inputs() {
	write_instance_env HOST_NAME=forge.test HTTP_PORT=3412
	expect_status 1 'the check fails after a changed instance value' \
		run_job render-app-ini.sh --check
	expect 'the failed check keeps app.ini' cmp -s "$host/expected-app.ini" \
		"$host_root/etc/forgejo/app.ini"
	expect_status 0 'the render passes after a changed instance value' \
		run_job render-app-ini.sh
	expect 'the render replaces app.ini after a changed instance value' \
		grep -qxF 'ROOT_URL = http://forge.test:3412/' \
		"$host_root/etc/forgejo/app.ini"

	printf 'WORK_PATH = /elsewhere\n' >>"$host_root/etc/forgejo/app.ini"
	expect_status 1 'the check fails for a line that the server added' \
		run_job render-app-ini.sh --check
	run_job render-app-ini.sh >/dev/null || exit 1
	expect 'the render removes a line that the server added' test \
		"$(grep -c '^WORK_PATH' "$host_root/etc/forgejo/app.ini")" -eq 1
}

test_render_refusals() {
	rendered_before=$(cat "$host_root/etc/forgejo/app.ini")
	printf 'KEY = @UNKNOWN_VALUE@\n' \
		>>"$host_root/usr/local/share/aegis-forgejo/app.ini.in"
	expect_status 1 'the render fails for a placeholder without a value' \
		run_job render-app-ini.sh
	expect 'the render names the placeholder without a value' \
		output_has UNKNOWN_VALUE
	rm -f -- "$host_root/usr/local/share/aegis-forgejo/app.ini.in"
	expect_status 1 'the render fails without the template' \
		run_job render-app-ini.sh
	write_instance_env HTTP_PORT=none
	expect_status 1 'the render fails for an invalid instance value' \
		run_job render-app-ini.sh
	expect 'a failed render keeps app.ini' test \
		"$(cat "$host_root/etc/forgejo/app.ini")" = "$rendered_before"
	expect_status 2 'an unknown option of the render is a usage error' \
		run_job render-app-ini.sh --print
}

test_sample_render
test_second_render_keeps_the_file
test_changed_inputs
test_render_refusals
finish_tests
