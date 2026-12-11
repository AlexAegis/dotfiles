#!/bin/sh
set -eu
LC_ALL=C

owner=${SUDO_USER:-$(id -un)}

case $owner in
	root)
		exit 0
		;;
	'' | [!a-z_]* | *[!a-z0-9_-]*)
		printf 'render-owner-rule: refused user name: %s\n' "$owner" >&2
		exit 1
		;;
esac

sed "s/@OWNER@/$owner/g" "$(dirname "$0")/51-aegis-runner-owner.rules.in"
