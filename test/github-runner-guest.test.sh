#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
res="$root/modules/github-runner/resources"
failures=0

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

pass() {
	printf 'ok: %s\n' "$1"
}

fail() {
	printf 'FAIL: %s\n' "$1"
	failures=$((failures + 1))
}

write_stub() {
	stub_path="$1"
	cat >"$stub_path" || exit 1
	chmod +x "$stub_path" || exit 1
}

write_growpart_stub() {
	stub_path="$1"
	gp_exit="$2"
	out_file="$3"
	exp_disk="${4:-/dev/vda}"
	cat >"$stub_path" <<EOF
#!/bin/sh
if [ "\$#" -ne 2 ] || [ "\$1" != "$exp_disk" ]; then
	printf 'FAILED: unexpected growpart args: %s\n' "\$*" >&2
	exit 2
fi
case "\$2" in
	'' | *[!0-9]* | 0*)
		printf 'FAILED: partition-number must be a number\n' >&2
		exit 2
		;;
esac
printf '%s %s\n' "\$1" "\$2" >'$out_file'
exit $gp_exit
EOF
	chmod +x "$stub_path" || exit 1
}

run_guest() {
	PATH="$g_dir/bin:$PATH" \
		AEGIS_JIT_DEV="${1:-$g_dir/dev/jit}" \
		AEGIS_JIT_MNT="$g_dir/mnt" \
		AEGIS_SYS_BLOCK="${2:-$no_sys}" \
		"$script"
}

test_guest_runner_script() {
	script="$res/aegis-runner-guest.sh"
	[ -x "$script" ] || {
		fail "aegis-runner-guest.sh missing or not executable"
		return
	}

	g_dir="$tmp/guest"
	mkdir -p "$g_dir/bin" "$g_dir/mnt" "$g_dir/dev" "$g_dir/sys/vda1" || exit 1
	printf 'dev' >"$g_dir/dev/jit"
	printf '1\n' >"$g_dir/sys/vda1/partition"
	no_sys="$g_dir/sys-missing"

	write_stub "$g_dir/bin/findmnt" <<'EOF'
#!/bin/sh
printf '/dev/vda1\n'
EOF

	write_stub "$g_dir/bin/lsblk" <<'EOF'
#!/bin/sh
raw=0
nodeps=0
for arg in "$@"; do
	case "$arg" in
		--raw) raw=1 ;;
		--nodeps) nodeps=1 ;;
		--*) ;;
		-*)
			case "$arg" in *r*) raw=1 ;; esac
			case "$arg" in *d*) nodeps=1 ;; esac
			;;
	esac
done
case "$*" in
	*PKNAME*)
		if [ "$nodeps" -eq 1 ]; then
			printf 'vda\n'
		else
			printf 'vda1\nvda\n'
		fi
		;;
	*PARTN*)
		if [ "$raw" -eq 1 ]; then
			printf '1\n'
		else
			printf 'raw-required\n'
		fi
		;;
	*) exit 1 ;;
esac
EOF

	write_stub "$g_dir/bin/resize2fs" <<EOF
#!/bin/sh
printf '%s\n' "\$*" >'$g_dir/resize-args'
EOF

	write_stub "$g_dir/bin/mount" <<EOF
#!/bin/sh
printf '%s\n' "\$*" >'$g_dir/mount-args'
printf 'secret-jit-token-value\n' >'$g_dir/mnt/jitconfig'
touch '$g_dir/mounted'
EOF

	write_stub "$g_dir/bin/umount" <<EOF
#!/bin/sh
rm -f '$g_dir/mounted'
printf 'unmounted\n' >'$g_dir/umount-called'
EOF

	write_stub "$g_dir/bin/runuser" <<EOF
#!/bin/sh
if [ -e '$g_dir/mounted' ]; then
	printf 'still-mounted\n' >'$g_dir/run-state'
	exit 1
