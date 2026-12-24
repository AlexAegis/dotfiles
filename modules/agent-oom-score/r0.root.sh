#!/bin/sh

uid=$(id -u agent) || exit 1
folder="/etc/systemd/system/user@$uid.service.d"
rm -f "$folder/50-agent-oom-score.conf" || exit 1
rmdir "$folder" 2>/dev/null || :
systemctl daemon-reload
