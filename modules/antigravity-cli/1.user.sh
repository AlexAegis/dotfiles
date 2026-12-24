#!/bin/sh

if ! [ -x /usr/bin/agy ]; then
	printf 'Not installed: /usr/bin/agy\n' >&2
	exit 1
fi

settings=$PONT_MODULES_HOME/ai-prompts/system/program-settings.sh
[ ! -f "$settings" ] || "$settings" agy
