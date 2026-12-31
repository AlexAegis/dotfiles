#!/bin/sh

drop_in=/etc/systemd/system/user.slice.d/50-swap-in-ram.conf
[ -r ./resources/swap-in-ram.conf ] || exit 1
if ! install -D -m 644 ./resources/swap-in-ram.conf "$drop_in" ||
	! systemctl daemon-reload ||
	! grep -qx 0 /sys/fs/cgroup/user.slice/memory.zswap.writeback; then
	printf 'Swap in RAM not applied to user.slice\n' >&2
	rm -f "$drop_in"
	rmdir "${drop_in%/*}" 2>/dev/null
	systemctl daemon-reload
	exit 1
fi
