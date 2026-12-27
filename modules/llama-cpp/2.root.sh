#!/bin/sh
set -eu

data_home=${XDG_DATA_HOME:-}
nl=$(printf '\nX')
nl=${nl%X}
case "$data_home" in
	*"$nl"* | '' | [!/]* | *//*)
		printf 'llama-cpp: invalid XDG_DATA_HOME: %s\n' "$data_home" >&2
		exit 1
		;;
esac
if printf '%s\n' "$data_home" | LC_ALL=C grep -q '[[:cntrl:]]'; then
	printf 'llama-cpp: invalid XDG_DATA_HOME: %s\n' "$data_home" >&2
	exit 1
fi
while [ "$data_home" != / ]; do
	case "$data_home" in
		*/) data_home=${data_home%/} ;;
		*) break ;;
	esac
done
case "$data_home" in
	'' | / | */. | */./* | */.. | */../*)
		printf 'llama-cpp: invalid XDG_DATA_HOME: %s\n' "$data_home" >&2
		exit 1
		;;
esac

data_root="$data_home/llama-cpp"
bin_dir="$data_root/bin"
staged="$bin_dir/llama-server"
target=/usr/local/bin/llama-server
target_dir=$(dirname -- "$target")

for p in "$data_home" "$data_root" "$bin_dir" "$staged"; do
	if [ -L "$p" ]; then
		printf 'llama-cpp: refusing symlink: %s\n' "$p" >&2
		exit 1
	fi
done

if [ ! -f "$staged" ] || [ ! -x "$staged" ]; then
	printf 'llama-cpp: missing or non-executable staged binary: %s\n' "$staged" >&2
	exit 1
fi

expected_owner=${SUDO_USER:-$(id -un)}
actual_owner=$(stat -c '%U' -- "$staged")
if [ "$actual_owner" != "$expected_owner" ]; then
	printf 'llama-cpp: refusing staged binary owned by %s (expected %s): %s\n' \
		"$actual_owner" "$expected_owner" "$staged" >&2
	exit 1
fi

if [ ! -L "$target" ] && [ -d "$target" ]; then
	printf 'llama-cpp: target is a directory: %s\n' "$target" >&2
	exit 1
fi

tmp_target=''
cleanup() {
	[ -z "$tmp_target" ] || rm -f -- "$tmp_target"
}
trap 'trap "" HUP INT TERM; cleanup' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

(umask 022 && mkdir -p -- "$target_dir")
tmp_target=$(mktemp "$target_dir/.llama-server.XXXXXX")

if [ "$(id -u)" -eq 0 ] && [ -n "${SUDO_USER:-}" ]; then
	runuser -u "$expected_owner" -- cat -- "$staged" >"$tmp_target"
else
	cat -- "$staged" >"$tmp_target"
fi

if [ ! -s "$tmp_target" ]; then
	printf 'llama-cpp: staged binary copied empty: %s\n' "$staged" >&2
	exit 1
fi

chown root:root -- "$tmp_target"
chmod 0755 -- "$tmp_target"
mv -fT -- "$tmp_target" "$target"
tmp_target=''
