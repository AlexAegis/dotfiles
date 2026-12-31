#!/bin/sh

folder=/etc/systemd/system/user.slice.d
rm -f "$folder/50-swap-in-ram.conf" || exit 1
rmdir "$folder" 2>/dev/null || :
systemctl daemon-reload
