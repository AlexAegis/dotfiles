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

test_image_refresh_unit() {
	check_lines "$res/aegis-runner-image-refresh.service" "aegis-runner-image-refresh.service" \
		"Type=oneshot" \
		"ExecStart=/usr/local/libexec/aegis-runner/build-base-image.sh" \
		"MemoryMax=4G" \
		"MemorySwapMax=0" \
		"CPUQuota=400%" \
		"TimeoutStartSec=30min"
}

test_tray_unit() {
	unit="$mod/XDG_CONFIG_HOME.plasmashell.github-runner/systemd/user/aegis-runner-tray.service"
	[ -f "$unit" ] || {
		fail "aegis-runner-tray.service missing"
		return
	}
	check_lines "$unit" "aegis-runner-tray.service" \
		"ExecStart=%D/github-runner/bin/aegis-runner-tray" \
		"PartOf=graphical-session.target" \
		"After=graphical-session.target" \
		"WantedBy=graphical-session.target" \
		"RuntimeDirectory=aegis-runner-tray" \
		"RuntimeDirectoryMode=0700" \
		"Restart=on-failure" \
		"RestartSec=5" \
		"MemoryMax=32M" \
		"MemorySwapMax=0" \
		"TasksMax=20" \
		"NoNewPrivileges=yes" \
		"PrivateUsers=self" \
		"ProtectSystem=strict" \
		"PrivateTmp=yes" \
		"PrivateNetwork=yes" \
		"RestrictAddressFamilies=AF_UNIX" \
		"LockPersonality=yes" \
		"MemoryDenyWriteExecute=yes" \
		"RestrictRealtime=yes" \
		"RestrictSUIDSGID=yes" \
		"SystemCallArchitectures=native" \
		"CapabilityBoundingSet="
	if [ "$(awk '/^\[/ { section = $0 } section == "[Unit]"' "$unit" | grep -c '^StartLimitIntervalSec=60$')" -eq 1 ]; then
		pass "aegis-runner-tray.service ends the restarts of a tray that cannot start"
	else
		fail "aegis-runner-tray.service restarts a tray that cannot start without a limit"
	fi
}

line_of() {
	grep -Fxn -- "$2" "$1" | head -n 1 | cut -d: -f1
}

last_line_of() {
	grep -Fxn -- "$2" "$1" | tail -n 1 | cut -d: -f1
}

test_aegis_slice_cpu_weight() {
	dropin="$res/aegis.slice.d/50-aegis-runner.conf"
	if printf '[Slice]\nCPUWeight=40\n' | cmp -s - "$dropin"; then
		pass "aegis.slice drop-in sets only CPUWeight=40"
	else
		fail "aegis.slice drop-in is not exactly [Slice] CPUWeight=40"
	fi
}

test_aegis_slice_install() {
	target=/etc/systemd/system/aegis.slice.d/50-aegis-runner.conf
	install_at=$(line_of "$mod/2.root.sh" "install -Dm 0644 ./resources/aegis.slice.d/50-aegis-runner.conf \\")
	reload_at=$(last_line_of "$mod/2.root.sh" 'systemctl daemon-reload')
	if [ -n "$install_at" ] && [ -n "$reload_at" ] &&
		[ "$(sed -n "$((install_at + 1))p" "$mod/2.root.sh")" = "	$target" ] &&
		[ "$install_at" -lt "$reload_at" ]; then
		pass "2.root.sh installs the aegis.slice drop-in before daemon-reload"
	else
		fail "2.root.sh does not install the aegis.slice drop-in before daemon-reload"
	fi
	if grep -Fxq -- "	needs_install ./resources/aegis.slice.d/50-aegis-runner.conf $target 644 ||" "$mod/2.root.sh.condition"; then
		pass "2.root.sh.condition checks the aegis.slice drop-in"
	else
		fail "2.root.sh.condition does not check the aegis.slice drop-in"
	fi
}

test_config_migration() {
	migrated_at=$(line_of "$mod/2.root.sh" "sh ./resources/migrate-config.sh /etc/aegis-runner/config.toml \\")
	example_at=$(line_of "$mod/2.root.sh" "install -Dm 0644 ./resources/config.toml.example \\")
	if [ -n "$migrated_at" ] && [ -n "$example_at" ] && [ "$migrated_at" -lt "$example_at" ] &&
		[ "$(sed -n "$((migrated_at + 1))p" "$mod/2.root.sh")" = '	/etc/aegis-runner/config.toml.example' ]; then
		pass "2.root.sh migrates config.toml before it installs the new example"
	else
		fail "2.root.sh does not migrate config.toml before it installs the new example"
	fi
}

