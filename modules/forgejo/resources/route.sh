#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

route_name=forgejo
route_bin=$aegis_forgejo_route_bin

remove_route() {
	[ ! -x "$route_bin" ] || "$route_bin" remove "$route_name"
}

print_current_target() {
	[ -x "$route_bin" ] || return 0
	listed_routes=$("$route_bin" list) || return 1
	printf '%s\n' "$listed_routes" | sed -n "s/^$route_name  *//p"
}

require_target() {
	current_target=$(print_current_target) ||
		aegis_forgejo_fail "cannot list the routes with $route_bin"
	[ "$current_target" = "$1" ] ||
		aegis_forgejo_fail "route $route_name: expected ${1:-none}, found ${current_target:-none} (run aegis-forgejo configure)"
}

route_mode=${1:-}
case $route_mode in
	--remove)
		remove_route
		exit
		;;
	'' | --check) ;;
	*)
		printf 'Usage: route.sh [--check|--remove]\n' >&2
		exit 2
		;;
esac

aegis_forgejo_load_core_instance || exit 1
if ! aegis_forgejo_instance_uses_https; then
	if [ "$route_mode" = --check ]; then
		require_target ''
	else
		remove_route
	fi
	exit
fi

[ -x "$route_bin" ] ||
	aegis_forgejo_fail "missing $route_bin: install the traefik module"
route_host=$(aegis_forgejo_instance_host)
route_port=$(aegis_forgejo_instance_value HTTP_PORT)
if [ "$route_mode" = --check ]; then
	require_target "https://$route_host -> 127.0.0.1:$route_port"
	exec "$route_bin" check "$route_name"
fi
exec "$route_bin" set "$route_name" "$route_port" "$route_host"
