# shellcheck shell=sh
# shellcheck disable=SC2034

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd) || exit 1
disk_writes_module=$repo_root/modules/agent-disk-writes
work_path=/home/agent/.local/state/agent-work
drive_path=$work_path/ram
failures=0
started=

scratch=$(mktemp -d) && scratch=$(cd -P -- "$scratch" && pwd -P) || exit 1
trap 'trap "" HUP INT TERM; clean_up' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM
stubs=$scratch/stubs
calls=$scratch/calls
mkdir -p "$stubs" || exit 1

clean_up() {
	for process in $started; do
		kill "$process" 2>/dev/null
	done
	chmod -R u+rwx -- "${scratch:?}"
	rm -rf -- "${scratch:?}"
}

check() {
	name=$1
	shift
	if "$@"; then
		printf 'ok: %s\n' "$name"
	else
		printf 'FAIL: %s\n' "$name"
		failures=$((failures + 1))
	fi
}

names_in() {
	find "$1" -mindepth 1 -maxdepth 1 -printf '%f\n' | LC_ALL=C sort |
		tr '\n' ' '
}

is_missing() {
	[ ! -e "$1" ] && [ ! -L "$1" ]
}

make_stub() {
	{
		printf '#!/bin/sh\n'
		cat
	} >"$stubs/$1" || exit 1
	chmod +x "$stubs/$1" || exit 1
}

finish_tests() {
	[ "$failures" -eq 0 ] && exit 0
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
