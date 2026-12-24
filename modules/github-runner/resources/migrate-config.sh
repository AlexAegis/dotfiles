#!/bin/sh
set -eu

config=$1
installed_example=$2
former_default='idle_window_secs = 300'
if grep -Fqx "$former_default" "$installed_example" 2>/dev/null &&
	grep -Fqx "$former_default" "$config" 2>/dev/null; then
	sed -i --follow-symlinks "s/^$former_default\$/idle_window_secs = 30/" "$config"
	printf '%s: idle_window_secs changed from 300 to the new default 30\n' "$config"
fi
