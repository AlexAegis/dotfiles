#!/bin/sh

set -e

BETTER_BLUR_DX_DIR="${XDG_DATA_HOME:?}/kwin-effects-better-blur-dx"
STATE_DIR="/var/lib/kwin-better-blur-dx"
SRC_DIR="$STATE_DIR/src"
BUILD_USER="kwin-better-blur-dx"

if ! [ -d "$BETTER_BLUR_DX_DIR/.git" ]; then
	printf '%s\n' "kwin-better-blur-dx: no clone at $BETTER_BLUR_DX_DIR" >&2
	exit 1
fi

SRC_OWNER="${SUDO_USER:-$(stat -c '%U' "$BETTER_BLUR_DX_DIR")}"
if [ -z "$SRC_OWNER" ]; then
	printf '%s\n' "kwin-better-blur-dx: cannot find clone owner" >&2
	exit 1
fi

if ! id -u "$BUILD_USER" >/dev/null 2>&1; then
	useradd -r -s /usr/bin/nologin -d /nonexistent "$BUILD_USER"
fi

if [ "$(id -u "$BUILD_USER")" = "0" ]; then
	printf '%s\n' "kwin-better-blur-dx: build user must not be root" >&2
	exit 1
fi

quote_sh() {
	printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"
}

stage_dir=""
archive_file=""
conf_tmp=""

cleanup() {
	[ -z "$stage_dir" ] || rm -rf -- "$stage_dir"
	[ -z "$archive_file" ] || rm -f -- "$archive_file"
	[ -z "$conf_tmp" ] || rm -f -- "$conf_tmp"
}

trap 'trap "" HUP INT TERM; cleanup' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

mkdir -p "$STATE_DIR"
chown root:root "$STATE_DIR"
chmod a-s,u=rwx,go=rx "$STATE_DIR"

stage_dir="$(mktemp -d "$STATE_DIR/stage.XXXXXX")"
archive_file="$(mktemp "$STATE_DIR/archive.XXXXXX")"
conf_tmp="$(mktemp "$STATE_DIR/conf.XXXXXX")"

runuser -u "$SRC_OWNER" -- \
	git -C "$BETTER_BLUR_DX_DIR" archive --format=tar HEAD >"$archive_file"
tar -xf "$archive_file" -C "$stage_dir" --no-same-owner --no-same-permissions
chown -hR root:root "$stage_dir"
find "$stage_dir" -mindepth 1 ! -type l -exec chmod -- a-s,u=rwX,go=rX {} +
chmod a-s,u=rwx,go=rx "$stage_dir"

rm -rf -- "$SRC_DIR"
mv -- "$stage_dir" "$SRC_DIR"
stage_dir=""

{
	printf 'BETTER_BLUR_DX_SRC_DIR=%s\n' "$(quote_sh "$SRC_DIR")"
	printf 'BETTER_BLUR_DX_BUILD_USER=%s\n' "$(quote_sh "$BUILD_USER")"
} >"$conf_tmp"
install -Dm 644 -o root -g root "$conf_tmp" /etc/kwin-better-blur-dx.conf

install -Dm 755 -o root -g root "./resources/kwin-better-blur-dx-rebuild" \
	"/usr/local/bin/kwin-better-blur-dx-rebuild"

mkdir -p /etc/pacman.d/hooks/

# ? This hook recompiles the effect whenever KWin is upgraded, it links
# ? against KWin internals so it breaks on every KWin update otherwise
install -Dm 644 -o root -g root "./resources/hooks/90-kwin-better-blur-dx.hook" \
	"/etc/pacman.d/hooks/90-kwin-better-blur-dx.hook"

/usr/local/bin/kwin-better-blur-dx-rebuild
