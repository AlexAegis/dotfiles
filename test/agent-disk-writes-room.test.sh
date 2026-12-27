#!/bin/sh
# shellcheck source-path=SCRIPTDIR
# shellcheck disable=SC2329

# shellcheck source=agent-disk-writes-helpers.sh
. "$(dirname -- "$0")/agent-disk-writes-helpers.sh"

drive=$scratch/drive
limit=$scratch/limit
newline='
'
gib_in_kib=1048576

make_stub findmnt <<'STUB'
printf '%s\n' "$MOUNT_SOURCE"
[ "$1" = -f ] || printf '%s\n' "$MOUNT_SOURCE"
STUB
make_stub df <<'STUB'
[ "$1" = -k ] && printf 'Avail\n%s\n' "$FREE_KIB"
STUB

script_for() {
	sed -e "s#$drive_path#$drive#" -e "s#/sys/block/zram0#$scratch#" \
		-e "s#/proc/meminfo#$scratch/meminfo#" \
		-e "s#-cmin -180#-cnewer $limit#" -e "s#-cmin +180#! -cnewer $limit#" \
		-e "s#- 900#$1#" \
		"$disk_writes_module/resources/keep-room.sh"
}

keep_room_exits() {
	(cd "$start_folder" && env PATH="$stubs:$PATH" MOUNT_SOURCE="$mount_source" \
		FREE_KIB="$free_kib" sh "$script" 2>"$scratch/messages")
	[ "$?" -eq "$1" ]
}

has_room() {
	keep_room_exits 0 && [ -e "$drive/has-room" ]
}

has_no_room() {
	touch "$drive/has-room" && keep_room_exits 0 && is_missing "$drive/has-room"
}

set_memory() {
	printf '  1 2 %s 0 5 0 0 0 0\n' "$1" >"$scratch/mm_stat" &&
		printf 'MemTotal: 64000000 kB\nMemAvailable:   %s kB\nBuffers: 1 kB\n' \
			"$2" >"$scratch/meminfo"
}

new_drive() {
	rm -rf -- "${drive:?}" && mkdir "$drive"
}

is_link_to() {
	until [ "$(readlink "$1")" = "$2" ]; do
		kill -0 "$3" || return 1
	done
}

log_calls_of() {
	make_stub "$1" <<STUB
printf '$1\n' >>"$calls"
exec $(command -v "$1") "\$@"
STUB
	: >"$calls"
}

expect_all_unchanged() {
	touch -d '1 hour' "$limit"
}

expect_all_changed() {
	touch -d '1 hour ago' "$limit"
}

script=$scratch/keep-room.sh
script_for '+ 900' >"$script" || exit 1
no_folder_is_young=$script
script=$scratch/keep-room-young.sh
script_for '- 900' >"$script" || exit 1
each_folder_is_young=$script
script=$no_folder_is_young

for path in "$drive" "$scratch/mm_stat" "$scratch/meminfo" "$limit"; do
	check "script reads ${path#"$scratch/"} of the test" grep -qF "$path" "$script"
done

start_folder=/
mount_source=/dev/zram0
free_kib=$((8 * gib_in_kib))
ram_limit=$((10 * gib_in_kib * 1024))
set_memory "$((ram_limit - 1))" "$((12 * gib_in_kib))" || exit 1
expect_all_changed
new_drive || exit 1

mount_source=/dev/disk
check 'succeeds without the drive' keep_room_exits 0
check 'nothing written without the drive' [ -z "$(names_in "$drive")" ]
mount_source=
check 'succeeds without a mount' keep_room_exits 0
check 'nothing written without a mount' [ -z "$(names_in "$drive")" ]
mount_source=/dev/zram0

check 'room at each limit' has_room
free_kib=$((8 * gib_in_kib - 1))
check 'no room with less than 8 GiB free' has_no_room
free_kib=
check 'no room without a number of free space' has_no_room
free_kib=$((8 * gib_in_kib))
set_memory "$ram_limit" "$((12 * gib_in_kib))" || exit 1
check 'no room when the drive uses 10 GiB of RAM' has_no_room
set_memory "$((ram_limit - 1))" "$((12 * gib_in_kib - 1))" || exit 1
check 'no room with less than 12 GiB of available RAM' has_no_room
set_memory "$((ram_limit - 1))" '' || exit 1
check 'no room without a number of available RAM' has_no_room
set_memory "$((ram_limit - 1))" "$((12 * gib_in_kib))" || exit 1
mv "$scratch/mm_stat" "$scratch/mm_stat.kept" || exit 1
check 'fails without the RAM use of the drive' keep_room_exits 1
mv "$scratch/mm_stat.kept" "$scratch/mm_stat" || exit 1

