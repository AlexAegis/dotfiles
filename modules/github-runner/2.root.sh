#!/bin/sh
set -eu

bin_dir="${XDG_DATA_HOME:?}/github-runner/bin"
owner_rule=$(sh ./resources/render-owner-rule.sh)

install -Dm 0755 "$bin_dir/aegis-runner" \
	/usr/local/libexec/aegis-runner/aegis-runner
install -Dm 0755 "$bin_dir/aegis-runner-vm-launch" \
	/usr/local/libexec/aegis-runner/aegis-runner-vm-launch
mkdir -p /usr/local/bin
ln -sfn /usr/local/libexec/aegis-runner/aegis-runner \
	/usr/local/bin/aegis-runner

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
sh ./resources/migrate-config.sh /etc/aegis-runner/config.toml \
	/etc/aegis-runner/config.toml.example
install -Dm 0644 ./resources/config.toml.example \
	/etc/aegis-runner/config.toml.example
install -Dm 0644 ./resources/setup-defaults.toml \
	/etc/aegis-runner/setup-defaults.toml
if [ ! -e /etc/aegis-runner/vm.env ]; then
	install -Dm 0644 ./resources/vm.env.example /etc/aegis-runner/vm.env
fi

install -Dm 0644 ./resources/sysusers.conf \
	/etc/sysusers.d/aegis-runner.conf
install -Dm 0644 ./resources/tmpfiles.conf \
	/etc/tmpfiles.d/aegis-runner.conf
install -Dm 0644 ./resources/50-aegis-runner.rules \
	/etc/polkit-1/rules.d/50-aegis-runner.rules
install -Dm 0644 ./resources/50-aegis-runner.rules \
	/usr/local/share/aegis-runner/50-aegis-runner.rules
for owner_rule_file in /etc/polkit-1/rules.d/51-aegis-runner-owner.rules \
	/usr/local/share/aegis-runner/51-aegis-runner-owner.rules; do
	if [ -n "$owner_rule" ]; then
		printf '%s\n' "$owner_rule" | install -Dm 0644 /dev/stdin "$owner_rule_file"
	else
		rm -f "$owner_rule_file"
	fi
done

install -Dm 0644 ./resources/aegis-runner.service \
	/etc/systemd/system/aegis-runner.service
install -Dm 0644 ./resources/aegis-runner-vm@.service \
	/etc/systemd/system/aegis-runner-vm@.service
install -Dm 0644 ./resources/aegis-runner-firewall.service \
	/etc/systemd/system/aegis-runner-firewall.service
install -Dm 0644 ./resources/aegis-runner-vm.slice \
	/etc/systemd/system/aegis-runner-vm.slice
install -Dm 0644 ./resources/aegis.slice.d/50-aegis-runner.conf \
	/etc/systemd/system/aegis.slice.d/50-aegis-runner.conf
install -Dm 0644 ./resources/aegis-runner-image-refresh.service \
	/etc/systemd/system/aegis-runner-image-refresh.service
install -Dm 0644 ./resources/aegis-runner-image-refresh.timer \
	/etc/systemd/system/aegis-runner-image-refresh.timer

systemd-sysusers /etc/sysusers.d/aegis-runner.conf
systemd-tmpfiles --create /etc/tmpfiles.d/aegis-runner.conf
systemctl daemon-reload
