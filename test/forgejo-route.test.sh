#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

route_calls() {
	grep '^aegis-route ' "$host_log" || true
}

make_route_host() {
	make_host "$1"
	route_bin=$host_root/usr/local/bin/aegis-route
	write_instance_env INSTANCE_URL=https://forge.test HTTP_PORT=3411 \
		BACKUP_DIR=
}

test_configure_sets_route() {
	make_route_host set
	expect_status 0 'configure succeeds with an https address' \
		aegis_forgejo configure
	expect 'configure sets the route to the local port' test \
		"$(route_calls)" = 'aegis-route set forgejo 3411 forge.test'
	expect 'app.ini has the https address without the local port' grep -qxF \
		'ROOT_URL = https://forge.test/' "$host_root/etc/forgejo/app.ini"
	expect 'app.ini keeps the local port' grep -qxF 'HTTP_PORT = 3411' \
		"$host_root/etc/forgejo/app.ini"
	expect 'app.ini has the host name as the domain' grep -qxF \
		'DOMAIN = forge.test' "$host_root/etc/forgejo/app.ini"

	expect_status 0 'the check passes for the route of the settings' \
		run_job route.sh --check
	write_instance_env INSTANCE_URL=https://forge.test HTTP_PORT=3412 \
		BACKUP_DIR=
	expect_status 1 'the check fails for a route to another port' \
		run_job route.sh --check
	write_instance_env INSTANCE_URL=https://other.test HTTP_PORT=3411 \
		BACKUP_DIR=
	expect_status 1 'the check fails for a route of another host' \
		run_job route.sh --check
	expect 'the check names both hosts' output_has \
		'expected https://other.test -> 127.0.0.1:3411, found https://forge.test -> 127.0.0.1:3411'
	: >"$host_log"
	expect_status 0 'configure succeeds after a rename' aegis_forgejo configure
	expect 'a rename replaces the route of the same name' test \
		"$(route_calls)" = 'aegis-route set forgejo 3411 other.test'
	expect 'a rename leaves one hosts entry' test \
		"$(grep '# aegis-forgejo$' "$host_root/etc/hosts")" = \
		'127.0.0.1 other.test # aegis-forgejo'

	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		BACKUP_DIR=
	expect_status 1 'the check fails for a route next to an http address' \
		run_job route.sh --check
	expect 'the check names the unexpected route' output_has \
		'expected none, found https://other.test -> 127.0.0.1:3411'
	: >"$host_log"
	expect_status 0 'configure succeeds with an http address' \
		aegis_forgejo configure
	expect 'an http address removes the route' test "$(route_calls)" = \
		'aegis-route remove forgejo'
	expect 'app.ini has the http address' grep -qxF \
		'ROOT_URL = http://forge.test:3411/' "$host_root/etc/forgejo/app.ini"
	expect_status 0 'the check passes without a route for an http address' \
		run_job route.sh --check
	set_stub routes 'forgejo-docs     https://docs.test -> 127.0.0.1:5000'
	expect_status 0 'the check ignores a route with a longer name' \
		run_job route.sh --check
}

test_failed_route() {
	make_route_host failed-route
	set_stub route-set-status 1
	expect_status 1 'configure fails when the route fails' \
		aegis_forgejo configure
	expect_status 0 'the configuration is complete without the route' \
		aegis_forgejo configure --check
	set_stub service-active-status 0
	expect_status 0 'the service starts without the route' aegis_forgejo service

	make_route_host missing-traefik
	rm -f -- "$route_bin"
	expect_status 1 'configure fails for https without aegis-route' \
		aegis_forgejo configure
	expect 'configure names the missing module' output_has \
		"missing $route_bin: install the traefik module"
	expect_status 0 'the steps before the route are complete' \
		run_job hosts-line.sh --check
	expect_status 1 'the check fails for https without aegis-route' \
		run_job route.sh --check
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		BACKUP_DIR=
	expect_status 0 'configure succeeds for http without aegis-route' \
		aegis_forgejo configure
	expect_status 0 'the check passes for http without aegis-route' \
		run_job route.sh --check
	make_route_host failed-list
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		BACKUP_DIR=
	set_stub route-list-status 1
	expect_status 1 'the check fails when aegis-route cannot list' \
		run_job route.sh --check
	expect 'the check names the failed list' output_has \
		"cannot list the routes with $route_bin"
	expect_status 2 'route.sh rejects an unknown option' \
		run_job route.sh --wait
}

