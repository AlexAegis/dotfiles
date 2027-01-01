#!/bin/sh

uid=$(id -u agent) || exit 1
services="/etc/systemd/system/user@$uid.service.d"
sessions=/etc/systemd/system/container-shell@.service.d
drop_in=50-agent-oom-score.conf
[ -r ./resources/agent-oom-score.conf ] || exit 1
[ -r ./resources/agent-session-oom-score.conf ] || exit 1
if ! install -D -m 644 ./resources/agent-oom-score.conf "$services/$drop_in" ||
	! install -D -m 644 ./resources/agent-session-oom-score.conf "$sessions/$drop_in" ||
	! systemctl daemon-reload; then
	for folder in "$services" "$sessions"; do
		rm -f "$folder/$drop_in"
		rmdir "$folder" 2>/dev/null
	done
	exit 1
fi
