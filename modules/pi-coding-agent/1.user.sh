#!/bin/sh

if ! [ -x /usr/bin/pi ]; then
	printf 'Not installed: /usr/bin/pi\n' >&2
	exit 1
fi

settings=$PONT_MODULES_HOME/ai-prompts/system/program-settings.sh
[ ! -f "$settings" ] || "$settings" pi
