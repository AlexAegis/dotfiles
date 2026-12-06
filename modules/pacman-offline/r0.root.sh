#!/bin/sh

set -e

units=/etc/systemd/system

rm -f /etc/pacman.d/hooks/pacman-offline-schedule.hook
[ ! -e "$units/pacman-offline-schedule.timer" ] ||
	systemctl disable --now pacman-offline-schedule.timer
[ ! -e "$units/pacman-offline-schedule.service" ] ||
	systemctl stop pacman-offline-schedule.service
if [ -e /usr/bin/pacman-offline ] &&
	{ [ "$(readlink /system-update 2>/dev/null)" = /var/cache/pacman/pkg ] ||
		{ [ ! -e /system-update ] && [ ! -L /system-update ] &&
			{ [ -e /run/systemd/system/systemd-reboot.service ] ||
				[ -L /run/systemd/system/systemd-reboot.service ] ||
				[ -e /run/systemd/system/systemd-poweroff.service ] ||
				[ -L /run/systemd/system/systemd-poweroff.service ]; }; }; }; then
	bash /usr/bin/pacman-offline -a
fi
sed -i '\|^Include = /etc/pacman.d/offline.conf$|d' /etc/pacman.conf
if ! pacman -Q pacman-offline >/dev/null 2>&1; then
	rm -f /etc/pacman.d/offline.conf /etc/pacman.d/hooks/99-pacman-offline.hook
fi
rm -f /usr/local/bin/pacman-offline-schedule /usr/local/bin/pacman-idle-wait \
	"$units/pacman-offline-schedule.service" \
	"$units/pacman-offline-schedule.timer" \
	"$units/pacman-offline.service.d/run-with-bash.conf" \
	"$units/pacman-offline.service.d/network.conf" \
	"$units/pacman-offline-done-reboot.service.d/full-reboot.conf"
for d in "$units/pacman-offline.service.d" \
	"$units/pacman-offline-done-reboot.service.d"; do
	[ ! -d "$d" ] || rmdir --ignore-fail-on-non-empty "$d"
done
systemctl daemon-reload
