# shellcheck shell=sh
# shellcheck disable=SC2034

aegis_forgejo_effective_uid=$(id -u) || exit 1
aegis_forgejo_root_dir=
aegis_forgejo_admin_user=root
aegis_forgejo_admin_group=root
aegis_forgejo_service_user=forgejo
aegis_forgejo_service_group=forgejo
aegis_forgejo_health_wait_seconds=120
aegis_forgejo_lock_wait_seconds=1800
aegis_forgejo_stamp_max_age_seconds=129600

if [ "$aegis_forgejo_effective_uid" != 0 ] &&
	[ -n "${AEGIS_FORGEJO_TEST_ROOT:-}" ]; then
	aegis_forgejo_root_dir=$AEGIS_FORGEJO_TEST_ROOT
	aegis_forgejo_admin_user=$(id -un) || exit 1
	aegis_forgejo_admin_group=$(id -gn) || exit 1
	aegis_forgejo_service_user=$aegis_forgejo_admin_user
	aegis_forgejo_service_group=$aegis_forgejo_admin_group
	aegis_forgejo_health_wait_seconds=${AEGIS_FORGEJO_TEST_HEALTH_WAIT_SECONDS:-120}
	aegis_forgejo_lock_wait_seconds=${AEGIS_FORGEJO_TEST_LOCK_WAIT_SECONDS:-1800}
	aegis_forgejo_stamp_max_age_seconds=${AEGIS_FORGEJO_TEST_STAMP_MAX_AGE_SECONDS:-129600}
fi

aegis_forgejo_admin_owner=$aegis_forgejo_admin_user:$aegis_forgejo_admin_group
aegis_forgejo_config_owner=$aegis_forgejo_admin_user:$aegis_forgejo_service_group

aegis_forgejo_libexec_dir=$aegis_forgejo_root_dir/usr/local/libexec/aegis-forgejo
aegis_forgejo_share_dir=$aegis_forgejo_root_dir/usr/local/share/aegis-forgejo
aegis_forgejo_installed_manifest=$aegis_forgejo_share_dir/manifest
aegis_forgejo_checksums_file=$aegis_forgejo_share_dir/manifest.sha256
aegis_forgejo_template_file=$aegis_forgejo_share_dir/app.ini.in
aegis_forgejo_example_file=$aegis_forgejo_share_dir/instance.env.example
aegis_forgejo_units_file=$aegis_forgejo_share_dir/units
aegis_forgejo_tmpfiles_file=$aegis_forgejo_root_dir/etc/tmpfiles.d/aegis-forgejo.conf
aegis_forgejo_user_units_dir=$aegis_forgejo_root_dir/etc/systemd/user

aegis_forgejo_instance_dir=$aegis_forgejo_root_dir/etc/aegis-forgejo
aegis_forgejo_instance_file=$aegis_forgejo_instance_dir/instance.env
aegis_forgejo_state_dir=$aegis_forgejo_root_dir/var/lib/aegis-forgejo
aegis_forgejo_lock_file=$aegis_forgejo_root_dir/run/aegis-forgejo.lock
aegis_forgejo_hosts_file=$aegis_forgejo_root_dir/etc/hosts

aegis_forgejo_binary=$aegis_forgejo_root_dir/usr/bin/forgejo
aegis_forgejo_service_unit=forgejo.service
aegis_forgejo_backup_unit=aegis-forgejo-backup.service
aegis_forgejo_health_service_unit=aegis-forgejo-health.service
aegis_forgejo_health_timer_unit=aegis-forgejo-health.timer
aegis_forgejo_config_dir=$aegis_forgejo_root_dir/etc/forgejo
aegis_forgejo_app_ini=$aegis_forgejo_config_dir/app.ini
aegis_forgejo_secrets_dir=$aegis_forgejo_config_dir/secrets
aegis_forgejo_work_dir=$aegis_forgejo_root_dir/var/lib/forgejo
aegis_forgejo_log_dir=$aegis_forgejo_root_dir/var/log/forgejo
