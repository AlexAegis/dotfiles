#!/bin/sh

systemctl --user disable --now compute-router-tray.service 2>/dev/null || true
