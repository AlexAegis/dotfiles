#!/bin/sh

uid=$(id -u agent) || exit 1
drop_in="/etc/systemd/system/user@$uid.service.d/50-agent-oom-score.conf"
[ -r ./resources/agent-oom-score.conf ] || exit 1
if ! install -D -m 644 ./resources/agent-oom-score.conf "$drop_in" ||
	! systemctl daemon-reload; then
	rm -f "$drop_in"
	rmdir "${drop_in%/*}" 2>/dev/null
	exit 1
fi
