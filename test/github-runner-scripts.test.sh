#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
mod="$root/modules/github-runner"
res="$mod/resources"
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

make_stub() {
	stub_path="$1"
	stub_body="$2"
	printf '#!/bin/sh\n%s\n' "$stub_body" >"$stub_path" || exit 1
	chmod +x "$stub_path" || exit 1
}

test_check_firewall() {
	script="$res/check-firewall.sh"
	[ -x "$script" ] || {
		fail "check-firewall.sh missing or not executable"
		return
	}

	fw_dir="$tmp/fw"
	mkdir -p "$fw_dir" || exit 1

	make_stub "$fw_dir/nft-quoted" '
		printf "%s\n" "$*" >"'"$fw_dir"'/nft-args"
		printf "table inet aegis_runner_egress {\n\tchain output {\n\t\tmeta skuid \"aegis-runner-vm\" meta nfproto ipv6 reject with icmpx admin-prohibited\n\t\tmeta skuid \"aegis-runner-vm\" fib daddr type { local, broadcast, multicast, anycast } reject with icmpx admin-prohibited\n\t\tmeta skuid \"aegis-runner-vm\" ip daddr { 10.0.0.0/8 } reject with icmpx admin-prohibited\n\t}\n}\n"
	'
	if AEGIS_NFT_BIN="$fw_dir/nft-quoted" "$script"; then
		args=$(cat "$fw_dir/nft-args")
		if [ "$args" = "-u list chain inet aegis_runner_egress output" ]; then
			pass "check-firewall passes on quoted nft -u output with all 3 rules"
		else
			fail "check-firewall passed unexpected nft args: $args"
		fi
	else
		fail "check-firewall failed on quoted nft -u output"
	fi

	make_stub "$fw_dir/nft-unquoted" '
		printf "table inet aegis_runner_egress {\n\tchain output {\n\t\tmeta skuid aegis-runner-vm meta nfproto ipv6 reject\n\t\tmeta skuid aegis-runner-vm fib daddr type { local } reject\n\t\tmeta skuid aegis-runner-vm ip daddr { 10.0.0.0/8 } reject\n\t}\n}\n"
	'
	if AEGIS_NFT_BIN="$fw_dir/nft-unquoted" "$script"; then
		pass "check-firewall passes on unquoted nft -u output with all 3 rules"
	else
		fail "check-firewall failed on unquoted nft -u output"
	fi

	make_stub "$fw_dir/nft-partial" '
		printf "table inet aegis_runner_egress {\n\tchain output {\n\t\tmeta skuid \"aegis-runner-vm\" meta nfproto ipv6 reject\n\t\tmeta skuid \"aegis-runner-vm\" fib daddr type { local } reject\n\t}\n}\n"
	'
	if AEGIS_NFT_BIN="$fw_dir/nft-partial" "$script"; then
		fail "check-firewall passed when ip daddr rule was missing"
	else
		pass "check-firewall rejects chain missing ip daddr rule"
	fi

	make_stub "$fw_dir/nft-empty" '
		printf "table inet aegis_runner_egress {\n\tchain output {\n\t}\n}\n"
	'
	if AEGIS_NFT_BIN="$fw_dir/nft-empty" "$script"; then
		fail "check-firewall passed on flushed table"
	else
		pass "check-firewall rejects flushed table"
	fi

	make_stub "$fw_dir/nft-fail" 'exit 1'
	if AEGIS_NFT_BIN="$fw_dir/nft-fail" "$script"; then
		fail "check-firewall passed when nft exited 1"
	else
		pass "check-firewall rejects missing table"
	fi
}

test_firewall_rules_and_unit() {
	rules="$res/firewall.nft"
	unit="$res/aegis-runner-firewall.service"
	ctl="$mod/3.root.systemctl.sh"
	[ -f "$rules" ] && [ -f "$unit" ] && [ -f "$ctl" ] || {
		fail "firewall.nft, firewall service or 3.root.systemctl.sh missing"
		return
	}
	if grep -q 'flush ruleset' "$rules"; then
		fail "firewall.nft must never call flush ruleset"
	else
		pass "firewall.nft does not call flush ruleset"
	fi
	if grep -q '^table inet aegis_runner_egress' "$rules" &&
		grep -q '^delete table inet aegis_runner_egress' "$rules" &&
		grep -q 'meta skuid "aegis-runner-vm"' "$rules" &&
		grep -q 'fib daddr type { local, broadcast, multicast, anycast }' "$rules" &&
		grep -q 'meta nfproto ipv6' "$rules"; then
		pass "firewall.nft declares idempotent table and base egress rules"
	else
		fail "firewall.nft missing required base rules"
	fi

	missing_cidrs=0
	for cidr in 0.0.0.0/8 10.0.0.0/8 100.64.0.0/10 127.0.0.0/8 169.254.0.0/16 \
		172.16.0.0/12 192.0.0.0/24 192.0.2.0/24 192.168.0.0/16 198.18.0.0/15 \
		198.51.100.0/24 203.0.113.0/24 224.0.0.0/3; do
		if ! grep -Fq "$cidr" "$rules"; then
			fail "firewall.nft missing CIDR $cidr"
			missing_cidrs=1
		fi
	done
	[ "$missing_cidrs" -eq 0 ] && pass "firewall.nft blocks all 13 non-global IPv4 ranges"

	if grep -qx 'ExecReload=/usr/bin/nft -f /etc/aegis-runner/firewall.nft' "$unit" &&
		grep -qx 'systemctl reload-or-restart aegis-runner-firewall.service' "$ctl"; then
		pass "firewall unit defines ExecReload and 3.root.systemctl.sh uses reload-or-restart"
	else
		fail "firewall unit ExecReload or 3.root.systemctl.sh reload-or-restart missing"
	fi
}

