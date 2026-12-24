#!/bin/sh

drive=/home/agent/.local/state/agent-work/ram
config=/etc/systemd/zram-generator.conf.d/50-agent-disk-writes.conf
units=/etc/systemd/system
mount_unit=$(systemd-escape --path --suffix=mount "$drive") || exit 1

if [ -e "$units/agent-disk-writes.timer" ]; then
	systemctl disable --now agent-disk-writes.timer &&
		systemctl stop agent-disk-writes.service || exit 1
fi
if findmnt --mountpoint "$drive" >/dev/null; then
	runuser -u agent -- rm -f "$drive/has-room"
	if ! systemctl stop "$mount_unit"; then
		fuser -vm "$drive"
		exit 1
	fi
fi
if [ -e "$config" ] && [ -e /sys/block/zram0/disksize ]; then
	systemctl stop systemd-zram-setup@zram0.service
	udevadm settle
	if [ "$(cat /sys/block/zram0/disksize)" != 0 ] &&
		! echo 1 >/sys/block/zram0/reset; then
		grep -l /dev/zram0 /proc/[0-9]*/mountinfo 2>/dev/null |
			sed 's#/mountinfo$##; s#.*/##' | xargs -r ps -o user,pid,comm -p
		exit 1
	fi
	systemctl reset-failed systemd-zram-setup@zram0.service
fi
rm -f "$config" "$units/$mount_unit.d/50-agent-disk-writes.conf" \
	"$units/agent-disk-writes.service" "$units/agent-disk-writes.timer" \
	/usr/local/libexec/agent-disk-writes/keep-room.sh || exit 1
rmdir "${config%/*}" "$units/$mount_unit.d" \
	/usr/local/libexec/agent-disk-writes 2>/dev/null
systemctl daemon-reload
