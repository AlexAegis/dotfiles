#!/bin/sh
set -eu

systemctl --user disable --now aegis-runner-tray.service 2>/dev/null || true