test_restore_skips_route() {
	make_route_host restore
	write_instance_env INSTANCE_URL=https://forge.test HTTP_PORT=3411 \
		"BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	mkdir -p "$host_root/var/lib/forgejo/data" || exit 1
	run_job backup.sh >/dev/null || exit 1
	archive=$(find "$host/backup" -name 'forgejo-*.tar.zst')
	write_instance_env INSTANCE_URL=https://other.test HTTP_PORT=3411 \
		"BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	: >"$host_log"
	expect_status 0 'restore succeeds with an https address' \
		aegis_forgejo restore "$archive"
	expect 'restore does not touch the route' test -z "$(route_calls)"
	expect_status 1 'the check fails for the route from before the restore' \
		run_job route.sh --check
	expect_status 0 'configure succeeds after the restore' \
		aegis_forgejo configure
	expect_status 0 'the check passes after configure' \
		run_job route.sh --check

	rm -f -- "$route_bin"
	rm -rf -- "$host_root/var/lib/forgejo" "$host_root/etc/forgejo"
	expect_status 0 'restore succeeds without aegis-route' \
		aegis_forgejo restore "$archive"
	expect 'restore starts Forgejo without aegis-route' logged \
		'systemctl start forgejo.service'
}

test_installed_command() {
	make_route_host installed-command
	rm -f -- "$route_bin" "$host_bin/curl"
	AEGIS_TRAEFIK_TEST_ROOT=$host_root
	AEGIS_TRAEFIK_TEST_PORT=1
	export AEGIS_TRAEFIK_TEST_ROOT AEGIS_TRAEFIK_TEST_PORT
	run_in_dir "$repo_root/modules/traefik" run_in_host sh ./1.root.sh ||
		exit 1
	real_host=code.$(cat "$repo_root/modules/traefik/resources/domain")
	write_instance_env "INSTANCE_URL=https://$real_host" HTTP_PORT=3411 \
		BACKUP_DIR=
	expect_status 0 'configure succeeds with the installed aegis-route' \
		aegis_forgejo configure
	expect_status 1 'the check fails without a running Traefik' \
		run_job route.sh --check
	expect 'the check finds the route and asks Traefik' output_has \
		'nothing listens on 127.0.0.1:1'
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		BACKUP_DIR=
	expect_status 1 'the check finds a route next to an http address' \
		run_job route.sh --check
	expect 'the check names the route that is left' output_has \
		"expected none, found https://$real_host -> 127.0.0.1:3411"
	expect_status 0 'configure removes the route' aegis_forgejo configure
	expect_status 0 'the check finds no route after the removal' \
		run_job route.sh --check
	rm -rf -- "$host_root/etc/traefik"
	expect_status 0 'the removal succeeds without the folder of the routes' \
		run_in_host sh "$forgejo_resources/remove.sh"
	unset AEGIS_TRAEFIK_TEST_ROOT AEGIS_TRAEFIK_TEST_PORT
}

test_removal() {
	make_route_host removal
	aegis_forgejo configure >/dev/null || exit 1
	write_instance_env HTTP_PORT=none
	: >"$host_log"
	expect_status 0 'the removal succeeds with invalid settings' \
		run_in_host sh "$forgejo_resources/remove.sh"
	expect 'the removal removes the route' test "$(route_calls)" = \
		'aegis-route remove forgejo'

	make_route_host removal-without-traefik
	aegis_forgejo configure >/dev/null || exit 1
	rm -f -- "$route_bin"
	expect_status 0 'the removal succeeds without aegis-route' \
		run_in_host sh "$forgejo_resources/remove.sh"
}

make_checked_host() {
	make_route_host "$1"
	set_stub service-active-status 0
	aegis_forgejo configure >/dev/null || exit 1
	run_job write-stamp.sh backup >/dev/null || exit 1
	run_job write-stamp.sh mirror-sync >/dev/null || exit 1
	: >"$host_log"
}

test_health_checks_route() {
	make_checked_host health
	expect_status 0 'the health check passes with a working route' \
		aegis_forgejo_health --notify
	expect 'the health check checks the route' logged \
		'aegis-route check forgejo'

	set_stub route-check-status 1
	set_stub route-fault 'aegis-route: no answer from 127.0.0.1:3411'
	expect_status 1 'the health check fails with a broken route' \
		aegis_forgejo_health --notify
	expect 'the alert has the fault of the route' logged \
		'notify-send --urgency=critical --app-name=aegis-forgejo Forgejo health check failed aegis-route: no answer from 127.0.0.1:3411'
	aegis_forgejo status >"$command_output" 2>/dev/null
	expect 'status reports the broken route' output_has \
		'invalid: route forgejo'

	write_instance_env HOST_NAME=forge.test
	: >"$host_log"
	expect_status 1 'the health check fails with invalid settings' \
		aegis_forgejo_health --notify
	expect 'the alert names the invalid setting' grep -qF \
		'instance.local.env:1: unknown key HOST_NAME' "$host_log"
	aegis_forgejo status >"$command_output" 2>/dev/null
	expect 'status does not know the route with invalid settings' output_has \
		'unknown: route forgejo'
}

test_configure_sets_route
test_failed_route
test_restore_skips_route
test_installed_command
test_removal
test_health_checks_route
finish_tests
