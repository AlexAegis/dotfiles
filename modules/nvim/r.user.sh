#!/bin/sh

rm -rf -- "${XDG_DATA_HOME:?}/nvim/lazy" \
	"${XDG_STATE_HOME:?}/nvim/lazy" \
	"${XDG_CONFIG_HOME:?}/nvim/lazy-lock.json"
