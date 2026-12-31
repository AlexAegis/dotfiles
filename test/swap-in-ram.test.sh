#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
failures=0

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; chmod -R u+rwx "${tmp:?}"; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

mod="$tmp/module"
units="$tmp/units"
groups="$tmp/groups"
stubs="$tmp/stubs"
calls="$tmp/calls"
folder="$units/user.slice.d"
drop_in="$folder/50-swap-in-ram.conf"
writeback="$groups/user.slice/memory.zswap.writeback"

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

applies() {
	env -i PATH="$stubs:/usr/bin:/bin" HAS_AGENT="$1" pacman="$2" systemd="$3" \
		DOTFILES_HOME="$4" /bin/sh -c "$(cat "$mod/.condition")"
}

skips() {
	! applies "$@"
}

step_exits() {
	: >"$calls"
	(cd "$mod" && env PATH="$stubs:/usr/bin:/bin" CALLS_FILE="$calls" \
		DROP_IN="$drop_in" WRITEBACK="$writeback" MANAGER="$manager" \
		DISK="$disk" sh "./$2" 2>/dev/null)
	[ "$?" -eq "$1" ]
}

calls_are() {
	[ "$(cat "$calls")" = "$1" ]
}

kernel_has() {
	[ "$(cat "$writeback")" = "$1" ]
}

cp -R "$root/modules/swap-in-ram" "$mod" || exit 1
mkdir -p "$units" "$groups/user.slice" "$stubs" "$tmp/own" \
	"$tmp/read-only" || exit 1
chmod 500 "$tmp/read-only" || exit 1
for step in 0.root.sh 0.root.sh.condition r0.root.sh; do
	sed -e "s#/etc/systemd/system#$units#g" \
		-e "s#/sys/fs/cgroup#$groups#g" \
		"$root/modules/swap-in-ram/$step" >"$mod/$step" || exit 1
	check "$step uses the scratch folder" grep -qF "$tmp" "$mod/$step"
done
sed "s#/sys/fs/cgroup#$groups#g" "$root/modules/swap-in-ram/.condition" \
	>"$mod/.condition" || exit 1
cat <<'STUB' >"$stubs/systemctl"
#!/bin/sh
printf '%s\n' "$*" >>"$CALLS_FILE"
[ "$MANAGER" != broken ] || exit 1
[ -e "$WRITEBACK" ] || exit 0
if [ "$MANAGER" = works ] && grep -qsx 'MemoryZSwapWriteback=no' "$DROP_IN"; then
	echo 0 >"$WRITEBACK"
else
	echo 1 >"$WRITEBACK"
fi
STUB
cat <<'STUB' >"$stubs/install"
#!/bin/sh
/usr/bin/install "$@" && [ "$DISK" != full ] && exit 0
for target; do :; done
: >"$target"
exit 1
STUB
cat <<'STUB' >"$stubs/getent"
#!/bin/sh
[ "$*" = 'passwd agent' ] && [ "$HAS_AGENT" ]
STUB
chmod +x "$stubs"/* || exit 1
manager=works
disk=free

check 'module applies with the user, pacman, systemd and writable dotfiles' \
	applies 1 1 1 "$tmp/own"
check 'removal step runs on a kernel without the setting' \
	applies 1 1 1 "$tmp/own"
check 'module skipped without the user' skips '' 1 1 "$tmp/own"
check 'module skipped without pacman' skips 1 '' 1 "$tmp/own"
check 'module skipped without systemd' skips 1 1 '' "$tmp/own"
check 'module skipped with read-only dotfiles' skips 1 1 1 "$tmp/read-only"
check 'module selected by the preset ai' \
	grep -qx swap-in-ram "$root/presets/ai.preset"

check 'install fails on a kernel without the setting' step_exits 1 0.root.sh
check 'nothing left on a kernel without the setting' [ ! -e "$folder" ]
echo 1 >"$writeback"
chmod 500 "$units" || exit 1
check 'install fails without write access' step_exits 1 0.root.sh
chmod 700 "$units" || exit 1
mv "$mod/resources/swap-in-ram.conf" "$tmp/resource" || exit 1
check 'install fails without its file' step_exits 1 0.root.sh
check 'systemd not reloaded without its file' calls_are ''
mv "$tmp/resource" "$mod/resources/swap-in-ram.conf" || exit 1
disk=full
check 'install fails on a full disk' step_exits 1 0.root.sh
check 'nothing left after a failed write' [ ! -e "$folder" ]
disk=free

for manager in broken ignores; do
	check "install fails when systemd is $manager" step_exits 1 0.root.sh
	check "nothing left when systemd is $manager" [ ! -e "$folder" ]
	check "systemd reloaded again when it is $manager" calls_are "daemon-reload
daemon-reload"
	check "condition runs the install when systemd is $manager" \
		step_exits 0 0.root.sh.condition
done
mkdir -p "$folder" && : >"$folder/other.conf" || exit 1
check 'install next to another drop-in fails' step_exits 1 0.root.sh
check 'failed install keeps another drop-in' [ "$(ls "$folder")" = other.conf ]
manager=works

check 'install succeeds' step_exits 0 0.root.sh
check 'systemd reloaded once' calls_are daemon-reload
check 'swap stays in RAM after the install' kernel_has 0
check 'drop-in changes only the writeback' [ "$(cat "$drop_in")" = "[Slice]
MemoryZSwapWriteback=no" ]
check 'drop-in has mode 644' [ "$(stat -c %a "$drop_in")" = 644 ]
check 'condition skips an installed drop-in' step_exits 1 0.root.sh.condition
echo 1 >"$writeback"
check 'condition runs the install when the kernel has another value' \
	step_exits 0 0.root.sh.condition
echo 0 >"$writeback"
printf '[Slice]\nMemoryZSwapWriteback=yes\n' >"$drop_in"
check 'condition runs the install for another drop-in' \
	step_exits 0 0.root.sh.condition
check 'install replaces another drop-in' step_exits 0 0.root.sh
printf '# older\n[Slice]\nMemoryZSwapWriteback=no\n' >"$drop_in"
check 'older drop-in is active before its update' kernel_has 0
mv "$mod/resources/swap-in-ram.conf" "$tmp/resource" || exit 1
check 'update without its file fails' step_exits 1 0.root.sh
check 'update without its file keeps the older drop-in' \
	grep -qx '# older' "$drop_in"
check 'update without its file keeps swap in RAM' kernel_has 0
mv "$tmp/resource" "$mod/resources/swap-in-ram.conf" || exit 1
disk=full
check 'update on a full disk fails' step_exits 1 0.root.sh
check 'failed update removes only its drop-in' \
	[ "$(ls "$folder")" = other.conf ]
check 'failed update reloads systemd once' calls_are daemon-reload
check 'failed update brings the default back' kernel_has 1
disk=free
check 'install after a failed update succeeds' step_exits 0 0.root.sh

chmod 500 "$folder" || exit 1
check 'removal fails without write access' step_exits 1 r0.root.sh
chmod 700 "$folder" || exit 1
check 'removal succeeds' step_exits 0 r0.root.sh
check 'removal keeps another drop-in' [ "$(ls "$folder")" = other.conf ]
check 'removal brings the default back' kernel_has 1
rm -- "$folder/other.conf"
check 'removal without a drop-in succeeds' step_exits 0 r0.root.sh
check 'removal deletes the empty folder' [ ! -e "$folder" ]
manager=broken
check 'removal fails without a reload' step_exits 1 r0.root.sh

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