fi
printf '%s\n' "\$*" >'$g_dir/runuser-args'
EOF

	write_growpart_stub "$g_dir/bin/growpart" 1 "$g_dir/growpart-args"
	rm -f "$g_dir/growpart-args" "$g_dir/resize-args" "$g_dir/mount-args" \
		"$g_dir/umount-called" "$g_dir/runuser-args" "$g_dir/run-state"
	out=$(run_guest 2>&1)
	rc=$?
	if [ "$rc" -eq 0 ] && [ ! -e "$g_dir/resize-args" ] &&
		[ "$(cat "$g_dir/growpart-args" 2>/dev/null)" = "/dev/vda 1" ] &&
		grep -q -- '-o ro ' "$g_dir/mount-args" &&
		[ -e "$g_dir/umount-called" ] && [ ! -e "$g_dir/run-state" ] &&
		grep -q -- '-u runner -- env -i HOME=/home/runner USER=runner LOGNAME=runner LANG=C.UTF-8 DEBIAN_FRONTEND=noninteractive SHELL=/bin/bash PATH=/home/runner/.cargo/bin:' "$g_dir/runuser-args" &&
		grep -Fq 'secret-jit-token-value' "$g_dir/runuser-args" &&
		! printf '%s\n' "$out" | grep -q 'secret-jit-token-value'; then
		pass "aegis-runner-guest passes -d/-r to lsblk, forwards DEBIAN_FRONTEND, unmounts and hides token"
	else
		fail "aegis-runner-guest failed growpart=1 path (rc=$rc)"
	fi

	write_growpart_stub "$g_dir/bin/growpart" 0 "$g_dir/growpart-args"
	rm -f "$g_dir/growpart-args" "$g_dir/resize-args" "$g_dir/umount-called" "$g_dir/runuser-args"
	if run_guest >/dev/null 2>&1 &&
		[ "$(cat "$g_dir/growpart-args" 2>/dev/null)" = "/dev/vda 1" ] &&
		[ "$(cat "$g_dir/resize-args" 2>/dev/null)" = "/dev/vda1" ]; then
		pass "aegis-runner-guest calls resize2fs when growpart exits 0"
	else
		fail "aegis-runner-guest did not call resize2fs on growpart=0"
	fi

	write_stub "$g_dir/bin/findmnt" <<'EOF'
#!/bin/sh
printf 'rootfs\n/dev/nvme0n1p10\n'
EOF
	write_stub "$g_dir/bin/lsblk" <<'EOF'
#!/bin/sh
case "$*" in
	*PKNAME*) printf ' nvme0n1 \n' ;;
	*PARTN*) printf ' 10 \n' ;;
	*) exit 1 ;;
esac
EOF
	write_growpart_stub "$g_dir/bin/growpart" 0 "$g_dir/growpart-args" /dev/nvme0n1
	rm -f "$g_dir/growpart-args" "$g_dir/resize-args" "$g_dir/runuser-args"
	if run_guest >/dev/null 2>&1 &&
		[ "$(cat "$g_dir/growpart-args" 2>/dev/null)" = "/dev/nvme0n1 10" ] &&
		[ "$(cat "$g_dir/resize-args" 2>/dev/null)" = "/dev/nvme0n1p10" ]; then
		pass "aegis-runner-guest picks topmost mount, strips padding and accepts multi-digit partition"
	else
		fail "aegis-runner-guest failed topmost mount, whitespace strip or multi-digit partition"
	fi

	write_growpart_stub "$g_dir/bin/growpart" 0 "$g_dir/growpart-args"
	write_stub "$g_dir/bin/findmnt" <<'EOF'
#!/bin/sh
printf '/dev/vda1[/@]\n'
EOF
	write_stub "$g_dir/bin/lsblk" <<'EOF'
#!/bin/sh
case "$*" in
	*PKNAME*) printf 'vda\n' ;;
	*PARTN*) printf '\n' ;;
	*) exit 1 ;;
esac
EOF
	rm -f "$g_dir/growpart-args" "$g_dir/resize-args" "$g_dir/runuser-args"
	if run_guest "" "$g_dir/sys" >/dev/null 2>&1 &&
		[ "$(cat "$g_dir/growpart-args" 2>/dev/null)" = "/dev/vda 1" ] &&
		[ "$(cat "$g_dir/resize-args" 2>/dev/null)" = "/dev/vda1" ]; then
		pass "aegis-runner-guest strips subvolume suffix and falls back to sysfs partition"
	else
		fail "aegis-runner-guest failed sysfs partition fallback or subvolume stripping"
	fi

	: >"$g_dir/dev/vda1"
	ln -sf "$g_dir/dev/vda1" "$g_dir/dev/root-link"
	write_stub "$g_dir/bin/findmnt" <<EOF
#!/bin/sh
printf '%s\n' '$g_dir/dev/root-link'
EOF
	write_stub "$g_dir/bin/lsblk" <<EOF
