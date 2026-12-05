#!/bin/sh
set -eu

install -Dm 0755 ./resources/build-base-image.sh \
	/usr/local/libexec/aegis-runner/build-base-image.sh
install -Dm 0755 ./resources/provision-guest.sh \
	/usr/local/libexec/aegis-runner/provision-guest.sh
install -Dm 0755 ./resources/aegis-runner-guest.sh \
	/usr/local/libexec/aegis-runner/aegis-runner-guest.sh
install -Dm 0755 ./resources/check-firewall.sh \
	/usr/local/libexec/aegis-runner/check-firewall.sh

install -Dm 0644 ./resources/firewall.nft \
	/etc/aegis-runner/firewall.nft
install -Dm 0644 ./resources/vm.env.example \
	/etc/aegis-runner/vm.env.example
install -Dm 0644 ./resources/config.toml.example \
	/etc/aegis-runner/config.toml.example
if [ ! -e /etc/aegis-runner/vm.env ]; then
	install -Dm 0644 ./resources/vm.env.example /etc/aegis-runner/vm.env
fi

install -Dm 0644 ./resources/sysusers.conf \
	/etc/sysusers.d/aegis-runner.conf
install -Dm 0644 ./resources/tmpfiles.conf \
	/etc/tmpfiles.d/aegis-runner.conf
install -Dm 0644 ./resources/50-aegis-runner.rules \
	/etc/polkit-1/rules.d/50-aegis-runner.rules

install -Dm 0644 ./resources/aegis-runner-firewall.service \
	/etc/systemd/system/aegis-runner-firewall.service
install -Dm 0644 ./resources/aegis-runner-vm.slice \
	/etc/systemd/system/aegis-runner-vm.slice
install -Dm 0644 ./resources/aegis-runner-image-refresh.service \
	/etc/systemd/system/aegis-runner-image-refresh.service
install -Dm 0644 ./resources/aegis-runner-image-refresh.timer \
	/etc/systemd/system/aegis-runner-image-refresh.timer

systemd-sysusers /etc/sysusers.d/aegis-runner.conf
systemd-tmpfiles --create /etc/tmpfiles.d/aegis-runner.conf
systemctl daemon-reload
