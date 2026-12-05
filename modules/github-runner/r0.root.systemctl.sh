#!/bin/sh
set -eu

systemctl disable --now aegis-runner.service 2>/dev/null || true
systemctl stop 'aegis-runner-vm@*.service' 2>/dev/null || true
systemctl disable --now aegis-runner-image-refresh.timer 2>/dev/null || true
systemctl stop aegis-runner-image-refresh.service 2>/dev/null || true
systemctl disable --now aegis-runner-firewall.service 2>/dev/null || true