mkdir "$drive/first" "$drive/second new" || exit 1
check 'older folders need no reserve' has_room
script=$each_folder_is_young
free_kib=$((11 * gib_in_kib))
check 'room with 1 GiB more for each young folder' has_room
free_kib=$((11 * gib_in_kib - 1))
check 'no room with less than 1 GiB more for each young folder' has_no_room
script=$no_folder_is_young
free_kib=$((8 * gib_in_kib))

check 'folder for temporary files created' [ -d "$drive/tmp" ]
check 'cargo sets the folder for temporary files' \
	[ "$(cat "$drive/.cargo/config.toml")" = "[env]
TMPDIR = { value = \"$drive/tmp\", force = true }" ]
printf '[env]\n' >"$drive/.cargo/config.toml" || exit 1
check 'succeeds with another cargo setting' keep_room_exits 0
check 'other cargo setting kept' \
	[ "$(cat "$drive/.cargo/config.toml")" = '[env]' ]

touch -d '1 day ago' "$drive/first" "$drive/tmp/copy with an old time" || exit 1
log_calls_of find
log_calls_of perl
check 'succeeds with changed entries' keep_room_exits 0
check 'changed entries cost one search and no read of the open files' \
	[ "$(cat "$calls")" = find ]
rm -- "$stubs/find" "$stubs/perl" || exit 1
check 'entry with a change and an old file time kept' [ -d "$drive/first" ]
check 'temporary file with a change and an old file time kept' \
	[ -e "$drive/tmp/copy with an old time" ]

new_drive && mkdir "$drive/stale" || exit 1
expect_all_unchanged
make_stub mkdir <<STUB
[ ! -e "$drive/stale" ] || exit 1
exec $(command -v mkdir) "\$@"
STUB
check 'frees space before creating tmp' keep_room_exits 0
check 'unused folder deleted before tmp exists' is_missing "$drive/stale"
check 'tmp created after cleanup' [ -d "$drive/tmp" ]
rm -- "$stubs/mkdir" || exit 1

new_drive || exit 1
mkdir -p "$drive/deep/a/b" "$drive/locked/inner" "$drive/unused/a/b" "$drive/tmp/unused" || exit 1
: >"$drive/deep/a/b/file" && : >"$drive/deep/old" &&
	: >"$drive/tmp/.unused" &&
	ln "$drive/deep/a/b/file" "$drive/locked/inner/file" || exit 1
chmod 000 "$drive/locked/inner" || exit 1
touch -d "@$(find "$drive" -printf '%C@\n' -path "$drive/locked/inner" -prune | sort -n | tail -n 1)" "$limit" ||
	exit 1
until [ "$(find "$drive/deep/a/b/file" -cnewer "$limit")" ]; do
	touch "$drive/deep/a/b/file" "$drive/tmp/changed" || exit 1
done
check 'succeeds with one unused folder' keep_room_exits 0
check 'folder with a change deep inside kept completely' \
	[ -e "$drive/deep/a/b/file" -a -e "$drive/deep/old" ]
chmod u+rwx "$drive/locked/inner" || exit 1
check 'recent file inside a locked folder kept' [ -e "$drive/locked/inner/file" ]
check 'unused folder deleted' is_missing "$drive/unused"
check 'only the changed temporary file kept' \
	[ "$(names_in "$drive/tmp")" = 'changed ' ]

new_drive && mkdir -p "$drive/tmp/unused" "$drive/.cargo" "$drive/.hidden" \
	"$drive/with space" "$drive/with [*] ?" "$drive/..odd" \
	"$drive/locked/inner" "$scratch/target" || exit 1
: >"$drive/file" && : >"$drive/locked/inner/file" &&
	printf '[env]\n' >"$drive/.cargo/config.toml" &&
	: >"$scratch/target/file" && : >"$drive/tmp/.hidden" &&
	ln -s "$scratch/target" "$drive/link" &&
	ln -s "$scratch/missing" "$drive/broken link" || exit 1
chmod 000 "$drive/locked/inner" && chmod 500 "$drive/locked" &&
	chmod 710 "$drive/tmp" || exit 1
expect_all_unchanged
log_calls_of perl
make_stub rm <<STUB
printf '%s\n' "\$*" >>"$scratch/removals"
exec $(command -v rm) "\$@"
STUB
check 'succeeds with unused entries' keep_room_exits 0
check 'open files of all processes read once' [ "$(cat "$calls")" = perl ]
rm -- "$stubs/perl" "$stubs/rm" || exit 1
check 'entries deleted' [ -s "$scratch/removals" ]
check 'deletion does not leave the file system of the drive' [ -z "$(grep -v \
	'^-rf --one-file-system --preserve-root=all -- ' "$scratch/removals")" ]
check 'only the own entries stay' \
	[ "$(names_in "$drive")" = '.cargo has-room tmp ' ]
check 'unused temporary entries deleted' [ -z "$(names_in "$drive/tmp")" ]
check 'folder for temporary files itself kept' \
	[ "$(stat -c %a "$drive/tmp")" = 710 ]
check 'cargo setting itself kept' \
	[ "$(cat "$drive/.cargo/config.toml")" = '[env]' ]
check 'target of a deleted link kept' [ -e "$scratch/target/file" ]
check 'no message for deleted entries' [ ! -s "$scratch/messages" ]

mkdir "$drive/folder" "$drive/folder of a file" "$drive/program" \
	"$drive/fold" || exit 1
cp "$(command -v sleep)" "$drive/program/sleep" || exit 1
(cd "$drive/folder" && exec sleep 1000) &
in_folder=$!
(cd / && exec "$drive/program/sleep" 1000) &
of_program=$!
started="$in_folder $of_program"
is_link_to "/proc/$in_folder/cwd" "$drive/folder" "$in_folder" &&
	is_link_to "/proc/$of_program/exe" "$drive/program/sleep" "$of_program" ||
	exit 1
exec 9>"$drive/folder of a file/file"
expect_all_unchanged
check 'succeeds with folders in use' keep_room_exits 0
check 'working folder of a process kept' [ -d "$drive/folder" ]
check 'folder of a running program kept' [ -d "$drive/program" ]
check 'folder of an open file kept' [ -d "$drive/folder of a file" ]
check 'name at the start of a used one deleted' is_missing "$drive/fold"
exec 9>&-
kill "$in_folder" "$of_program"
wait "$in_folder" "$of_program" 2>/dev/null
started=
check 'succeeds after their use' keep_room_exits 0
check 'folders deleted after their use' \
	[ "$(names_in "$drive")" = '.cargo has-room tmp ' ]

mkdir -p "$drive/stuck/locked" && chmod 500 "$drive/stuck/locked" || exit 1
make_stub rm <<STUB
case "\$*" in *"$drive/stuck")
	printf 'message of rm\n' >&2
	exit 1
	;;
