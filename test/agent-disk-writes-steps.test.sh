#!/bin/sh
# shellcheck source-path=SCRIPTDIR
# shellcheck disable=SC2329

# shellcheck source=agent-disk-writes-helpers.sh
. "$(dirname -- "$0")/agent-disk-writes-helpers.sh"

host=$scratch/host
module=$scratch/module
units=$host/etc/systemd/system
config=$host/etc/systemd/zram-generator.conf.d/50-agent-disk-writes.conf
keeper=$host/usr/local/libexec/agent-disk-writes/keep-room.sh
timer=agent-disk-writes.timer

make_stub getent <<'STUB'
[ "$*" = 'passwd agent' ] && [ "$HAS_AGENT" ]
STUB
make_stub runuser <<'STUB'
printf 'runuser %s\n' "$*" >>"$CALLS_FILE"
[ "$FAILS" != runuser ]
STUB
for program in btrfs fuser pacman ps systemctl udevadm; do
	make_stub "$program" <<'STUB'
printf '%s %s\n' "${0##*/}" "$*" >>"$CALLS_FILE"
case "$*" in *"$FAILS"*) [ -z "$FAILS" ] ;; esac
STUB
done
make_stub findmnt <<'STUB'
[ -z "$MOUNTED" ] || printf '%s\n' "$MOUNTED"
[ "$MOUNTED" ]
STUB

step_exits() {
	: >"$calls"
	(cd "$module" && env PATH="$stubs:$PATH" CALLS_FILE="$calls" \
		FAILS="$fails" MOUNTED="$mounted" sh "./$2" >/dev/null 2>&1)
	[ "$?" -eq "$1" ]
}

calls_are() {
	[ "$(cat "$calls")" = "$1" ]
}

applies() {
	env -i PATH="$stubs:/usr/bin:/bin" HAS_AGENT="$1" systemd="$2" \
		pacman="$3" DOTFILES_HOME="$4" /bin/sh -c "$(cat "$module/.condition")"
}

skips() {
	! applies "$@"
}

has_mode() {
	[ "$(stat -c %a "$2")" = "$1" ]
}

make_program() {
	: >"$1" && chmod +x "$1"
}

files_of_the_host() {
	(cd "$host" && find . \( -path ./sys -o -path ./proc \) -prune \
		-o -type f -print | LC_ALL=C sort)
}

is_installed() {
	cmp -s "$disk_writes_module/resources/zram-generator.conf" "$config" &&
		cmp -s "$disk_writes_module/resources/mount.conf" "$drop_in" &&
		cmp -s "$disk_writes_module/resources/agent-disk-writes.service" \
			"$units/agent-disk-writes.service" &&
		cmp -s "$disk_writes_module/resources/$timer" "$units/$timer" &&
		cmp -s "$disk_writes_module/resources/keep-room.sh" "$keeper"
}

has_lines() {
	resource=$disk_writes_module/resources/$1
	shift
	for line; do
		grep -qxF -- "$line" "$resource" || return 1
	done
}

fails=
mounted=
cp -R "$disk_writes_module" "$module" && mkdir -p "$host" "$scratch/own" \
	"$scratch/read-only" || exit 1
chmod 500 "$scratch/read-only" || exit 1
for step in 0.root.pacman.sh.condition 1.root.sh 1.root.sh.condition \
	2.root.sh 2.root.sh.condition r0.root.sh r1.root.pacman.sh; do
	sed -e "s#/etc/#$host/etc/#g" -e "s#/usr/local/#$host/usr/local/#g" \
		-e "s#/sys/#$host/sys/#g" -e "s#/proc/#$host/proc/#g" \
		-e "s# /usr/lib/# $host/usr/lib/#g" \
		-e "s# /usr/bin/# $host/usr/bin/#g" -e "s#/var/lib/#$host/var/lib/#g" \
		"$disk_writes_module/$step" >"$module/$step" || exit 1
	check "$step uses the scratch root" grep -qF "$host" "$module/$step"
done

check 'module applies with the user, systemd, pacman and writable dotfiles' \
	applies 1 1 1 "$scratch/own"
check 'module skipped without the user' skips '' 1 1 "$scratch/own"
check 'module skipped without systemd' skips 1 '' 1 "$scratch/own"
check 'module skipped without pacman' skips 1 1 '' "$scratch/own"
check 'module skipped with read-only dotfiles' \
	skips 1 1 1 "$scratch/read-only"
check 'module selected by the tag ai' grep -qx ai "$module/.tags"

mount_point=$(sed -n 's/^mount-point = //p' "$module/resources/zram-generator.conf")
check 'drive mounted at its path' [ "$mount_point" = "$drive_path" ]
check 'drive has 32 GiB, compresses and shares the blocks of copies' \
	has_lines zram-generator.conf 'zram-size = 32768' \
	'compression-algorithm = zstd' 'fs-type = xfs'
