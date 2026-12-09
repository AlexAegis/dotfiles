#!/bin/sh
set -eu

jit_dev=${AEGIS_JIT_DEV:-/dev/disk/by-label/AEGISJIT}
jit_mnt=${AEGIS_JIT_MNT:-/run/aegis-jit}
runner_dir=${AEGIS_RUNNER_DIR:-/opt/actions-runner}
runner_user=${AEGIS_RUNNER_USER:-runner}
sys_block=${AEGIS_SYS_BLOCK:-/sys/class/block}
mounted=0

cleanup() {
	trap '' HUP INT TERM
	if [ "$mounted" -eq 1 ]; then
		umount "$jit_mnt" 2>/dev/null || true
	fi
}

trap cleanup EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

root_dev=$(findmnt -no SOURCE / | sed -n '$p' | tr -d '[:space:]')
root_dev=${root_dev%%\[*}
if [ -L "$root_dev" ]; then
	root_dev=$(readlink -f "$root_dev" 2>/dev/null || true)
fi
case "$root_dev" in
	'' | [!/]*)
		printf 'aegis-runner-guest: failed to find root block device (dev=%s)\n' \
			"$root_dev" >&2
		exit 1
		;;
esac

root_pk=$(lsblk -dnro PKNAME "$root_dev" | sed -n 1p | tr -d '[:space:]')
root_part=$(lsblk -dnro PARTN "$root_dev" 2>/dev/null | sed -n 1p | tr -d '[:space:]')
case "$root_part" in
	'' | *[!0-9]* | 0*)
		dev_name=${root_dev##*/}
		if [ -n "$dev_name" ] && [ -r "$sys_block/$dev_name/partition" ]; then
			root_part=$(tr -d '[:space:]' <"$sys_block/$dev_name/partition")
		fi
		;;
esac

case "$root_pk" in
	'' | .* | */*)
		printf 'aegis-runner-guest: invalid root parent device (dev=%s pk=%s part=%s)\n' \
			"$root_dev" "$root_pk" "$root_part" >&2
		exit 1
		;;
esac
case "$root_part" in
	'' | *[!0-9]* | 0*)
		printf 'aegis-runner-guest: invalid root partition number (dev=%s pk=%s part=%s)\n' \
			"$root_dev" "$root_pk" "$root_part" >&2
		exit 1
		;;
esac

gp_rc=0
growpart "/dev/$root_pk" "$root_part" || gp_rc=$?
if [ "$gp_rc" -eq 0 ]; then
	resize2fs "$root_dev"
elif [ "$gp_rc" -ne 1 ]; then
	exit "$gp_rc"
fi

[ -e "$jit_dev" ] || exit 1
mkdir -p "$jit_mnt"
mount -o ro "$jit_dev" "$jit_mnt"
mounted=1

[ -r "$jit_mnt/jitconfig" ] || exit 1
jit=$(tr -d '\r\n' <"$jit_mnt/jitconfig")
[ -n "$jit" ] || exit 1

umount "$jit_mnt"
mounted=0

# shellcheck disable=SC2016
exec runuser -u "$runner_user" -- env -i \
	HOME="/home/$runner_user" \
	USER="$runner_user" \
	LOGNAME="$runner_user" \
	LANG=C.UTF-8 \
	DEBIAN_FRONTEND=noninteractive \
	SHELL=/bin/bash \
	PATH="/home/$runner_user/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
	sh -c 'cd "$1" && exec ./run.sh --jitconfig "$2"' _ "$runner_dir" "$jit"
