#!/bin/sh

if ! [ -x /usr/bin/claude ]; then
	printf 'Not installed: /usr/bin/claude\n' >&2
	exit 1
fi
