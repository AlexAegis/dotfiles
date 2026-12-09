#!/bin/sh

set -e

units=/etc/systemd/system

cp ./resources/offline.conf /etc/pacman.d/offline.conf
grep -qx 'Include = /etc/pacman.d/offline.conf' /etc/pacman.conf ||
	sed -i '/^\[options\]$/a Include = /etc/pacman.d/offline.conf' /etc/pacman.conf

mkdir -p /etc/pacman.d/hooks
ln -sfT /dev/null /etc/pacman.d/hooks/99-pacman-offline.hook
cp ./resources/pacman-offline-schedule.hook /etc/pacman.d/hooks/

install -D -m 755 ./resources/pacman-offline-schedule ./resources/pacman-idle-wait -t /usr/local/bin
cp ./resources/pacman-offline-schedule.service ./resources/pacman-offline-schedule.timer "$units/"

mkdir -p "$units/pacman-offline.service.d" "$units/pacman-offline-done-reboot.service.d"
cp ./resources/run-with-bash.conf ./resources/network.conf "$units/pacman-offline.service.d/"
cp ./resources/full-reboot.conf "$units/pacman-offline-done-reboot.service.d/"
systemctl daemon-reload
systemctl enable --now pacman-offline-schedule.timer
systemctl start --no-block pacman-offline-schedule.service
