#!/bin/sh
set -eu

rm -f \
	/usr/local/bin/aegis-runner \
	/usr/local/libexec/aegis-runner/aegis-runner \
	/usr/local/libexec/aegis-runner/aegis-runner-vm-launch \
	/usr/local/libexec/aegis-runner/build-base-image.sh \
	/usr/local/libexec/aegis-runner/provision-guest.sh \
	/usr/local/libexec/aegis-runner/aegis-runner-guest.sh \
	/usr/local/libexec/aegis-runner/check-firewall.sh \
	/etc/aegis-runner/firewall.nft \
	/etc/aegis-runner/vm.env.example \
	/etc/aegis-runner/config.toml.example \
	/etc/aegis-runner/setup-defaults.toml \
	/var/lib/aegis-runner/.setup.lock \
	/etc/sysusers.d/aegis-runner.conf \
	/etc/tmpfiles.d/aegis-runner.conf \
	/etc/polkit-1/rules.d/50-aegis-runner.rules \
	/usr/local/share/aegis-runner/50-aegis-runner.rules \
	/etc/polkit-1/rules.d/51-aegis-runner-owner.rules \
	/usr/local/share/aegis-runner/51-aegis-runner-owner.rules \
	/etc/systemd/system/aegis-runner.service \
	/etc/systemd/system/aegis-runner-vm@.service \
	/etc/systemd/system/aegis-runner-firewall.service \
	/etc/systemd/system/aegis-runner-vm.slice \
	/etc/systemd/system/aegis.slice.d/50-aegis-runner.conf \
	/etc/systemd/system/aegis-runner-image-refresh.service \
	/etc/systemd/system/aegis-runner-image-refresh.timer

rmdir /usr/local/libexec/aegis-runner 2>/dev/null || true
rmdir /usr/local/share/aegis-runner 2>/dev/null || true
rmdir /etc/systemd/system/aegis.slice.d 2>/dev/null || true
systemctl daemon-reload
