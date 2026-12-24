#!/bin/sh

set -eu

work=/home/agent/.local/state/agent-work
units=/etc/systemd/system
mount_unit=$(systemd-escape --path --suffix=mount "$work/ram")

runuser -u agent -- mkdir -p "$work"
install -D -m 644 ./resources/zram-generator.conf \
	/etc/systemd/zram-generator.conf.d/50-agent-disk-writes.conf
install -D -m 644 ./resources/mount.conf \
	"$units/$mount_unit.d/50-agent-disk-writes.conf"
install -D -m 644 -t "$units" ./resources/agent-disk-writes.service \
	./resources/agent-disk-writes.timer
install -D -m 755 ./resources/keep-room.sh \
	/usr/local/libexec/agent-disk-writes/keep-room.sh
systemctl daemon-reload
systemctl enable --now agent-disk-writes.timer
