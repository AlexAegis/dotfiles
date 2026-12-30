#!/bin/sh
set -eu

: "${XDG_DATA_HOME:?XDG_DATA_HOME is empty or unset}"
data_home=$XDG_DATA_HOME
while [ "$data_home" != / ] && [ "${data_home%/}" != "$data_home" ]; do
	data_home=${data_home%/}
done
bin="$data_home/compute-router-tray/bin"
for name in compute-router-tray model-manager model-manager-window; do
	[ -f "$bin/$name" ] && [ -x "$bin/$name" ] || exit 1
done
systemctl --user daemon-reload
systemctl --user enable compute-router-tray.service
if systemctl --user is-active --quiet graphical-session.target; then
	systemctl --user reset-failed compute-router-tray.service 2>/dev/null || :
	systemctl --user restart compute-router-tray.service
fi
