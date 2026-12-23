#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -u
umask 022

resources_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd) || exit 1
# shellcheck source=library.sh
. "$resources_dir/library.sh"

domain=$(cat -- "$resources_dir/domain") || exit 1

list_files() {
	cat <<'FILES'
644 traefik.yml.in /etc/traefik/traefik.yml
644 base.yml.in /etc/traefik/routes/_base.yml
644 credential.conf /etc/systemd/system/traefik.service.d/50-aegis-dns-token.conf
644 hooks/90-aegis-traefik-restart.hook /etc/pacman.d/hooks/90-aegis-traefik-restart.hook
755 aegis-route /usr/local/bin/aegis-route
FILES
}

render() {
	sed "s/@DOMAIN@/$domain/g" "$resources_dir/$1"
}

check_file() {
	if render "$2" | cmp -s - "$3" &&
		[ "$(stat -c '%u %a' -- "$3")" = "$(id -u) $1" ]; then
		return 0
	fi
	printf 'Differs from the module: %s\n' "$3" >&2
	return 1
}

install_file() {
	if ! mkdir -p -- "${3%/*}" || ! render "$2" >"$3.new" ||
		! chmod "$1" "$3.new" || ! mv -f -- "$3.new" "$3"; then
		fail "cannot install $3"
	fi
}

remove_file() {
	rm -f -- "$3" "$3.new"
}

each_file() {
	list_files | while read -r mode source target; do
		"$1" "$mode" "$source" "$root_dir$target" || exit 1
	done
}

case ${1:-} in
	check) each_file check_file ;;
	install) each_file install_file ;;
	remove) each_file remove_file ;;
	*)
		printf 'Usage: files.sh check|install|remove\n' >&2
		exit 2
		;;
esac
