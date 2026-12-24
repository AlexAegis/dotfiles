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
	owner_rule="$tmp/51-aegis-runner-owner.rules"
	env SUDO_USER=owner_1 sh "$res/render-owner-rule.sh" >"$owner_rule" || {
		fail "render-owner-rule.sh failed for owner_1"
		return
	}

	cat <<'EOF' >"$tmp/check-polkit.js"
const fs = require("fs");
const rules = [];
globalThis.polkit = {
	Result: { YES: "YES", NO: "NO", NOT_HANDLED: "NOT_HANDLED" },
	addRule(fn) { rules.push(fn); },
};
for (const file of process.argv.slice(2)) {
	eval(fs.readFileSync(file, "utf8"));
}
const desktop = { local: true, active: true };
function check(user, id, unit, verb, expected, seat = {}) {
	const action = { id, lookup: (k) => (k === "unit" ? unit : k === "verb" ? verb : "") };
	const subject = { user, local: false, active: false, ...seat };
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
check("aegis-runner-ctl", "org.freedesktop.systemd1.manage-units", "aegis-runner.service", "start", "NOT_HANDLED", desktop);
const manage = "org.freedesktop.systemd1.manage-units";
for (const verb of ["start", "stop", "restart", "kill"]) {
	check("owner_1", manage, "aegis-runner.service", verb, "YES", desktop);
	check("owner_1", manage, "aegis-runner.service", verb, "NOT_HANDLED", { local: true, active: false });
	check("owner_1", manage, "aegis-runner.service", verb, "NOT_HANDLED", { local: false, active: true });
	check("owner_2", manage, "aegis-runner.service", verb, "NOT_HANDLED", desktop);
	check("owner_1", manage, "aegis-runner-vm@0.service", verb, "NOT_HANDLED", desktop);
	check("owner_1", manage, "aegis-runner-firewall.service", verb, "NOT_HANDLED", desktop);
}
for (const verb of ["reload", "reset-failed", "try-restart", "reload-or-restart", ""]) {
	check("owner_1", manage, "aegis-runner.service", verb, "NOT_HANDLED", desktop);
}
check("owner_1", "org.freedesktop.systemd1.manage-unit-files", "aegis-runner.service", "", "NOT_HANDLED", desktop);
check("owner_1", "org.freedesktop.login1.inhibit-block-sleep", "", "", "NOT_HANDLED", desktop);
EOF
	if "$js_runner" "$tmp/check-polkit.js" "$rule" "$owner_rule"; then
		pass "polkit rules grant exact verbs/units to aegis-runner-ctl and the active local owner only"
	else
		fail "polkit rules evaluation failed"
	fi
}

test_systemctl_steps() {
	root_ctl="$mod/3.root.systemctl.sh"
	user_ctl="$mod/5.user.systemctl.sh"
	ctl_dir="$tmp/ctl"
	mkdir -p "$ctl_dir" || exit 1
	cat <<'EOF' >"$ctl_dir/systemctl"
#!/bin/sh
printf '%s\n' "$*" >>"$CALLS_FILE"
case "$*" in
	'is-enabled --quiet aegis-runner.service') [ "${RUNNER_ENABLED:-no}" = yes ] ;;
	'is-active --quiet aegis-runner.service') [ "${RUNNER_ACTIVE:-no}" = yes ] ;;
	'reset-failed aegis-runner.service') [ "${RESET_FAIL:-no}" != yes ] ;;
	'--user is-active --quiet graphical-session.target') [ "${GRAPHICAL:-no}" = yes ] ;;
	'--user reset-failed aegis-runner-tray.service') [ "${RESET_FAIL:-no}" != yes ] ;;
esac
EOF
	chmod +x "$ctl_dir/systemctl" || exit 1

	image="$ctl_dir/base.qcow2"
	calls="$ctl_dir/calls-active"
	expected_active='enable aegis-runner-firewall.service
reload-or-restart aegis-runner-firewall.service
enable --now aegis-runner-image-refresh.timer
is-enabled --quiet aegis-runner.service
is-active --quiet aegis-runner.service
reset-failed aegis-runner.service
restart aegis-runner.service'
	if PATH="$ctl_dir:/usr/bin:/bin" CALLS_FILE="$calls" AEGIS_RUNNER_BASE_IMAGE="$image" RUNNER_ENABLED=no RUNNER_ACTIVE=yes sh "$root_ctl"; then
		got=$(cat "$calls")
		if [ "$got" = "$expected_active" ]; then
			pass "3.root.systemctl.sh resets failed state before restarting active-while-disabled runner"
		else
			fail "3.root.systemctl.sh unexpected calls for active-while-disabled runner: $got"
		fi
	else
		fail "3.root.systemctl.sh failed on active-while-disabled runner"
	fi

	calls="$ctl_dir/calls-enabled"
	expected_enabled='enable aegis-runner-firewall.service
