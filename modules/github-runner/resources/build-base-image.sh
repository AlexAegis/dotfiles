#!/bin/sh
set -eu

force=0
while [ "$#" -gt 0 ]; do
	case "$1" in
		--force)
			force=1
			shift
			;;
		*)
			printf 'usage: %s [--force]\n' "$0" >&2
			exit 2
			;;
	esac
done

base_image=${AEGIS_RUNNER_BASE_IMAGE:-/var/lib/aegis-runner/images/base.qcow2}
base_dir=$(dirname "$base_image")
state_dir=${AEGIS_RUNNER_STATE_DIR:-/var/lib/aegis-runner}
libexec_dir=${AEGIS_RUNNER_LIBEXEC_DIR:-/usr/local/libexec/aegis-runner}
meminfo=${AEGIS_RUNNER_MEMINFO:-/proc/meminfo}
systemctl_bin=${AEGIS_RUNNER_SYSTEMCTL:-/usr/bin/systemctl}
curl_bin=${AEGIS_RUNNER_CURL:-/usr/bin/curl}
ovmf_code=${AEGIS_RUNNER_OVMF_CODE:-/usr/share/edk2/x64/OVMF_CODE.4m.fd}
ovmf_vars=${AEGIS_RUNNER_OVMF_VARS:-/usr/share/edk2/x64/OVMF_VARS.4m.fd}
min_mem_kib=${AEGIS_RUNNER_MIN_MEM_KIB:-6291456}
min_disk_kib=${AEGIS_RUNNER_MIN_DISK_KIB:-20971520}
max_age_secs=${AEGIS_RUNNER_MAX_AGE_SECS:-2160000}

is_sha256() {
	case "$1" in
		*[!0-9a-fA-F]* | '') return 1 ;;
	esac
	[ "${#1}" -eq 64 ]
}

curl_meta() {
	"$curl_bin" -fsSL --connect-timeout 30 --max-time 60 "$@"
}

curl_payload() {
	"$curl_bin" -fsSL --connect-timeout 30 --speed-limit 10240 --speed-time 60 "$@"
}

stop_pid() {
	pid="$1"
	[ -n "$pid" ] || return 0
	if ! kill -0 "$pid" 2>/dev/null; then
		wait "$pid" 2>/dev/null || true
		return 0
	fi
	kill "$pid" 2>/dev/null || true
	stop_tries=0
	while kill -0 "$pid" 2>/dev/null; do
		stop_tries=$((stop_tries + 1))
		if [ "$stop_tries" -ge 50 ]; then
			kill -9 "$pid" 2>/dev/null || true
			break
		fi
		sleep 0.1
	done
	wait "$pid" 2>/dev/null || true
}

stop_pgrp() {
	pid="$1"
	[ -n "$pid" ] || return 0
	kill -s TERM -- "-$pid" 2>/dev/null || kill "$pid" 2>/dev/null || true
	stop_tries=0
	while kill -0 "$pid" 2>/dev/null || kill -s 0 -- "-$pid" 2>/dev/null; do
		stop_tries=$((stop_tries + 1))
		if [ "$stop_tries" -ge 50 ]; then
			kill -s KILL -- "-$pid" 2>/dev/null || true
			kill -9 "$pid" 2>/dev/null || true
			break
		fi
		sleep 0.1
	done
	wait "$pid" 2>/dev/null || true
}

mkdir -p "$state_dir"
exec 9>"$state_dir/.build.lock"
if ! flock -n 9; then
	printf 'build-base-image: another build is already running\n' >&2
	exit 1
fi

for stale in "$state_dir"/.build-stage.*; do
	[ -e "$stale" ] || continue
	rm -rf -- "$stale"
done
rm -f -- "$base_dir/.base.qcow2.tmp"

if [ "$force" -eq 0 ] && [ -f "$base_image" ]; then
	now=$(date +%s)
	mtime=$(stat -c %Y "$base_image")
	age=$((now - mtime))
	if [ "$age" -lt "$max_age_secs" ]; then
		printf 'build-base-image: base image is under 25 days old; skipping\n'
		exit 0
	fi
fi

active_vms=$("$systemctl_bin" list-units --type=service \
	--state=activating,active,deactivating --no-legend --no-pager \
	'aegis-runner-vm@*.service')
if [ -n "$active_vms" ]; then
	printf 'build-base-image: active VM slots detected; deferring refresh\n'
	exit 0
fi

