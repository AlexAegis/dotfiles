#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

real_date=$(command -v date) || exit 1

make_healthy_host() {
	make_host "$1"
	set_stub service-active-status 0
	write_instance_env "BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	run_job write-stamp.sh backup >/dev/null || exit 1
	run_job write-stamp.sh mirror-sync >/dev/null || exit 1
	: >"$host_log"
}

notify_count() {
	grep -c '^notify-send ' "$host_log" || true
}

test_healthy_host_passes_quietly() {
	make_healthy_host healthy
	expect_status 0 'aegis-forgejo-health passes when service and stamp are healthy' \
		aegis_forgejo_health
	expect_status 0 'aegis-forgejo-health --notify passes when healthy' \
		aegis_forgejo_health --notify
	expect 'healthy check sends no notification' test "$(notify_count)" -eq 0
	expect_status 2 'aegis-forgejo-health rejects unknown option' \
		aegis_forgejo_health --verbose
	expect 'usage error sends no notification' test "$(notify_count)" -eq 0
}

test_health_failures_and_notifications() {
	make_healthy_host missing-stamp
	rm -f -- "$host_root/var/lib/aegis-forgejo/backup.ok"
	expect_status 1 'health check fails on missing backup stamp' \
		aegis_forgejo_health
	expect 'health check without --notify sends no notification' test \
		"$(notify_count)" -eq 0
	expect_status 1 'health check --notify fails on missing backup stamp' \
		aegis_forgejo_health --notify
	expect 'missing stamp with --notify sends one notification' test \
		"$(notify_count)" -eq 1
	expect 'missing stamp reports stamp backup missing' \
		output_has 'stamp backup missing'

	make_healthy_host missing-mirror-stamp
	rm -f -- "$host_root/var/lib/aegis-forgejo/mirror-sync.ok"
	expect_status 1 'health check --notify fails on missing mirror sync stamp' \
		aegis_forgejo_health --notify
	expect 'missing mirror sync stamp reports stamp mirror-sync missing' \
		output_has 'stamp mirror-sync missing'

	make_healthy_host stale-stamp
	touch -d @1000000000 "$host_root/var/lib/aegis-forgejo/backup.ok" || exit 1
	expect_status 1 'health check --notify fails on stale backup stamp' \
		aegis_forgejo_health --notify
	expect 'stale stamp with --notify sends one notification' test \
		"$(notify_count)" -eq 1
	expect 'stale stamp reports stamp backup stale' \
		output_has 'stamp backup stale'

	make_healthy_host age-boundary
	{
		printf '#!/bin/sh\nreal_date="%s"\n' "$real_date"
		cat <<'EOF'
if [ "$#" -eq 1 ] && [ "$1" = +%s ]; then
	printf '1700129600\n'
	exit 0
fi
exec "$real_date" "$@"
EOF
	} >"$host_bin/date" || exit 1
	chmod +x "$host_bin/date" || exit 1
	touch -d @1700100000 "$host_root/var/lib/aegis-forgejo/mirror-sync.ok" || exit 1
	touch -d @1700000001 "$host_root/var/lib/aegis-forgejo/backup.ok" || exit 1
	expect_status 0 'stamp aged 129599s (under 36h) is valid' \
		aegis_forgejo_health
	touch -d @1700000000 "$host_root/var/lib/aegis-forgejo/backup.ok" || exit 1
	expect_status 1 'stamp aged exactly 129600s (36h) is stale' \
		aegis_forgejo_health
	expect 'exact 36h boundary reports stamp backup stale' \
		output_has 'stamp backup stale'
	touch -d @1699999999 "$host_root/var/lib/aegis-forgejo/backup.ok" || exit 1
	expect_status 1 'stamp aged 129601s (over 36h) is stale' \
		aegis_forgejo_health
	rm -f -- "$host_bin/date"

	make_healthy_host future-stamp
	touch -d '2099-01-01 00:00:00 UTC' \
		"$host_root/var/lib/aegis-forgejo/backup.ok" || exit 1
	expect_status 1 'health check fails on future-dated stamp' \
		aegis_forgejo_health
	expect 'future-dated stamp reports future timestamp' \
		output_has 'future timestamp'

	make_healthy_host bad-mode-stamp
	chmod 600 "$host_root/var/lib/aegis-forgejo/backup.ok" || exit 1
	expect_status 1 'health check fails on mode 600 stamp' \
		aegis_forgejo_health
	expect 'bad mode stamp reports wrong mode or owner' \
		output_has 'wrong mode or owner'

	make_healthy_host missing-units
	rm -f -- "$host_root/usr/local/share/aegis-forgejo/units"
	expect_status 1 'health check fails when units file is missing' \
		aegis_forgejo_health
	expect 'missing units file reports missing unit list' \
		output_has 'missing unit list'

	make_healthy_host failing-notify
	rm -f -- "$host_root/var/lib/aegis-forgejo/backup.ok"
	set_stub notify-status 1
	expect_status 1 'health check --notify exits 1 even when notify-send fails' \
		aegis_forgejo_health --notify
	expect 'failed notify-send reports notify-send failed' \
		output_has 'notify-send failed'

	make_healthy_host inactive-service
	set_stub service-active-status 3
	expect_status 1 'health check --notify fails when forgejo.service is inactive' \
		aegis_forgejo_health --notify
	expect 'inactive service with --notify sends one notification' test \
		"$(notify_count)" -eq 1
	expect 'inactive service error names forgejo.service' \
		output_has 'forgejo.service is not active'

	make_healthy_host combined-failure
	set_stub service-active-status 3
	rm -f -- "$host_root/var/lib/aegis-forgejo/backup.ok"
	expect_status 1 'health check --notify fails on combined faults' \
		aegis_forgejo_health --notify
	expect 'combined faults send single notification' test \
		"$(notify_count)" -eq 1
}