esac
exec $(command -v rm) "\$@"
STUB
make_stub chmod <<STUB
printf 'message of chmod\n' >&2
exec $(command -v chmod) "\$@"
STUB
check 'succeeds with an entry that stays' keep_room_exits 0
check 'entry that stays reported in one line' \
	[ "$(cat "$scratch/messages")" = "Not deleted: $drive/stuck" ]
rm -- "$stubs/rm" "$stubs/chmod" || exit 1
rm -r -- "$drive/stuck" || exit 1

start_folder=$scratch/target
mkdir "$drive/with${newline}line" "$start_folder/line" || exit 1
check 'succeeds with a line break in a name' keep_room_exits 0
check 'name with a line break kept' [ -d "$drive/with${newline}line" ]
check 'second line of a name not used as a path' [ -d "$start_folder/line" ]
rmdir "$drive/with${newline}line" || exit 1
start_folder=/

mkdir "$drive/partial" || exit 1
make_stub find <<STUB
if [ "\$1" = "$drive" ]; then
	printf '%s\n' "$drive/partial"
	exit 1
fi
exec $(command -v find) "\$@"
STUB
check 'succeeds with a partial list of old entries' keep_room_exits 0
check 'entry from a failed search kept' [ -d "$drive/partial" ]

mkdir "$drive/one" "$drive/two" || exit 1
make_stub find <<STUB
case "\$*" in
	"$drive/one "*-quit*) exit 1 ;;
	"$drive/two "*-quit*) exit 126 ;;
esac
exec $(command -v find) "\$@"
STUB
check 'succeeds without the change times inside' keep_room_exits 0
check 'folders kept without the change times inside' \
	[ -d "$drive/one" -a -d "$drive/two" ]
rm -- "$stubs/find" || exit 1
make_stub perl <<'STUB'
printf 'a part\n'
exit 125
STUB
check 'succeeds with a part of the open files' keep_room_exits 0
check 'folders kept with a part of the open files' \
	[ -d "$drive/one" -a -d "$drive/two" ]

finish_tests
