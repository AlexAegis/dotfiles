#!/bin/sh

rm -rf -- "${HOME:?}/.zshenv"
rm -rf -- "${ZDOTDIR:?}"/.zcompdump*
rm -rf -- "${XDG_CONFIG_HOME:?}/zsh"
rm -rf -- "${XDG_CACHE_HOME:?}"/p10k*
rm -rf -- "${XDG_CACHE_HOME:?}/oh-my-zsh"
rm -rf -- "${ANTIDOTE_CACHE_DIR:?}"
rm -rf -- "${ANTIDOTE_DIR:?}"