drive_options=noatime,nosuid,nodev,discard
owner_options=X-mount.owner=agent,X-mount.group=agent,X-mount.mode=0700
check 'drive belongs to the user and gives back the RAM of deleted files' \
	has_lines zram-generator.conf "options = $drive_options,$owner_options"
check 'keeper names the drive' has_lines keep-room.sh "drive=$drive_path"
check 'keeper runs as the user, each minute, for less than a minute' \
	has_lines agent-disk-writes.service User=agent Type=oneshot \
	TimeoutStartSec=50 \
	ExecStart=/usr/local/libexec/agent-disk-writes/keep-room.sh
check 'timer starts the keeper each minute, from the start of the computer' \
	has_lines "$timer" OnCalendar=minutely WantedBy=timers.target
check 'keeper writes only its own messages to the journal' has_lines \
	agent-disk-writes.service SyslogLevel=warning LogLevelMax=notice
check 'keeper writes only to the drive' has_lines agent-disk-writes.service \
	ProtectSystem=strict ProtectHome=read-only "ReadWritePaths=-$drive_path"
check 'failed keeper closes the drive' has_lines agent-disk-writes.service \
	"ExecStopPost=/bin/sh -c '[ \"\$SERVICE_RESULT\" = success ] || rm -f $drive_path/has-room'"
check 'drive starts only with the computer and in an existing folder' \
	has_lines mount.conf RefuseManualStart=yes "ConditionPathIsDirectory=$work_path"
mount_unit=$(systemd-escape --path --suffix=mount "$mount_point") || exit 1
drop_in=$units/$mount_unit.d/50-agent-disk-writes.conf

generator=$host/usr/lib/systemd/system-generators/zram-generator
formatter=$host/usr/bin/mkfs.xfs
link_reader=$host/usr/bin/perl
mkdir -p "${generator%/*}" "${formatter%/*}" || exit 1
for program in "$generator" "$formatter" "$link_reader"; do
	make_program "$program" || exit 1
done
check 'condition skips installed packages' \
	step_exits 1 0.root.pacman.sh.condition
for program in "$generator" "$formatter" "$link_reader"; do
	mv "$program" "$scratch/kept" || exit 1
	check "condition installs a missing ${program##*/}" \
		step_exits 0 0.root.pacman.sh.condition
	mv "$scratch/kept" "$program" || exit 1
done
rm -r -- "${host:?}/usr" || exit 1
check 'package step succeeds' step_exits 0 0.root.pacman.sh
check 'package step installs the generator, the formatter and perl' \
	calls_are 'pacman -Syu --needed --noconfirm zram-generator xfsprogs perl'

check 'condition runs the first install' step_exits 0 1.root.sh.condition
fails=runuser
check 'install fails without the work folder' step_exits 1 1.root.sh
check 'nothing installed without the work folder' [ -z "$(files_of_the_host)" ]
fails=daemon-reload
check 'install fails without a reload' step_exits 1 1.root.sh
fails=enable
check 'install fails without the timer' step_exits 1 1.root.sh
fails=
check 'install succeeds' step_exits 0 1.root.sh
check 'install makes the folder as the user, then starts only the timer' \
	calls_are "runuser -u agent -- mkdir -p $work_path
systemctl daemon-reload
systemctl enable --now $timer"
check 'each file installed' is_installed
check 'no other file installed' [ "$(files_of_the_host | wc -l)" -eq 5 ]
check 'configuration has mode 644' has_mode 644 "$config"
check 'keeper has mode 755' has_mode 755 "$keeper"
check 'condition skips a finished install' step_exits 1 1.root.sh.condition
fails=is-enabled
check 'condition runs the install for a disabled timer' \
	step_exits 0 1.root.sh.condition
fails=is-active
check 'condition runs the install for a stopped timer' \
	step_exits 0 1.root.sh.condition
fails=
for file in "$config" "$drop_in" "$units/agent-disk-writes.service" \
	"$units/$timer" "$keeper"; do
	mv "$file" "$scratch/kept" && printf '#\n' >"$file" || exit 1
	check "condition runs the install for another ${file#"$host"}" \
		step_exits 0 1.root.sh.condition
	mv "$scratch/kept" "$file" || exit 1
done

mounted='/ 1234-abcd'
profiles=$host/sys/fs/btrfs/1234-abcd/allocation/metadata
mkdir -p "$profiles/dup" || exit 1
check 'condition converts doubled metadata' step_exits 0 2.root.sh.condition
mounted='/@agent 1234-abcd'
check 'condition skips a part of another file system' \
	step_exits 1 2.root.sh.condition
mounted=
check 'condition skips a home without its own btrfs' \
	step_exits 1 2.root.sh.condition