#!/bin/sh
case "\$*" in
	*'$g_dir/dev/vda1'*) ;;
	*) exit 1 ;;
esac
case "\$*" in
	*PKNAME*) printf 'vda\n' ;;
	*PARTN*) printf '\n' ;;
	*) exit 1 ;;
esac
EOF
	rm -f "$g_dir/growpart-args" "$g_dir/resize-args" "$g_dir/runuser-args"
	if run_guest "" "$g_dir/sys" >/dev/null 2>&1 &&
		[ "$(cat "$g_dir/growpart-args" 2>/dev/null)" = "/dev/vda 1" ] &&
		[ "$(cat "$g_dir/resize-args" 2>/dev/null)" = "$g_dir/dev/vda1" ]; then
		pass "aegis-runner-guest resolves symlink root device before lsblk and resize2fs"
	else
		fail "aegis-runner-guest failed symlink root device resolution"
	fi

	rm -f "$g_dir/growpart-args" "$g_dir/resize-args" "$g_dir/runuser-args"
	err_out=$(run_guest 2>&1)
	rc=$?
	if [ "$rc" -ne 0 ] && [ ! -e "$g_dir/growpart-args" ] && [ ! -e "$g_dir/runuser-args" ] &&
		printf '%s\n' "$err_out" | grep -q 'invalid root partition number'; then
		pass "aegis-runner-guest aborts with diagnostic when partition number is unavailable"
	else
		fail "aegis-runner-guest did not abort cleanly on missing partition number (rc=$rc)"
	fi

	ln -sf "$g_dir/dev/loop-b" "$g_dir/dev/loop-a"
	ln -sf "$g_dir/dev/loop-a" "$g_dir/dev/loop-b"
	write_stub "$g_dir/bin/findmnt" <<EOF
#!/bin/sh
printf '%s\n' '$g_dir/dev/loop-a'
EOF
	rm -f "$g_dir/growpart-args" "$g_dir/runuser-args"
	err_out=$(run_guest 2>&1)
	rc=$?
	if [ "$rc" -ne 0 ] && [ ! -e "$g_dir/growpart-args" ] && [ ! -e "$g_dir/runuser-args" ] &&
		printf '%s\n' "$err_out" | grep -q 'failed to find root block device'; then
		pass "aegis-runner-guest prints diagnostic on circular root symlink"
	else
		fail "aegis-runner-guest did not report circular root symlink (rc=$rc)"
	fi

	write_stub "$g_dir/bin/findmnt" <<'EOF'
#!/bin/sh
printf '\n'
EOF
	rm -f "$g_dir/growpart-args" "$g_dir/runuser-args"
	err_out=$(run_guest 2>&1)
	rc=$?
	if [ "$rc" -ne 0 ] && [ ! -e "$g_dir/growpart-args" ] && [ ! -e "$g_dir/runuser-args" ] &&
		printf '%s\n' "$err_out" | grep -q 'failed to find root block device'; then
		pass "aegis-runner-guest aborts when findmnt returns no root device"
	else
		fail "aegis-runner-guest did not abort cleanly on empty root device (rc=$rc)"
	fi

	write_stub "$g_dir/bin/findmnt" <<'EOF'
#!/bin/sh
printf '/dev/vda1\n'
EOF
	write_stub "$g_dir/bin/lsblk" <<'EOF'
#!/bin/sh
case "$*" in
	*PKNAME*) printf '../bad\n' ;;
	*PARTN*) printf '1\n' ;;
	*) exit 1 ;;
esac
EOF
	rm -f "$g_dir/growpart-args" "$g_dir/runuser-args"
	err_out=$(run_guest 2>&1)
	rc=$?
	if [ "$rc" -ne 0 ] && [ ! -e "$g_dir/growpart-args" ] && [ ! -e "$g_dir/runuser-args" ] &&
		printf '%s\n' "$err_out" | grep -q 'invalid root parent device'; then
		pass "aegis-runner-guest rejects parent device path traversal"
	else
		fail "aegis-runner-guest did not reject invalid parent device (rc=$rc)"
	fi

	write_stub "$g_dir/bin/lsblk" <<'EOF'
#!/bin/sh
case "$*" in
	*PKNAME*) printf 'vda\n' ;;
	*PARTN*) printf '1\n' ;;
	*) exit 1 ;;
