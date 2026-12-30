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

root="$data_home/compute-router-tray"
cache="$cache_home/compute-router-tray"
link="$bin_home/model-manager-window"
target="$root/bin/model-manager-window"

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

check_link_slot() {
	inspect_bin_home
	[ "$bin_home_exists" -eq 1 ] || return 0
	if [ -L "$link" ]; then
		actual=$(readlink -- "$link")
		[ "$actual" = "$target" ] || {
			printf 'refusing to replace symlink %s\n' "$link" >&2
			exit 1
		}
	elif [ -e "$link" ]; then
		printf 'refusing to replace non-symlink %s\n' "$link" >&2
		exit 1
	fi
}

check_bin_slots() {
	if [ -e "$root/bin" ] || [ -L "$root/bin" ]; then
		[ -d "$root/bin" ] && [ -x "$root/bin" ] || {
			printf 'cannot inspect %s\n' "$root/bin" >&2
			exit 1
		}
		for name in compute-router-tray model-manager model-manager-window; do
			if [ -d "$root/bin/$name" ]; then
				printf 'refusing to replace directory %s\n' "$root/bin/$name" >&2
				exit 1
			fi
		done
	fi
}

check_link_slot
check_bin_slots

stage=""
pub=""
backup=""
publishing=0
link_existed=0
rollback_failed=0
finished=0

restore_one() {
	[ ! -e "$pub/$1" ] && [ ! -L "$pub/$1" ] || return 0
	if [ -e "$backup/$1" ] || [ -L "$backup/$1" ]; then
		mv -fT -- "$backup/$1" "$root/bin/$1" || rollback_failed=1
	else
		rm -f -- "$root/bin/$1" || rollback_failed=1
	fi
}

finish() {
	[ "$finished" -eq 0 ] || return 0
	finished=1
	set +e
	trap '' HUP INT TERM
	if [ "$publishing" -eq 1 ]; then
		if [ "$link_existed" -eq 0 ] && [ -L "$link" ]; then
			if actual=$(readlink -- "$link") && [ "$actual" = "$target" ]; then
				rm -f -- "$link" || rollback_failed=1
			else
				rollback_failed=1
			fi
		fi
		restore_one model-manager-window
		restore_one model-manager
		restore_one compute-router-tray
	fi
	[ -z "$stage" ] || rm -rf -- "$stage" || :
	[ -z "$pub" ] || rm -rf -- "$pub" || :
	if [ -n "$backup" ]; then
		if [ "$rollback_failed" -eq 0 ]; then
			rm -rf -- "$backup" || :
		else
			printf 'rollback failed; previous binaries kept in %s\n' "$backup" >&2
		fi
	fi
}

trap finish EXIT
trap 'trap "" HUP INT TERM; finish; exit 1' HUP INT TERM

mkdir -p -- "$cache"
stage=$(mktemp -d "$cache/stage-XXXXXX")

PATH="$stage/bin:$PATH" cargo install --locked --force \
	--path ../compute-router/crates/compute_router_tray \
	--target-dir "$cache/target" \
	--root "$stage"
PATH="$stage/bin:$PATH" cargo install --locked --force \
	--path ../compute-router/crates/model_manager \
	--target-dir "$cache/target" \
	--root "$stage"
PATH="$stage/bin:$PATH" cargo install --locked --force \
	--path ../compute-router/window \
	--bin model-manager-window \
	--target-dir "$cache/window-target" \
	--root "$stage"

for name in compute-router-tray model-manager model-manager-window; do
	[ -f "$stage/bin/$name" ] && [ -x "$stage/bin/$name" ] || {
		printf 'missing built executable %s\n' "$name" >&2
		exit 1
	}
done

exec 9>"$cache/install.lock"
flock 9

check_link_slot
check_bin_slots
mkdir -p -- "$root/bin" "$bin_home"

pub=$(mktemp -d "$root/bin/.stage-XXXXXX")
backup=$(mktemp -d "$root/bin/.backup-XXXXXX")

for name in compute-router-tray model-manager model-manager-window; do
	cp -p -- "$stage/bin/$name" "$pub/$name"
	if [ -f "$root/bin/$name" ] || [ -L "$root/bin/$name" ]; then
		cp -Pp -- "$root/bin/$name" "$backup/$name"
	fi
done

link_existed=0
[ ! -L "$link" ] || link_existed=1
publishing=1
mv -fT -- "$pub/compute-router-tray" "$root/bin/compute-router-tray"
mv -fT -- "$pub/model-manager" "$root/bin/model-manager"
mv -fT -- "$pub/model-manager-window" "$root/bin/model-manager-window"
if ! [ -L "$link" ]; then
	ln -sT -- "$target" "$link"
fi
publishing=0
