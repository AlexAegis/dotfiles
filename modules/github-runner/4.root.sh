#!/bin/sh
set -eu

if [ ! -t 0 ] || [ "${AEGIS_RUNNER_SKIP_SETUP:-0}" = 1 ]; then
	exec /usr/local/libexec/aegis-runner/aegis-runner setup --non-interactive
fi
exec /usr/local/libexec/aegis-runner/aegis-runner setup