test_polkit_rule() {
	rule="$res/50-aegis-runner.rules"
	[ -f "$rule" ] || {
		fail "50-aegis-runner.rules missing"
		return
	}
	js_runner=
	if command -v bun >/dev/null 2>&1; then
		js_runner=bun
	elif command -v node >/dev/null 2>&1; then
		js_runner=node
	else
		pass "polkit JS runtime check skipped (no bun or node)"
		return
	fi

	cat <<'EOF' >"$tmp/check-polkit.js"
const fs = require("fs");
const rules = [];
globalThis.polkit = {
	Result: { YES: "YES", NO: "NO", NOT_HANDLED: "NOT_HANDLED" },
	addRule(fn) { rules.push(fn); },
};
eval(fs.readFileSync(process.argv[2], "utf8"));
function check(user, id, unit, verb, expected) {
	const action = { id, lookup: (k) => (k === "unit" ? unit : k === "verb" ? verb : "") };
	const subject = { user };
	let got = "NOT_HANDLED";
	for (const fn of rules) {
		const r = fn(action, subject);
		if (r !== undefined && r !== "NOT_HANDLED") { got = r; break; }
	}
	if (got !== expected) {
		console.error(`FAIL ${user} ${id} ${unit} ${verb}: expected ${expected}, got ${got}`);
		process.exit(1);
	}
}
check("aegis-runner-ctl", "org.freedesktop.login1.inhibit-block-sleep", "", "", "YES");
for (const verb of ["start", "stop", "restart", "kill", "reset-failed"]) {
	check("aegis-runner-ctl", "org.freedesktop.systemd1.manage-units", "aegis-runner-vm@0.service", verb, "YES");
	check("aegis-runner-ctl", "org.freedesktop.systemd1.manage-units", "aegis-runner-vm@12.service", verb, "YES");
}
check("aegis-runner-ctl", "org.freedesktop.systemd1.manage-units", "aegis-runner-vm@0.service", "reload", "NOT_HANDLED");
check("aegis-runner-ctl", "org.freedesktop.systemd1.manage-units", "aegis-runner-firewall.service", "stop", "NOT_HANDLED");
check("aegis-runner-ctl", "org.freedesktop.systemd1.manage-units", "aegis-runner-vm@abc.service", "start", "NOT_HANDLED");
check("aegis-runner-vm", "org.freedesktop.systemd1.manage-units", "aegis-runner-vm@0.service", "start", "NOT_HANDLED");
check("other", "org.freedesktop.login1.inhibit-block-sleep", "", "", "NOT_HANDLED");
EOF
	if "$js_runner" "$tmp/check-polkit.js" "$rule"; then
		pass "50-aegis-runner.rules grants exact verbs/units to aegis-runner-ctl only"
	else
		fail "50-aegis-runner.rules evaluation failed"
	fi
}

