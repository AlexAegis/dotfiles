#!/bin/sh

set -e

units=/etc/systemd/system

rm -f /etc/pacman.d/hooks/pacman-offline-schedule.hook
[ ! -e "$units/pacman-offline-schedule.timer" ] ||
	systemctl disable --now pacman-offline-schedule.timer
[ ! -e "$units/pacman-offline-schedule.service" ] ||
	systemctl stop pacman-offline-schedule.service
if [ -e /usr/bin/pacman-offline ] &&
	{ [ "$(readlink /system-update)" = /var/cache/pacman/pkg ] ||
		{ [ ! -e /system-update ] && [ ! -L /system-update ]; }; }; then
	bash /usr/bin/pacman-offline -a
fi
sed -i '\|^Include = /etc/pacman.d/offline.conf$|d' /etc/pacman.conf
rm -f /usr/local/bin/pacman-offline-schedule /usr/local/bin/pacman-idle-wait \
	"$units/pacman-offline-schedule.service" \
	"$units/pacman-offline-schedule.timer" \
	"$units/pacman-offline.service.d/run-with-bash.conf" \
	"$units/pacman-offline.service.d/network.conf" \
	"$units/pacman-offline-done-reboot.service.d/full-reboot.conf"
rmdir --ignore-fail-on-non-empty \
	"$units/pacman-offline.service.d" \
	"$units/pacman-offline-done-reboot.service.d"
systemctl daemon-reload
