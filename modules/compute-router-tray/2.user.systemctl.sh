#!/bin/sh
set -eu

[ -x "$XDG_DATA_HOME/compute-router-tray/bin/compute-router-tray" ] || exit 1
systemctl --user daemon-reload
systemctl --user enable compute-router-tray.service
if systemctl --user is-active --quiet graphical-session.target; then
	systemctl --user reset-failed compute-router-tray.service 2>/dev/null || :
	systemctl --user restart compute-router-tray.service
fi
