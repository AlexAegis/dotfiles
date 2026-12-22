#!/bin/sh
set -eu

systemctl --user daemon-reload
systemctl --user enable aegis-runner-tray.service
if systemctl --user is-active --quiet graphical-session.target; then
	systemctl --user reset-failed aegis-runner-tray.service 2>/dev/null || :
	systemctl --user restart aegis-runner-tray.service
fi
