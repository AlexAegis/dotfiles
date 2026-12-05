#!/bin/sh
set -eu

jit_dev=${AEGIS_JIT_DEV:-/dev/disk/by-label/AEGISJIT}
jit_mnt=${AEGIS_JIT_MNT:-/run/aegis-jit}
runner_dir=${AEGIS_RUNNER_DIR:-/opt/actions-runner}
runner_user=${AEGIS_RUNNER_USER:-runner}
mounted=0

cleanup() {
	trap '' HUP INT TERM
	if [ "$mounted" -eq 1 ]; then
		umount "$jit_mnt" 2>/dev/null || true
	fi
}

trap cleanup EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

root_dev=$(findmnt -no SOURCE /)
root_pk=$(lsblk -no PKNAME "$root_dev")
root_part=$(lsblk -no PARTN "$root_dev")
[ -n "$root_dev" ] && [ -n "$root_pk" ] && [ -n "$root_part" ] || exit 1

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
	SHELL=/bin/bash \
	PATH="/home/$runner_user/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
	sh -c 'cd "$1" && exec ./run.sh --jitconfig "$2"' _ "$runner_dir" "$jit"
