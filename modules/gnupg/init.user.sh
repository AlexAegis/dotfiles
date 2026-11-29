#!/bin/sh

mkdir -p "${XDG_CONFIG_HOME:?}/gnupg"
chmod 700 "$XDG_CONFIG_HOME/gnupg"

if [ -d "${HOME:?}/.gnupg" ] && [ ! -L "$HOME/.gnupg" ]; then
	mkdir -p "${XDG_CACHE_HOME:?}" &&
		mv -- "$HOME/.gnupg" "$XDG_CACHE_HOME/gnupgbak.$(date +%Y%m%d%H%M%S).$$"
fi
