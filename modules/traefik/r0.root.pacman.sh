#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

# shellcheck source=resources/library.sh
. ./resources/library.sh

if pacman -Q traefik >/dev/null 2>&1; then
	systemctl disable --now "$service_unit" ||
		fail "cannot stop $service_unit (nothing removed)"
	pacman -Rn --noconfirm traefik ||
		fail 'cannot remove the package (no other file removed)'
fi

rm -f -- "$token_file" "$token_file.new" "$acme_file" \
	"$root_dir/etc/traefik/traefik.yml.pacnew" "$root_dir/run/aegis-route.lock"
rm -rf -- "${routes_dir:?}"
sh ./resources/files.sh remove
for emptied_dir in "$root_dir/etc/traefik" "$unit_dir"; do
	[ ! -d "$emptied_dir" ] ||
		rmdir --ignore-fail-on-non-empty -- "$emptied_dir"
done
systemctl daemon-reload
