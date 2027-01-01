#!/bin/sh

uid=$(id -u agent) || exit 1
for folder in "/etc/systemd/system/user@$uid.service.d" \
	/etc/systemd/system/container-shell@.service.d; do
	rm -f "$folder/50-agent-oom-score.conf" || exit 1
	rmdir "$folder" 2>/dev/null || :
done
systemctl daemon-reload