check 'conversion fails without its own btrfs' step_exits 1 2.root.sh
check 'nothing converted without its own btrfs' calls_are ''
mounted='/ 1234-abcd'
fails=balance
check 'conversion fails with btrfs' step_exits 1 2.root.sh
fails=
check 'condition converts again after a failure' step_exits 0 2.root.sh.condition
check 'conversion succeeds' step_exits 0 2.root.sh
check 'conversion changes only the metadata' \
	calls_are 'btrfs balance start -f -mconvert=single,soft /home/agent'
check 'condition skips a file system that the owner changed back' \
	step_exits 1 2.root.sh.condition
mounted='/ 5678-ef'
profiles=$host/sys/fs/btrfs/5678-ef/allocation/metadata
mkdir -p "$profiles/dup" || exit 1
check 'condition converts another file system' step_exits 0 2.root.sh.condition
mv "$profiles/dup" "$profiles/single" || exit 1
check 'condition records metadata that is stored once already' \
	step_exits 0 2.root.sh.condition
mv "$profiles/single" "$profiles/raid1" || exit 1
check 'condition skips another profile' step_exits 1 2.root.sh.condition
record=$host/var/lib/agent-disk-writes/converted-1234-abcd
check 'conversion recorded' [ -e "$record" ]

mounted=
zram=$host/sys/block/zram0
check 'removal without the device succeeds' step_exits 0 r0.root.sh
check 'install after a removal succeeds' step_exits 0 1.root.sh
mkdir -p "$zram" && printf '0\n' >"$zram/disksize" || exit 1
check 'removal before the first restart succeeds' step_exits 0 r0.root.sh
check 'empty device not released' is_missing "$zram/reset"
check 'second install after a removal succeeds' step_exits 0 1.root.sh
printf '34359738368\n' >"$zram/disksize" || exit 1
mounted=$drive_path
fails="stop $mount_unit"
check 'removal fails while the drive is in use' step_exits 1 r0.root.sh
check 'removal closes the drive, then names its users' calls_are \
	"systemctl disable --now $timer
systemctl stop agent-disk-writes.service
runuser -u agent -- rm -f $drive_path/has-room
systemctl stop $mount_unit
fuser -vm $drive_path"
check 'failed removal keeps the files' is_installed
check 'package step succeeds after a failed removal' \
	step_exits 0 r1.root.pacman.sh
check 'package kept after a failed removal' calls_are ''
fails=disable
check 'removal fails with a running timer' step_exits 1 r0.root.sh
check 'removal with a running timer keeps the files' is_installed
fails='stop agent-disk-writes.service'
check 'removal fails with a running keeper' step_exits 1 r0.root.sh
check 'removal with a running keeper keeps the files' is_installed
fails=
mkdir -p "$zram/reset" "$host/proc/12" "$host/proc/345" "$host/proc/6" || exit 1
printf '30 1 0:26 / %s rw - xfs /dev/zram0 rw\n' "$drive_path" |
	tee "$host/proc/345/mountinfo" >"$host/proc/6/mountinfo"
printf '29 1 0:25 / / rw - ext4 /dev/sda rw\n' >"$host/proc/12/mountinfo"
check 'removal fails when the RAM stays in use' step_exits 1 r0.root.sh
check 'removal names the programs that still have the drive' \
	[ "$(tail -n 1 "$calls")" = 'ps -o user,pid,comm -p 345 6' ]
mounted=
check 'next removal fails too when the RAM stays in use' \
	step_exits 1 r0.root.sh
check 'removal without the release keeps the files' is_installed
mounted=$drive_path
rmdir "$zram/reset" && : >"$units/other.service" || exit 1
check 'removal succeeds' step_exits 0 r0.root.sh
check 'removal releases the RAM that the stop left in use' \
	[ "$(cat "$zram/reset")" = 1 ]
check 'removal waits for the stop of the device before the release' \
	[ "$(sed -n '4,7p' "$calls")" = "systemctl stop $mount_unit
systemctl stop systemd-zram-setup@zram0.service
udevadm settle
systemctl reset-failed systemd-zram-setup@zram0.service" ]
check 'removal reloads systemd' [ "$(tail -n 1 "$calls")" = \
	'systemctl daemon-reload' ]
check 'package step succeeds' step_exits 0 r1.root.pacman.sh
check 'package removed' calls_are 'pacman -R --noconfirm zram-generator'
check 'removal keeps the files of others and the record' \
	[ "$(files_of_the_host)" = "./etc/systemd/system/other.service
.${record#"$host"}" ]
check 'removal deletes its folders' is_missing "${drop_in%/*}"
mounted=
check 'removal without the module succeeds' step_exits 0 r0.root.sh
check 'removal without the module only reloads systemd' \
	calls_are 'systemctl daemon-reload'

finish_tests
