#!/bin/sh

set -e

! pacman -Q pacman-offline >/dev/null 2>&1 || pacman -Rn --noconfirm pacman-offline
rm -f /etc/pacman.d/hooks/99-pacman-offline.hook
