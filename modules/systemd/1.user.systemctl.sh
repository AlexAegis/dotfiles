#!/bin/sh
set -eu

systemctl --user daemon-reload
systemctl --user enable user-service-watcher.service \
	environment-watcher.service \
	daemon-reload.service
systemctl --user try-restart user-service-watcher.service \
	environment-watcher.service
