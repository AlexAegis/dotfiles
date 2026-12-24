#!/bin/sh
set -eu

install -Dm 0755 ./resources/aegis-full-check \
	/usr/local/bin/aegis-full-check
install -Dm 0644 ./resources/tmpfiles.conf \
	/etc/tmpfiles.d/aegis-full-check.conf
systemd-tmpfiles --create /etc/tmpfiles.d/aegis-full-check.conf