reload-or-restart aegis-runner-firewall.service
enable --now aegis-runner-image-refresh.timer
is-enabled --quiet aegis-runner.service
reset-failed aegis-runner.service
restart aegis-runner.service
start --no-block aegis-runner-image-refresh.service'
	: >"$image"
	if PATH="$ctl_dir:/usr/bin:/bin" CALLS_FILE="$calls" AEGIS_RUNNER_BASE_IMAGE="$image" RUNNER_ENABLED=yes RUNNER_ACTIVE=no RESET_FAIL=yes sh "$root_ctl"; then
		got=$(cat "$calls")
		if [ "$got" = "$expected_enabled" ]; then
			pass "3.root.systemctl.sh restarts enabled inactive runner even when reset-failed exits non-zero, then refreshes an existing image"
		else
			fail "3.root.systemctl.sh unexpected calls for enabled inactive runner: $got"
		fi
	else
		fail "3.root.systemctl.sh failed on enabled inactive runner with failing reset-failed"
	fi

	calls="$ctl_dir/calls-stopped"
	expected_stopped='enable aegis-runner-firewall.service
reload-or-restart aegis-runner-firewall.service
enable --now aegis-runner-image-refresh.timer
is-enabled --quiet aegis-runner.service
is-active --quiet aegis-runner.service'
	rm -f "$image"
	if PATH="$ctl_dir:/usr/bin:/bin" CALLS_FILE="$calls" AEGIS_RUNNER_BASE_IMAGE="$image" RUNNER_ENABLED=no RUNNER_ACTIVE=no sh "$root_ctl"; then
		got=$(cat "$calls")
		if [ "$got" = "$expected_stopped" ]; then
			pass "3.root.systemctl.sh leaves disabled inactive runner stopped"
		else
			fail "3.root.systemctl.sh unexpected calls for disabled inactive runner: $got"
		fi
	else
		fail "3.root.systemctl.sh failed on disabled inactive runner"
	fi

	calls="$ctl_dir/calls-tray"
	expected_tray='--user daemon-reload
--user enable aegis-runner-tray.service
--user is-active --quiet graphical-session.target
--user reset-failed aegis-runner-tray.service
--user restart aegis-runner-tray.service'
	if PATH="$ctl_dir:/usr/bin:/bin" CALLS_FILE="$calls" GRAPHICAL=yes RESET_FAIL=yes sh "$user_ctl"; then
		got=$(cat "$calls")
		if [ "$got" = "$expected_tray" ]; then
			pass "5.user.systemctl.sh resets failed state before restarting tray in graphical session"
		else
			fail "5.user.systemctl.sh unexpected calls in graphical session: $got"
		fi
	else
		fail "5.user.systemctl.sh failed in graphical session"
	fi

	calls="$ctl_dir/calls-tray-headless"
	expected_tray_headless='--user daemon-reload
--user enable aegis-runner-tray.service
--user is-active --quiet graphical-session.target'
	if PATH="$ctl_dir:/usr/bin:/bin" CALLS_FILE="$calls" GRAPHICAL=no sh "$user_ctl"; then
		got=$(cat "$calls")
		if [ "$got" = "$expected_tray_headless" ]; then
			pass "5.user.systemctl.sh skips tray restart outside graphical session"
		else
			fail "5.user.systemctl.sh unexpected calls outside graphical session: $got"
		fi
	else
		fail "5.user.systemctl.sh failed outside graphical session"
	fi
}

test_migrate_config() {
	config="$tmp/config.toml"
	linked="$tmp/linked.toml"
	former_example="$tmp/former.example"
	printf 'poll_interval_secs = 300\nidle_window_secs = 300\n[auth]\n' >"$config" || exit 1
	printf 'idle_window_secs = 300\n' >"$former_example" || exit 1
	chmod 640 "$config" && ln -s config.toml "$linked" || exit 1
	notice=$(sh "$res/migrate-config.sh" "$linked" "$former_example")
	if [ "$notice" = "$linked: idle_window_secs changed from 300 to the new default 30" ] &&
		[ "$(cat "$config")" = "$(printf 'poll_interval_secs = 300\nidle_window_secs = 30\n[auth]')" ] &&
		[ "$(stat -c %a "$config")" = 640 ] && [ -L "$linked" ]; then
		pass "migrate-config.sh changes only the former default of idle_window_secs, also behind a link"
	else
		fail "migrate-config.sh printed: $notice, wrote: $(cat "$config")"
	fi
	printf 'idle_window_secs = 300\n' >"$config" || exit 1
	if notice=$(sh "$res/migrate-config.sh" "$config" "$res/config.toml.example") &&
		[ -z "$notice" ] && [ "$(cat "$config")" = 'idle_window_secs = 300' ]; then
		pass "migrate-config.sh keeps a chosen 300 after the example has the new default"
	else
		fail "migrate-config.sh changed a chosen 300 or printed: $notice"
	fi
	printf 'idle_window_secs = 3000\n' >"$config" || exit 1
	if notice=$(sh "$res/migrate-config.sh" "$config" "$former_example") &&
		[ -z "$notice" ] && [ "$(cat "$config")" = 'idle_window_secs = 3000' ] &&
		sh "$res/migrate-config.sh" "$tmp/missing.toml" "$tmp/missing.example" &&
		[ ! -e "$tmp/missing.toml" ]; then
		pass "migrate-config.sh leaves another value and missing files alone"
	else
		fail "migrate-config.sh changed another value, failed on missing files or printed: $notice"
	fi
}

test_check_firewall
test_firewall_rules_and_unit
test_polkit_rule
test_systemctl_steps
test_migrate_config

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
