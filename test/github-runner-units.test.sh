#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
mod="$root/modules/github-runner"
res="$mod/resources"
failures=0

pass() {
	printf 'ok: %s\n' "$1"
}

fail() {
	printf 'FAIL: %s\n' "$1"
	failures=$((failures + 1))
}

check_lines() {
	file="$1"
	label="$2"
	shift 2
	missing=0
	for line in "$@"; do
		if ! grep -Fxq -- "$line" "$file"; then
			fail "$label missing line: $line"
			missing=1
		fi
	done
	[ "$missing" -eq 0 ] && pass "$label contains all required directives"
}

test_supervisor_unit() {
	unit="$res/aegis-runner.service"
	[ -f "$unit" ] || {
		fail "aegis-runner.service missing"
		return
	}
	check_lines "$unit" "aegis-runner.service" \
		"Wants=network-online.target aegis-runner-firewall.service" \
		"User=aegis-runner-ctl" \
		"Group=aegis-runner-ctl" \
		"ExecStart=/usr/local/libexec/aegis-runner/aegis-runner run" \
		"TimeoutStopSec=45" \
		"LoadCredentialEncrypted=github-auth:/etc/credstore.encrypted/aegis-runner-github" \
		"ProtectSystem=strict" \
		"ProtectHome=yes" \
		"PrivateTmp=yes" \
		"PrivateDevices=yes" \
		"ProtectProc=invisible" \
		"ProtectKernelTunables=yes" \
		"ProtectKernelModules=yes" \
		"ProtectKernelLogs=yes" \
		"ProtectControlGroups=yes" \
		"ProtectClock=yes" \
		"ProtectHostname=yes" \
		"NoNewPrivileges=yes" \
		"CapabilityBoundingSet=" \
		"RestrictSUIDSGID=yes" \
		"LockPersonality=yes" \
		"MemoryDenyWriteExecute=yes" \
		"RestrictNamespaces=yes" \
		"RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6" \
		"ReadWritePaths=/run/aegis-runner /var/lib/aegis-runner/slots" \
		"MemoryMax=256M" \
		"TasksMax=128"
}

test_vm_unit() {
	unit="$res/aegis-runner-vm@.service"
	[ -f "$unit" ] || {
		fail "aegis-runner-vm@.service missing"
		return
	}
	check_lines "$unit" "aegis-runner-vm@.service" \
		"BindsTo=aegis-runner-firewall.service" \
		"After=aegis-runner-firewall.service" \
		"StartLimitIntervalSec=0" \
		"Slice=aegis-runner-vm.slice" \
		"User=aegis-runner-vm" \
		"SupplementaryGroups=kvm" \
		"EnvironmentFile=/etc/aegis-runner/vm.env" \
		"ExecStartPre=+/usr/local/libexec/aegis-runner/check-firewall.sh" \
		"ExecStart=/usr/local/libexec/aegis-runner/aegis-runner-vm-launch %i" \
		"ProtectSystem=strict" \
		"ProtectHome=yes" \
		"PrivateTmp=disconnected" \
		"TemporaryFileSystem=/run:ro" \
		"TemporaryFileSystem=/dev/shm:ro" \
		"TemporaryFileSystem=/var/lib/aegis-runner:ro" \
		"BindReadOnlyPaths=/var/lib/aegis-runner/images/base.qcow2" \
		"BindReadOnlyPaths=/run/aegis-runner/slots/%i/seed.iso" \
		"BindPaths=/var/lib/aegis-runner/slots/%i/overlay.qcow2" \
		"PrivatePIDs=yes" \
		"PrivateIPC=yes" \
		"ProtectProc=invisible" \
		"ProtectKernelTunables=yes" \
		"ProtectKernelModules=yes" \
		"ProtectKernelLogs=yes" \
		"ProtectControlGroups=yes" \
		"ProtectClock=yes" \
		"ProtectHostname=yes" \
		"DevicePolicy=closed" \
		"DeviceAllow=/dev/kvm rw" \
		"NoNewPrivileges=yes" \
		"CapabilityBoundingSet=" \
		"RestrictSUIDSGID=yes" \
		"LockPersonality=yes" \
		"KillMode=control-group" \
		"TimeoutStopSec=15" \
		"MemoryMax=11G" \
		"MemorySwapMax=0" \
		"CPUQuota=800%" \
		"TasksMax=256" \
		"RuntimeMaxSec=22200"
}

test_module_scripts_wiring() {
	for script in 1.user.sh 2.root.sh 3.root.systemctl.sh 4.root.sh r0.root.systemctl.sh r1.root.sh r2.user.sh; do
		if [ -x "$mod/$script" ]; then
			pass "$script exists and is executable"
		else
			fail "$script missing or not executable"
		fi
	done

	if grep -Fq -- 'cargo install --locked --force' "$mod/1.user.sh" &&
		grep -Fq -- 'aegis-runner-vm-launch' "$mod/2.root.sh" &&
		grep -Fq -- 'aegis-runner.service' "$mod/2.root.sh" &&
		grep -Fq -- 'aegis-runner-vm@.service' "$mod/2.root.sh" &&
		grep -Fq -- 'aegis-runner-vm-launch' "$mod/2.root.sh.condition" &&
		grep -Fq -- '/usr/local/bin/aegis-runner' "$mod/2.root.sh.condition" &&
		grep -Fq -- 'aegis-runner.service' "$mod/2.root.sh.condition" &&
		grep -Fq -- 'aegis-runner-vm@.service' "$mod/2.root.sh.condition" &&
		grep -Fq -- 'aegis-runner-vm-launch' "$mod/r1.root.sh" &&
		grep -Fq -- 'aegis-runner.service' "$mod/r1.root.sh" &&
		grep -Fq -- 'aegis-runner-vm@.service' "$mod/r1.root.sh" &&
		grep -Fq -- 'setup-defaults.toml /etc/aegis-runner/setup-defaults.toml' "$mod/2.root.sh.condition" &&
		grep -Fq -- '/etc/aegis-runner/setup-defaults.toml' "$mod/2.root.sh" &&
		grep -Fq -- '/etc/aegis-runner/setup-defaults.toml' "$mod/r1.root.sh" &&
		! grep -Fq -- 'setup-state.toml' "$mod/r1.root.sh" &&
		grep -Fq -- 'systemctl is-enabled --quiet aegis-runner.service' "$mod/3.root.systemctl.sh"; then
		pass "module scripts wire Rust binaries and systemd units consistently"
	else
		fail "module scripts missing binary or systemd unit wiring"
	fi
}

test_supervisor_unit
test_vm_unit
test_module_scripts_wiring

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
