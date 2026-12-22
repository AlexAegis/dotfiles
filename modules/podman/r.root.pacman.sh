#!/bin/sh

set -e

if [ "$(pacman -Qq podman 2>/dev/null)" = podman ]; then
	pacman -R --noconfirm podman
fi

if [ "$(pacman -Qq crun 2>/dev/null)" = crun ]; then
	pacman -D --asdeps crun
	if pacman -Qdtq crun >/dev/null 2>&1; then
		pacman -R --noconfirm crun
	fi
fi
