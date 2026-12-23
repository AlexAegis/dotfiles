# shellcheck shell=sh
# shellcheck disable=SC2034

root_dir=
if [ "$(id -u)" != 0 ]; then
	root_dir=${AEGIS_TRAEFIK_TEST_ROOT:-}
fi

service_unit=traefik.service
unit_dir=$root_dir/etc/systemd/system/$service_unit.d
routes_dir=$root_dir/etc/traefik/routes
acme_file=$root_dir/etc/traefik/acme.json
token_name=aegis-traefik-dns-token
token_file=$root_dir/etc/credstore.encrypted/$token_name

fail() {
	printf 'traefik: %s\n' "$1" >&2
	exit 1
}