test_health_timer_step_scripts() {
	make_empty_host missing-unit
	expect_status 1 'health-timer.sh enable fails when user units are not installed' \
		run_in_host sh "$forgejo_resources/health-timer.sh" enable
	expect 'health-timer.sh reports missing user unit' \
		output_has 'aegis-forgejo-health.service'

	make_host missing-service
	rm -f -- "$host_root/etc/systemd/user/aegis-forgejo-health.service"
	: >"$host_log"
	expect_status 1 'health-timer.sh enable fails when user service is missing' \
		run_in_host sh "$forgejo_resources/health-timer.sh" enable
	expect 'missing user service fails before any systemctl call' \
		test ! -s "$host_log"

	make_host missing-timer
	rm -f -- "$host_root/etc/systemd/user/aegis-forgejo-health.timer"
	: >"$host_log"
	expect_status 1 'health-timer.sh enable fails when user timer is missing' \
		run_in_host sh "$forgejo_resources/health-timer.sh" enable
	expect 'missing user timer names aegis-forgejo-health.timer' \
		output_has 'aegis-forgejo-health.timer'
	expect 'missing user timer fails before any systemctl call' \
		test ! -s "$host_log"

	make_host timer-steps
	: >"$host_log"
	expect_status 0 'step 4 enables and starts user health timer' \
		run_in_dir "$forgejo_module" run_in_host sh ./4.user.systemctl.sh
	expect 'step 4 reloads user systemd units' \
		logged 'systemctl --user daemon-reload'
	expect 'step 4 enables user health timer' \
		logged 'systemctl --user enable --now aegis-forgejo-health.timer'

	: >"$host_log"
	expect_status 0 'removal step r1 disables user health timer and service' \
		run_in_dir "$forgejo_module" run_in_host sh ./r1.user.systemctl.sh
	expect 'removal step r1 disables user health timer' \
		logged 'systemctl --user disable --now aegis-forgejo-health.timer'
	expect 'removal step r1 stops user health service' \
		logged 'systemctl --user stop aegis-forgejo-health.service'
	expect 'removal step r1 resets failed user health service' \
		logged 'systemctl --user reset-failed aegis-forgejo-health.service'
	expect 'removal step r1 reloads user systemd units' \
		logged 'systemctl --user daemon-reload'

	: >"$host_log"
	set_stub unit-load-state not-found
	expect_status 0 'removal step r1 skips missing user health units' \
		run_in_dir "$forgejo_module" run_in_host sh ./r1.user.systemctl.sh
	if ! grep -q 'disable --now' "$host_log" &&
		! grep -q 'systemctl --user stop ' "$host_log"; then
		pass 'missing user units skip disable and stop'
	else
		fail 'missing user units skip disable and stop'
	fi
}

test_healthy_host_passes_quietly
test_health_failures_and_notifications
test_health_timer_step_scripts
finish_tests
