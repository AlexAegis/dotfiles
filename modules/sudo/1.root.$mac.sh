#!/bin/sh

set -e

./resources/install-sudoer ./resources/10-wheel

target_user="${SUDO_USER:-$USER}"
if [ -z "$target_user" ]; then
	printf '%s\n' "sudo: target user for wheel group is empty" >&2
	exit 1
fi
if [ "$target_user" = "root" ]; then
	printf '%s\n' "sudo: refusing to add root to wheel" >&2
	exit 1
fi

dseditgroup -o edit -a "$target_user" -t user wheel