removes_then_rmdirs() {
	target="$1"
	folder="$2"
	rm_at=$(line_of "$mod/r1.root.sh" "rm -f \\")
	removed_at=$(line_of "$mod/r1.root.sh" "	$target \\")
	rmdir_at=$(line_of "$mod/r1.root.sh" "rmdir $folder 2>/dev/null || true")
	reload_at=$(last_line_of "$mod/r1.root.sh" 'systemctl daemon-reload')
	[ -n "$rm_at" ] && [ -n "$removed_at" ] && [ -n "$rmdir_at" ] && [ -n "$reload_at" ] &&
		[ "$rm_at" -lt "$removed_at" ] && [ "$removed_at" -lt "$rmdir_at" ] &&
		awk -v from="$rm_at" -v to="$removed_at" \
			'NR >= from && NR < to && !/ \\$/ { broken = 1 } END { exit broken }' "$mod/r1.root.sh" &&
		[ "$rmdir_at" -lt "$reload_at" ]
}

test_aegis_slice_removal() {
	if removes_then_rmdirs /etc/systemd/system/aegis.slice.d/50-aegis-runner.conf \
		/etc/systemd/system/aegis.slice.d; then
		pass "r1.root.sh removes the aegis.slice drop-in, then its folder, then reloads"
	else
		fail "r1.root.sh does not remove the aegis.slice drop-in in order"
	fi
}

test_polkit_rule_copy() {
	rule_line="install -Dm 0644 ./resources/50-aegis-runner.rules \\"
	rule_at=$(line_of "$mod/2.root.sh" "$rule_line")
	copy_at=$(last_line_of "$mod/2.root.sh" "$rule_line")
	if [ -n "$rule_at" ] && [ -n "$copy_at" ] && [ "$rule_at" -lt "$copy_at" ] &&
		[ "$(sed -n "$((rule_at + 1))p" "$mod/2.root.sh")" = '	/etc/polkit-1/rules.d/50-aegis-runner.rules' ] &&
		[ "$(sed -n "$((copy_at + 1))p" "$mod/2.root.sh")" = '	/usr/local/share/aegis-runner/50-aegis-runner.rules' ]; then
		pass "2.root.sh installs the polkit rule, then its copy"
	else
		fail "2.root.sh does not install the polkit rule before its copy"
	fi
	for rule in 50-aegis-runner.rules 51-aegis-runner-owner.rules; do
		if grep -Fxq -- "	/etc/polkit-1/rules.d/$rule \\" "$mod/r1.root.sh"; then
			pass "r1.root.sh removes the installed $rule"
		else
			fail "r1.root.sh does not remove the installed $rule"
		fi
		if removes_then_rmdirs "/usr/local/share/aegis-runner/$rule" \
			/usr/local/share/aegis-runner; then
			pass "r1.root.sh removes the copy of $rule, then its folder, then reloads"
		else
			fail "r1.root.sh does not remove the copy of $rule in order"
		fi
	done
}

test_module_scripts_wiring() {
	for script in 1.user.sh 2.root.sh 3.root.systemctl.sh 4.root.sh 5.user.systemctl.sh \
		r0.root.systemctl.sh r0.user.systemctl.sh r1.root.sh r2.user.sh; do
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

	if grep -Fq -- 'enable aegis-runner-tray.service' "$mod/5.user.systemctl.sh" &&
		grep -Fxq -- 'command -v plasmashell >/dev/null || exit 1' "$mod/5.user.systemctl.sh.condition" &&
		grep -Fxq -- 'ghostty ? command -v plasmashell >/dev/null' "$mod/.dependencies" &&
		grep -Fxq -- 'systemctl --user disable --now aegis-runner-tray.service 2>/dev/null || true' \
			"$mod/r0.user.systemctl.sh"; then
		pass "the tray parts install only with Plasma and their removal cannot fail"
	else
		fail "the tray parts miss the Plasma guard or the safe removal"
	fi

	if ! grep -Fq -- 'aegis-runner-tray' "$mod/2.root.sh" "$mod/2.root.sh.condition" "$mod/r1.root.sh"; then
		pass "the tray stays a user program"
	else
		fail "a root step installs or removes the tray"
	fi
}

test_supervisor_unit
test_vm_unit
test_image_refresh_unit
test_tray_unit
test_aegis_slice_cpu_weight
test_aegis_slice_install
test_config_migration
test_aegis_slice_removal
test_polkit_rule_copy
test_module_scripts_wiring

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