mem_avail=$(awk '/^MemAvailable:/ { print $2; exit }' "$meminfo")
if [ -z "$mem_avail" ] || [ "$mem_avail" -lt "$min_mem_kib" ]; then
	printf 'build-base-image: MemAvailable (%s KiB) below required %s KiB\n' \
		"${mem_avail:-0}" "$min_mem_kib" >&2
	exit 1
fi

df_out=$(df -Pk "$state_dir")
disk_avail=$(printf '%s\n' "$df_out" | awk 'NR == 2 { print $4 }')
if [ -z "$disk_avail" ] || [ "$disk_avail" -lt "$min_disk_kib" ]; then
	printf 'build-base-image: free disk (%s KiB) below required %s KiB\n' \
		"${disk_avail:-0}" "$min_disk_kib" >&2
	exit 1
fi

tmpdir=$(mktemp -d "$state_dir/.build-stage.XXXXXX")
tmp_base="$base_dir/.base.qcow2.tmp"
passt_pid=
qemu_pid=

cleanup() {
	trap '' HUP INT TERM
	stop_pgrp "$qemu_pid"
	stop_pid "$passt_pid"
	rm -f -- "$tmp_base"
	rm -rf -- "${tmpdir:?}"
}

trap cleanup EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

ubuntu_base_url='https://cloud-images.ubuntu.com/releases/26.04/release'
ubuntu_img='ubuntu-26.04-server-cloudimg-amd64.img'
curl_meta "$ubuntu_base_url/SHA256SUMS" -o "$tmpdir/ubuntu.SHA256SUMS"
ubuntu_sha=$(awk -v name="$ubuntu_img" '$2 == name || $2 == "*" name { print $1; exit }' "$tmpdir/ubuntu.SHA256SUMS")
is_sha256 "$ubuntu_sha" || {
	printf 'build-base-image: invalid or missing Ubuntu image checksum in SHA256SUMS\n' >&2
	exit 1
}
curl_payload "$ubuntu_base_url/$ubuntu_img" -o "$tmpdir/$ubuntu_img"
printf '%s  %s\n' "$ubuntu_sha" "$tmpdir/$ubuntu_img" | sha256sum -c -

runner_json="$tmpdir/runner-release.json"
curl_meta -H 'Accept: application/vnd.github+json' \
	'https://api.github.com/repos/actions/runner/releases/latest' -o "$runner_json"
runner_url=$(jq -r '.assets[] | select(.name | test("^actions-runner-linux-x64-[0-9.]+\\.tar\\.gz$")) | .browser_download_url // ""' "$runner_json" | head -n 1)
runner_digest=$(jq -r '.assets[] | select(.name | test("^actions-runner-linux-x64-[0-9.]+\\.tar\\.gz$")) | .digest // ""' "$runner_json" | head -n 1)
case "$runner_digest" in
	sha256:*)
		runner_sha=${runner_digest#sha256:}
		;;
	*)
		printf 'build-base-image: missing sha256 digest in actions/runner release metadata\n' >&2
		exit 1
		;;
esac
case "$runner_url" in
	https://*) ;;
	*)
		printf 'build-base-image: invalid actions/runner download URL\n' >&2
		exit 1
		;;
esac
if ! is_sha256 "$runner_sha"; then
	printf 'build-base-image: invalid actions/runner checksum\n' >&2
	exit 1
fi
curl_payload "$runner_url" -o "$tmpdir/actions-runner.tar.gz"
printf '%s  %s\n' "$runner_sha" "$tmpdir/actions-runner.tar.gz" | sha256sum -c -

rustup_url='https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init'
curl_meta "$rustup_url.sha256" -o "$tmpdir/rustup-init.sha256"
rustup_sha=$(awk '{ print $1; exit }' "$tmpdir/rustup-init.sha256")
is_sha256 "$rustup_sha" || {
	printf 'build-base-image: invalid rustup-init checksum\n' >&2
	exit 1
}
curl_payload "$rustup_url" -o "$tmpdir/rustup-init"
printf '%s  %s\n' "$rustup_sha" "$tmpdir/rustup-init" | sha256sum -c -

cp -- "$tmpdir/$ubuntu_img" "$tmpdir/staging.qcow2"
qemu-img resize "$tmpdir/staging.qcow2" 40G

