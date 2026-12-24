#!/bin/sh

[ -e /etc/systemd/zram-generator.conf.d/50-agent-disk-writes.conf ] ||
	pacman -R --noconfirm zram-generator
