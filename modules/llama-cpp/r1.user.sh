#!/bin/sh
set -eu

script_dir=$(dirname -- "$0")
case "$script_dir" in
	/*) module_dir=$(CDPATH='' cd -- "$script_dir" && pwd) ;;
	*) module_dir=$(CDPATH='' cd -- "./$script_dir" && pwd) ;;
esac

# shellcheck source=modules/llama-cpp/resources/lib.sh
. "$module_dir/resources/lib.sh"

cache_home=$(resolve_xdg_dir "${XDG_CACHE_HOME:-}" XDG_CACHE_HOME "${HOME:-}" .cache)
data_home=$(resolve_xdg_dir "${XDG_DATA_HOME:-}" XDG_DATA_HOME "${HOME:-}" .local/share)
require_not_symlink "XDG_CACHE_HOME" "$cache_home"
require_not_symlink "XDG_DATA_HOME" "$data_home"

cache_root="$cache_home/llama-cpp"
data_dir="$data_home/llama-cpp"
require_dir_or_absent "cache dir" "$cache_root"
require_dir_or_absent "data dir" "$data_dir"
require_dir_or_absent "data bin dir" "$data_dir/bin"
require_regular_or_absent "staged binary" "$data_dir/bin/llama-server"
require_dir_or_absent "source dir" "$cache_root/src"
require_dir_or_absent "build dir" "$cache_root/build"
require_regular_or_absent "build lock" "$cache_root/build.lock"
require_regular_or_absent "build stamp" "$cache_root/build.stamp"

locked=0
if [ -d "$cache_root" ]; then
	acquire_build_lock "$cache_root"
	locked=1
fi

if command -v timelock >/dev/null 2>&1; then
	timelock -u llama_cpp >/dev/null 2>&1 9>&- || true
fi

if [ -d "$data_dir" ]; then
	rm -f -- "$data_dir/bin/llama-server" "$data_dir/bin"/.llama-server.*
	rmdir -- "$data_dir/bin" 2>/dev/null || true
	rmdir -- "$data_dir" 2>/dev/null || true
fi

if [ "$locked" -eq 1 ]; then
	if [ -d "$cache_root" ]; then
		rm -rf -- "$cache_root/src" "$cache_root/build" \
			"$cache_root"/.llama-src.* "$cache_root"/.nvcc-probe.*
		rm -f -- "$cache_root/build.stamp" "$cache_root"/.build.stamp.*
		rm -f -- "$cache_root/build.lock"
	fi
	exec 9>&-
	rmdir -- "$cache_root" 2>/dev/null || true
fi
