#!/bin/sh

root="$XDG_DATA_HOME/approval-queue"
PATH="$root/bin:$PATH" cargo install --locked --force \
	--path ./approval-queue \
	--target-dir "$XDG_CACHE_HOME/approval-queue/target" \
	--root "$root"