esac
EOF
	write_growpart_stub "$g_dir/bin/growpart" 2 "$g_dir/growpart-args"
	rm -f "$g_dir/resize-args" "$g_dir/runuser-args"
	if run_guest >/dev/null 2>&1; then
		fail "aegis-runner-guest ignored growpart=2 error"
	else
		if [ ! -e "$g_dir/resize-args" ] && [ ! -e "$g_dir/runuser-args" ]; then
			pass "aegis-runner-guest aborts on growpart=2 error"
		else
			fail "aegis-runner-guest continued after growpart=2 error"
		fi
	fi

	write_growpart_stub "$g_dir/bin/growpart" 1 "$g_dir/growpart-args"
	write_stub "$g_dir/bin/mount" <<EOF
#!/bin/sh
printf '' >'$g_dir/mnt/jitconfig'
touch '$g_dir/mounted'
EOF
	rm -f "$g_dir/umount-called" "$g_dir/runuser-args"
	if run_guest >/dev/null 2>&1; then
		fail "aegis-runner-guest accepted empty jitconfig"
	else
		if [ -e "$g_dir/umount-called" ] && [ ! -e "$g_dir/runuser-args" ]; then
			pass "aegis-runner-guest unmounts and aborts on empty jitconfig"
		else
			fail "aegis-runner-guest left mount open or invoked runuser on empty jitconfig"
		fi
	fi

	if run_guest "$g_dir/dev/missing" >/dev/null 2>&1; then
		fail "aegis-runner-guest accepted missing AEGISJIT device"
	else
		pass "aegis-runner-guest aborts when AEGISJIT device is missing"
	fi
}

line_of() {
	grep -nE "$1" "$2" | sed -n 1p | cut -d: -f1
}

test_provision_guest_noninteractive_config() {
	script="$res/provision-guest.sh"
	[ -x "$script" ] || {
		fail "provision-guest.sh missing or not executable"
		return
	}
	deps_line=$(line_of '/opt/actions-runner/bin/installdependencies\.sh' "$script")
	lock_line=$(line_of 'DPkg::Lock::Timeout "120";.*/etc/apt/apt\.conf\.d/' "$script")
	env_keep_line=$(line_of 'Defaults env_keep \+= "DEBIAN_FRONTEND"' "$script")
	visudo_line=$(line_of 'visudo -cf /etc/sudoers\.d/runner' "$script")
	env_mv_line=$(line_of 'mv -f ".*env_tmp" /etc/environment' "$script")
	dpkg_cfg_line=$(line_of '/etc/dpkg/dpkg\.cfg\.d/99-aegis-noninteractive$' "$script")
	nr_cfg_line=$(line_of '/etc/needrestart/conf\.d/99-aegis-noninteractive\.conf$' "$script")

	if [ -n "$deps_line" ] && [ -n "$lock_line" ] && [ "$lock_line" -lt "$deps_line" ]; then
		pass "provision-guest writes DPkg::Lock::Timeout to apt.conf.d before installdependencies.sh"
	else
		fail "provision-guest does not configure apt.conf.d DPkg::Lock::Timeout before installdependencies.sh"
	fi

	if [ -n "$env_keep_line" ] && [ -n "$visudo_line" ] && [ "$env_keep_line" -lt "$visudo_line" ] &&
		[ -n "$env_mv_line" ] && [ "$env_mv_line" -lt "$deps_line" ] &&
		grep -Fq "printf 'DEBIAN_FRONTEND=noninteractive\n' >>\"\$env_tmp\"" "$script" &&
		[ -n "$dpkg_cfg_line" ] && [ "$dpkg_cfg_line" -lt "$deps_line" ] &&
		grep -qx 'force-confdef' "$script" &&
		grep -qx 'force-confold' "$script" &&
		[ -n "$nr_cfg_line" ] && [ "$nr_cfg_line" -lt "$deps_line" ] &&
		grep -Fq "\$nrconf{kernelhints} = 0;" "$script" &&
		grep -Fq "\$nrconf{ucodehints} = 0;" "$script" &&
		grep -Fq "\$nrconf{restart} = 'l';" "$script"; then
		pass "provision-guest sets sudo env_keep, /etc/environment, dpkg conffile defaults and needrestart before install"
	else
		fail "provision-guest missing or misordered non-interactive sudo, environment, dpkg or needrestart config"
	fi
}

test_guest_runner_script
test_provision_guest_noninteractive_config

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
