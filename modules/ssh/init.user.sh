#!/bin/sh

mkdir -p "${HOME:?}/.ssh/config.d"

if [ -f "$HOME/.ssh/config" ] && [ ! -L "$HOME/.ssh/config" ]; then
	mv -- "$HOME/.ssh/config" "$HOME/.ssh/config.bak.$(date +%Y%m%d%H%M%S).$$"
fi
