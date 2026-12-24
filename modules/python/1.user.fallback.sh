#!/bin/sh

installer=$(curl -LsSf https://astral.sh/uv/install.sh) || exit 1
printf '%s\n' "$installer" | UV_NO_MODIFY_PATH=1 sh
