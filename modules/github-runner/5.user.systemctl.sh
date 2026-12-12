#!/bin/sh
set -eu

systemctl --user daemon-reload
systemctl --user enable aegis-runner-tray.service
if systemctl --user is-active --quiet graphical-session.target; then
	systemctl --user restart aegis-runner-tray.service
fi
