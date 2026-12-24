#!/bin/sh

set -e

if [ -x "$XDG_BIN_HOME/uv" ] && [ -e "$XDG_CONFIG_HOME/uv/uv-receipt.json" ]; then
	"$XDG_BIN_HOME/uv" self update
fi

# shellcheck disable=SC1091
. ./2.user.sh
uv python upgrade
uv tool upgrade --all