test_guest_runner_script() {
	script="$res/aegis-runner-guest.sh"
	[ -x "$script" ] || {
		fail "aegis-runner-guest.sh missing or not executable"
		return
	}

	g_dir="$tmp/guest"
	mkdir -p "$g_dir/bin" "$g_dir/mnt" "$g_dir/dev" || exit 1
	printf 'dev' >"$g_dir/dev/jit"

	make_stub "$g_dir/bin/findmnt" 'printf "/dev/vda1\n"'
	make_stub "$g_dir/bin/lsblk" '
		case "$*" in
			*PKNAME*) printf "vda\n" ;;
			*PARTN*) printf "1\n" ;;
			*) exit 1 ;;
		esac
	'
	make_stub "$g_dir/bin/resize2fs" 'printf "%s\n" "$*" >"'"$g_dir"'/resize-args"'
	make_stub "$g_dir/bin/mount" '
		printf "%s\n" "$*" >"'"$g_dir"'/mount-args"
		printf "secret-jit-token-value\n" >"'"$g_dir"'/mnt/jitconfig"
		touch "'"$g_dir"'/mounted"
	'
	make_stub "$g_dir/bin/umount" '
		rm -f "'"$g_dir"'/mounted"
		printf "unmounted\n" >"'"$g_dir"'/umount-called"
	'
	make_stub "$g_dir/bin/runuser" '
		if [ -e "'"$g_dir"'/mounted" ]; then
			printf "still-mounted\n" >"'"$g_dir"'/run-state"
			exit 1
		fi
		printf "%s\n" "$*" >"'"$g_dir"'/runuser-args"
	'

	make_stub "$g_dir/bin/growpart" 'exit 1'
	rm -f "$g_dir/resize-args" "$g_dir/mount-args" "$g_dir/umount-called" "$g_dir/runuser-args" "$g_dir/run-state"
	out=$(PATH="$g_dir/bin:$PATH" \
		AEGIS_JIT_DEV="$g_dir/dev/jit" \
		AEGIS_JIT_MNT="$g_dir/mnt" \
		"$script" 2>&1)
	rc=$?
	if [ "$rc" -eq 0 ] && [ ! -e "$g_dir/resize-args" ] &&
		grep -q -- '-o ro ' "$g_dir/mount-args" &&
		[ -e "$g_dir/umount-called" ] && [ ! -e "$g_dir/run-state" ] &&
		grep -q -- '-u runner -- env -i HOME=/home/runner USER=runner LOGNAME=runner LANG=C.UTF-8 SHELL=/bin/bash PATH=/home/runner/.cargo/bin:' "$g_dir/runuser-args" &&
		grep -Fq 'secret-jit-token-value' "$g_dir/runuser-args" &&
		! printf '%s\n' "$out" | grep -q 'secret-jit-token-value'; then
		pass "aegis-runner-guest mounts ro, forwards token and PATH, unmounts and hides token"
	else
		fail "aegis-runner-guest failed growpart=1 path (rc=$rc)"
	fi

	make_stub "$g_dir/bin/growpart" 'exit 0'
	rm -f "$g_dir/resize-args" "$g_dir/umount-called" "$g_dir/runuser-args"
	if PATH="$g_dir/bin:$PATH" \
		AEGIS_JIT_DEV="$g_dir/dev/jit" \
		AEGIS_JIT_MNT="$g_dir/mnt" \
		"$script" >/dev/null 2>&1 &&
		[ "$(cat "$g_dir/resize-args" 2>/dev/null)" = "/dev/vda1" ]; then
		pass "aegis-runner-guest calls resize2fs when growpart exits 0"
	else
		fail "aegis-runner-guest did not call resize2fs on growpart=0"
	fi

	make_stub "$g_dir/bin/growpart" 'exit 2'
	rm -f "$g_dir/resize-args" "$g_dir/runuser-args"
	if PATH="$g_dir/bin:$PATH" \
		AEGIS_JIT_DEV="$g_dir/dev/jit" \
		AEGIS_JIT_MNT="$g_dir/mnt" \
		"$script" >/dev/null 2>&1; then
		fail "aegis-runner-guest ignored growpart=2 error"
	else
		if [ ! -e "$g_dir/resize-args" ] && [ ! -e "$g_dir/runuser-args" ]; then
			pass "aegis-runner-guest aborts on growpart=2 error"
		else
			fail "aegis-runner-guest continued after growpart=2 error"
		fi
	fi

	make_stub "$g_dir/bin/growpart" 'exit 1'
	make_stub "$g_dir/bin/mount" '
		printf "" >"'"$g_dir"'/mnt/jitconfig"
		touch "'"$g_dir"'/mounted"
	'
	rm -f "$g_dir/umount-called" "$g_dir/runuser-args"
	if PATH="$g_dir/bin:$PATH" \
		AEGIS_JIT_DEV="$g_dir/dev/jit" \
		AEGIS_JIT_MNT="$g_dir/mnt" \
		"$script" >/dev/null 2>&1; then
		fail "aegis-runner-guest accepted empty jitconfig"
	else
		if [ -e "$g_dir/umount-called" ] && [ ! -e "$g_dir/runuser-args" ]; then
			pass "aegis-runner-guest unmounts and aborts on empty jitconfig"
		else
			fail "aegis-runner-guest left mount open or invoked runuser on empty jitconfig"
		fi
	fi

	if PATH="$g_dir/bin:$PATH" \
		AEGIS_JIT_DEV="$g_dir/dev/missing" \
		AEGIS_JIT_MNT="$g_dir/mnt" \
		"$script" >/dev/null 2>&1; then
		fail "aegis-runner-guest accepted missing AEGISJIT device"
	else
		pass "aegis-runner-guest aborts when AEGISJIT device is missing"
	fi
}

test_provision_guest_dpkg_lock() {
	script="$res/provision-guest.sh"
	[ -x "$script" ] || {
		fail "provision-guest.sh missing or not executable"
		return
	}
	lock_line=$(grep -n 'DPkg::Lock::Timeout "120";.*/etc/apt/apt\.conf\.d/' "$script" | sed -n 1p | cut -d: -f1)
	deps_line=$(grep -n '/opt/actions-runner/bin/installdependencies\.sh' "$script" | sed -n 1p | cut -d: -f1)
	if [ -n "$lock_line" ] && [ -n "$deps_line" ] && [ "$lock_line" -lt "$deps_line" ]; then
		pass "provision-guest writes DPkg::Lock::Timeout to apt.conf.d before installdependencies.sh"
	else
		fail "provision-guest does not configure apt.conf.d DPkg::Lock::Timeout before installdependencies.sh"
	fi
}

test_check_firewall
test_firewall_rules_and_unit
test_polkit_rule
test_guest_runner_script
test_provision_guest_dpkg_lock

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
