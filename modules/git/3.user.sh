#!/bin/sh

command -v git-lfs >/dev/null 2>&1 || exit 0

if git config --global --get filter.lfs.process >/dev/null 2>&1; then
	exit 0
fi

config_file="${XDG_CONFIG_HOME:-$HOME/.config}/git/config"
if ! [ -e "$HOME/.gitconfig" ] && [ -e "$config_file" ] && ! [ -w "$config_file" ]; then
	exit 0
fi

git lfs install --skip-repo
