#!/bin/sh
set -eu

rm -f /usr/local/bin/aegis-full-check \
	/etc/tmpfiles.d/aegis-full-check.conf \
	/run/aegis-full-check/lock
[ ! -d /run/aegis-full-check ] || rmdir /run/aegis-full-check
