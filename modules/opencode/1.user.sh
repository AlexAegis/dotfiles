#!/bin/sh

if ! [ -x /usr/bin/opencode ]; then
	printf 'Not installed: /usr/bin/opencode\n' >&2
	exit 1
fi

settings=$PONT_MODULES_HOME/ai-prompts/system/program-settings.sh
[ ! -f "$settings" ] || "$settings" opencode
