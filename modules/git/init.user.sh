#!/bin/sh

mkdir -p "${XDG_CONFIG_HOME:?}/git/gitconfig.d"

if ! [ -w ./XDG_CONFIG_HOME.git/git ]; then
	touch "${HOME:?}/.gitconfig"
elif [ -f "${HOME:?}/.gitconfig" ] && [ ! -L "$HOME/.gitconfig" ]; then
	mv -- "$HOME/.gitconfig" "$HOME/.gitconfig.bak.$(date +%Y%m%d%H%M%S).$$"
elif [ -L "$HOME/.gitconfig" ]; then
	rm -f -- "$HOME/.gitconfig"
fi
