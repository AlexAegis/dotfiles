#!/bin/sh

drive=/home/agent/.local/state/agent-work/ram
gib_in_kib=1048576
newline='
'

remove() {
	rm -rf --one-file-system --preserve-root=all -- "$1" 2>/dev/null
}

delete() {
	remove "$1" && return
	find "$1" -xdev -type d ! -perm -700 -exec chmod u+rwx {} \; 2>/dev/null
	remove "$1" || printf 'Not deleted: %s\n' "$1" >&2
}

delete_unused() {
	used=$newline$(perl -e '
		for (glob "/proc/[0-9]*/{cwd,exe,fd/*}") {
			$target = readlink;
			print "$target\n" if index($target, "$ARGV[0]/") == 0;
		}' "$drive")$newline || return

	while IFS= read -r entry; do
		case $used in
			*"$newline$entry$newline"* | *"$newline$entry/"*) continue ;;
		esac
		changed=$(find "$entry" -xdev -cmin -180 -print -quit -o \
			-type d ! -perm -500 -exec chmod u+rx {} \; 2>/dev/null) || continue
		[ "$changed" ] || delete "$entry"
	done
}

[ "$(findmnt -f -n -o SOURCE --mountpoint "$drive")" = /dev/zram0 ] || exit 0

set -- "$drive"
[ ! -d "$drive/tmp" ] || set -- "$@" "$drive/tmp"
old=$(find "$@" -mindepth 1 -maxdepth 1 -cmin +180 \
	! -path "$drive/tmp" ! -path "$drive/.cargo" ! -name "*$newline*" \
	2>/dev/null) || old=
[ -z "$old" ] || printf '%s\n' "$old" | delete_unused

mkdir -p "$drive/tmp" "$drive/.cargo" || exit 1
[ -s "$drive/.cargo/config.toml" ] ||
	printf '[env]\nTMPDIR = { value = "%s/tmp", force = true }\n' "$drive" \
		>"$drive/.cargo/config.toml" || exit 1

young=$(stat -c %W "$drive"/*/ 2>/dev/null |
	awk -v since="$(($(date +%s) - 900))" '$1 > since' | wc -l)
free=$(df -k --output=avail "$drive" | sed -n 2p)
read -r _ _ in_ram _ </sys/block/zram0/mm_stat || exit 1
available=$(sed -n 's/^MemAvailable: *\([0-9]*\) kB$/\1/p' /proc/meminfo)

if [ "$free" -ge "$(((8 + young) * gib_in_kib))" ] &&
	[ "$in_ram" -lt "$((10 * gib_in_kib * 1024))" ] &&
	[ "$available" -ge "$((12 * gib_in_kib))" ]; then
	touch "$drive/has-room"
else
	rm -f "$drive/has-room"
fi
