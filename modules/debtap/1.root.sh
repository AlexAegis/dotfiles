#!/bin/sh

set -e

src="${XDG_DATA_HOME:?}/debtap/debtap"

if ! [ -f "$src" ] || [ -L "$src" ]; then
	printf '%s\n' "debtap: missing regular file at $src" >&2
	exit 1
fi

if [ -L /usr/bin/debtap ]; then
	rm -f -- /usr/bin/debtap
fi

install -Dm 755 -o root -g root "$src" /usr/local/bin/debtap

/usr/local/bin/debtap -u
