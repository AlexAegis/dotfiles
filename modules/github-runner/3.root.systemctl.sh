#!/bin/sh
set -eu

systemctl enable aegis-runner-firewall.service
systemctl reload-or-restart aegis-runner-firewall.service
systemctl enable --now aegis-runner-image-refresh.timer
