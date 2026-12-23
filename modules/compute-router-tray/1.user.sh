#!/bin/sh

root="$XDG_DATA_HOME/compute-router-tray"
PATH="$root/bin:$PATH" cargo install --locked --force \
	--path ../compute-router/crates/compute_router_tray \
	--target-dir "$XDG_CACHE_HOME/compute-router-tray/target" \
	--root "$root"
