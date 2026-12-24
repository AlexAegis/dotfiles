#!/bin/sh

if ! [ -x /usr/bin/codex ]; then
	printf 'Not installed: /usr/bin/codex\n' >&2
	exit 1
fi

settings=$PONT_MODULES_HOME/ai-prompts/system/program-settings.sh
[ ! -f "$settings" ] || "$settings" codex
