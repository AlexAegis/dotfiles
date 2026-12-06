#!/bin/sh

set -e

pacman -Q pacman-offline >/dev/null 2>&1 || exit 1

units=/etc/systemd/system

install -D -m 644 ./resources/offline.conf /etc/pacman.d/offline.conf
grep -qxF 'Include = /etc/pacman.d/offline.conf' /etc/pacman.conf ||
	sed -i '/^\[options\][[:space:]]*$/a Include = /etc/pacman.d/offline.conf' /etc/pacman.conf
grep -qxF 'Include = /etc/pacman.d/offline.conf' /etc/pacman.conf

install -D -m 644 ./resources/pacman-offline-schedule.hook /etc/pacman.d/hooks/pacman-offline-schedule.hook
ln -sfT /dev/null /etc/pacman.d/hooks/99-pacman-offline.hook

install -D -m 755 ./resources/pacman-offline-schedule ./resources/pacman-idle-wait -t /usr/local/bin
install -D -m 644 ./resources/pacman-offline-schedule.service ./resources/pacman-offline-schedule.timer -t "$units"

install -D -m 644 ./resources/run-with-bash.conf ./resources/network.conf -t "$units/pacman-offline.service.d"
install -D -m 644 ./resources/full-reboot.conf "$units/pacman-offline-done-reboot.service.d/full-reboot.conf"
systemctl daemon-reload
systemctl enable --now pacman-offline-schedule.timer
systemctl start --no-block pacman-offline-schedule.service
