#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

case ${1:-} in
	'' | --check) ;;
	*)
		printf 'Usage: render-app-ini.sh [--check]\n' >&2
		exit 2
		;;
esac

[ -r "$aegis_forgejo_template_file" ] ||
	aegis_forgejo_fail "missing $aegis_forgejo_template_file"
aegis_forgejo_load_core_instance || exit 1

instance_url=$(aegis_forgejo_instance_value INSTANCE_URL)
host_name=$(aegis_forgejo_instance_host)
http_port=$(aegis_forgejo_instance_value HTTP_PORT)

rendered=$(
	AEGIS_FORGEJO_RENDER_INSTANCE_URL=$instance_url \
		AEGIS_FORGEJO_RENDER_HOST_NAME=$host_name \
		AEGIS_FORGEJO_RENDER_HTTP_PORT=$http_port \
		AEGIS_FORGEJO_RENDER_RUN_USER=$aegis_forgejo_service_user \
		AEGIS_FORGEJO_RENDER_WORK_PATH=$aegis_forgejo_work_dir \
		AEGIS_FORGEJO_RENDER_SECRETS_DIR=$aegis_forgejo_secrets_dir \
		AEGIS_FORGEJO_RENDER_LOG_PATH=$aegis_forgejo_log_dir \
		awk '{
			rest = $0
			line = ""
			while (match(rest, /@[A-Z_]+@/)) {
				name = "AEGIS_FORGEJO_RENDER_" substr(rest, RSTART + 1, RLENGTH - 2)
				if (!(name in ENVIRON)) {
					print "aegis-forgejo: undefined placeholder " \
						substr(rest, RSTART, RLENGTH) > "/dev/stderr"
					exit 1
				}
				line = line substr(rest, 1, RSTART - 1) ENVIRON[name]
				rest = substr(rest, RSTART + RLENGTH)
			}
			print line rest
		}' "$aegis_forgejo_template_file"
) || aegis_forgejo_fail "cannot render $aegis_forgejo_template_file"

if printf '%s\n' "$rendered" | cmp -s - "$aegis_forgejo_app_ini"; then
	exit 0
fi
[ "${1:-}" != --check ] ||
	aegis_forgejo_fail "$aegis_forgejo_app_ini does not match rendered template"

aegis_forgejo_write_file "$aegis_forgejo_app_ini" 660 \
	"$aegis_forgejo_config_owner" <<EOF || exit 1
$rendered
EOF
printf 'Wrote %s\n' "$aegis_forgejo_app_ini"
