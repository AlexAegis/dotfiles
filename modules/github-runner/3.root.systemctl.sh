#!/bin/sh
set -eu

systemctl enable aegis-runner-firewall.service
systemctl reload-or-restart aegis-runner-firewall.service
systemctl enable --now aegis-runner-image-refresh.timer
if systemctl is-enabled --quiet aegis-runner.service 2>/dev/null ||
	systemctl is-active --quiet aegis-runner.service 2>/dev/null; then
	systemctl reset-failed aegis-runner.service 2>/dev/null || :
	systemctl restart aegis-runner.service
fi
