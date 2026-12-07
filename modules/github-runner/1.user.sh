#!/bin/sh
set -eu

root="$XDG_DATA_HOME/github-runner"
PATH="$root/bin:$PATH" cargo install --locked --force \
	--path ./github-runner \
	--target-dir "$XDG_CACHE_HOME/github-runner/target" \
	--root "$root"