cidata_dir="$tmpdir/cidata"
mkdir -p "$cidata_dir"
cat <<'EOF' >"$cidata_dir/meta-data"
instance-id: aegis-runner-base-build
local-hostname: aegis-runner-base
EOF
cat <<'EOF' >"$cidata_dir/user-data"
#cloud-config
runcmd:
  - [mkdir, -p, /run/cidata]
  - [mount, -o, ro, LABEL=cidata, /run/cidata]
  - [/bin/sh, /run/cidata/provision-guest.sh, /run/cidata]
power_state:
  mode: poweroff
  condition: true
EOF
cp -- "$libexec_dir/provision-guest.sh" "$cidata_dir/provision-guest.sh"
cp -- "$libexec_dir/aegis-runner-guest.sh" "$cidata_dir/aegis-runner-guest.sh"
cp -- "$tmpdir/actions-runner.tar.gz" "$cidata_dir/actions-runner.tar.gz"
cp -- "$tmpdir/rustup-init" "$cidata_dir/rustup-init"

xorriso -as mkisofs -output "$tmpdir/cidata.iso" -volid cidata -joliet -rock "$cidata_dir"

mkdir -m 0700 "$tmpdir/passt"
passt_sock="$tmpdir/passt/passt.sock"
set -- --foreground --one-off --socket "$passt_sock" \
	--address 10.0.2.15/24 --gateway 10.0.2.2 \
	--ipv4-only --tcp-ports none --udp-ports none \
	--map-host-loopback none --map-guest-addr none --no-map-gw \
	--dns 1.1.1.1 --dns 9.9.9.9 --search none
if [ "$(id -u)" -eq 0 ]; then
	if ! id -u aegis-runner-vm >/dev/null 2>&1; then
		printf 'build-base-image: user aegis-runner-vm is required when running as root\n' >&2
		exit 1
	fi
	chmod 0711 "$tmpdir"
	chown aegis-runner-vm:aegis-runner-vm "$tmpdir/passt"
	set -- --runas aegis-runner-vm "$@"
fi

passt "$@" >"$tmpdir/passt.log" 2>&1 9>&- &
passt_pid=$!

tries=0
while [ ! -S "$passt_sock" ]; do
	if ! kill -0 "$passt_pid" 2>/dev/null; then
		printf 'build-base-image: passt exited before creating socket\n' >&2
		cat "$tmpdir/passt.log" >&2
		exit 1
	fi
	tries=$((tries + 1))
	if [ "$tries" -ge 50 ]; then
		printf 'build-base-image: timed out waiting for passt socket\n' >&2
		exit 1
	fi
	sleep 0.1
done

cp -- "$ovmf_vars" "$tmpdir/ovmf_vars.fd"
serial_log="$tmpdir/serial.log"
timeout -k 15 1500 qemu-system-x86_64 \
	-enable-kvm \
	-cpu host \
	-smp 4 \
	-m 2048 \
	-machine q35 \
	-no-reboot \
	-nodefaults \
	-nographic \
	-serial stdio \
	-device virtio-rng-pci \
	-drive "if=pflash,format=raw,readonly=on,file=$ovmf_code" \
	-drive "if=pflash,format=raw,file=$tmpdir/ovmf_vars.fd" \
	-drive "if=virtio,format=qcow2,file=$tmpdir/staging.qcow2" \
	-drive "if=virtio,format=raw,readonly=on,file=$tmpdir/cidata.iso" \
	-netdev "stream,id=net0,server=off,addr.type=unix,addr.path=$passt_sock" \
	-device virtio-net-pci,netdev=net0 \
	-sandbox on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny \
	>"$serial_log" 2>&1 9>&- &
qemu_pid=$!

qemu_rc=0
wait "$qemu_pid" || qemu_rc=$?
qemu_pid=

if [ "$qemu_rc" -eq 0 ]; then
	passt_tries=0
	while kill -0 "$passt_pid" 2>/dev/null; do
		passt_tries=$((passt_tries + 1))
		if [ "$passt_tries" -ge 50 ]; then
			break
		fi
		sleep 0.1
	done
fi
stop_pid "$passt_pid"
passt_pid=

if [ "$qemu_rc" -ne 0 ] || ! tr -d '\r' <"$serial_log" | grep -qx AEGIS_PROVISION_OK; then
	printf 'build-base-image: guest provisioning failed (qemu exit %s)\n' "$qemu_rc" >&2
	tail -n 60 "$serial_log" >&2
	exit 1
fi

mkdir -p "$base_dir"
qemu-img convert -O qcow2 -c "$tmpdir/staging.qcow2" "$tmp_base"
chmod 0644 "$tmp_base"
mv -f -- "$tmp_base" "$base_image"
