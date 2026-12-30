#!/bin/sh
set -eu

strip_slash() {
	val=$1
	while [ "$val" != / ] && [ "${val%/}" != "$val" ]; do
		val=${val%/}
	done
	printf '%s\n' "$val"
}

: "${XDG_DATA_HOME:?XDG_DATA_HOME is empty or unset}"
: "${XDG_CACHE_HOME:?XDG_CACHE_HOME is empty or unset}"
: "${XDG_BIN_HOME:?XDG_BIN_HOME is empty or unset}"

data_home=$(strip_slash "$XDG_DATA_HOME")
cache_home=$(strip_slash "$XDG_CACHE_HOME")
bin_home=$(strip_slash "$XDG_BIN_HOME")

inspect_bin_home() {
	bin_home_exists=0
	if [ -e "$bin_home" ] || [ -L "$bin_home" ]; then
		[ -d "$bin_home" ] && [ -x "$bin_home" ] || {
			printf 'cannot inspect %s\n' "$bin_home" >&2
			exit 1
		}
		bin_home_exists=1
		return 0
	fi
	cur=$bin_home
	while :; do
		case $cur in
			/) break ;;
			*/*)
				parent=${cur%/*}
				[ -n "$parent" ] || parent=/
				;;
			*) parent=. ;;
		esac
		if [ -e "$parent" ] || [ -L "$parent" ]; then
			[ -d "$parent" ] && [ -x "$parent" ] && return 0
			printf 'cannot inspect %s\n' "$bin_home" >&2
			exit 1
		fi
		[ "$parent" != . ] || break
		cur=$parent
	done
	printf 'cannot inspect %s\n' "$bin_home" >&2
	exit 1
}

link="$bin_home/model-manager-window"
target="$data_home/compute-router-tray/bin/model-manager-window"
inspect_bin_home
if [ "$bin_home_exists" -eq 1 ] && [ -L "$link" ]; then
	actual=$(readlink -- "$link")
	if [ "$actual" = "$target" ]; then
		rm -f -- "$link"
	fi
fi
rm -rf -- "$data_home/compute-router-tray" "$cache_home/compute-router-tray"
