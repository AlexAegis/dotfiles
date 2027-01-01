#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
failures=0

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; chmod -R u+rwx "${tmp:?}"; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

mod="$tmp/module"
units="$tmp/units"
stubs="$tmp/stubs"
calls="$tmp/calls"
folder="$units/user@4321.service.d"
drop_in="$folder/50-agent-oom-score.conf"
session_folder="$units/container-shell@.service.d"
session_drop_in="$session_folder/50-agent-oom-score.conf"

pass() {
	printf 'ok: %s\n' "$1"
}

fail() {
	printf 'FAIL: %s\n' "$1"
	failures=$((failures + 1))
}

check() {
	name=$1
	shift
	if "$@"; then
		pass "$name"
	else
		fail "$name"
	fi
}

applies() {
	env -i PATH="$stubs:/usr/bin:/bin" AGENT_UID="$1" systemd="$2" \
		DOTFILES_HOME="$3" /bin/sh -c "$module_condition"
}

skips() {
	! applies "$@"
}

step_exits() {
	: >"$calls"
	(cd "$mod" && env PATH="$stubs:/usr/bin:/bin" AGENT_UID="$agent_uid" \
		RELOAD_STATUS="$reload_status" CALLS_FILE="$calls" sh "./$2")
	[ "$?" -eq "$1" ]
}

full_disk_step_exits() {
	(trap '' XFSZ && ulimit -f 0 && step_exits "$@")
}

calls_are() {
	[ "$(cat "$calls")" = "$1" ]
}

nothing_installed() {
	[ -z "$(ls -A "$units")" ]
}

cp -R "$root/modules/agent-oom-score" "$mod" || exit 1
mkdir -p "$units" "$stubs" "$tmp/own" "$tmp/read-only" || exit 1
chmod 500 "$tmp/read-only" || exit 1
module_condition=$(cat "$mod/.condition") || exit 1
for step in 0.root.sh 0.root.sh.condition r0.root.sh; do
	sed "s#/etc/systemd/system#$units#g" \
		"$root/modules/agent-oom-score/$step" >"$mod/$step" || exit 1
	check "$step names the unit folder" grep -qF "$units" "$mod/$step"
done
cat <<'STUB' >"$stubs/id"
#!/bin/sh
[ "$*" = '-u agent' ] && [ "$AGENT_UID" ] && printf '%s\n' "$AGENT_UID"
STUB
cat <<'STUB' >"$stubs/getent"
#!/bin/sh
[ "$*" = 'passwd agent' ] && [ "$AGENT_UID" ]
STUB
cat <<'STUB' >"$stubs/systemctl"
#!/bin/sh
printf '%s\n' "$*" >>"$CALLS_FILE"
exit "$RELOAD_STATUS"
STUB
chmod +x "$stubs"/* || exit 1

check 'module applies with systemd, the user and writable dotfiles' applies 4321 1 "$tmp/own"
check 'module skipped without the user' skips '' 1 "$tmp/own"
check 'module skipped without systemd' skips 4321 '' "$tmp/own"
check 'module skipped with read-only dotfiles' skips 4321 1 "$tmp/read-only"
check 'module selected by the tag ai' grep -qx ai "$mod/.tags"

agent_uid=
reload_status=0
check 'install fails without the user' step_exits 1 0.root.sh
check 'condition fails without the user' step_exits 2 0.root.sh.condition
check 'removal fails without the user' step_exits 1 r0.root.sh
check 'nothing written without the user' nothing_installed
agent_uid=4321

chmod 500 "$units" || exit 1
check 'install fails without write access' step_exits 1 0.root.sh
check 'systemd not reloaded after a failed install' calls_are ''
chmod 700 "$units" || exit 1

for resource in agent-oom-score.conf agent-session-oom-score.conf; do
	mv "$mod/resources/$resource" "$tmp/resource" || exit 1
	check "install fails without $resource" step_exits 1 0.root.sh
	check "nothing installed without $resource" nothing_installed
	mv "$tmp/resource" "$mod/resources/$resource" || exit 1
done

check 'install fails on a full disk' full_disk_step_exits 1 0.root.sh
check 'nothing left after a failed write' nothing_installed

: >"$session_folder" || exit 1
check 'install fails when the session file cannot be written' step_exits 1 0.root.sh
check 'systemd not reloaded without the session file' calls_are ''
check 'service file removed without the session file' [ ! -e "$folder" ]
rm -- "$session_folder" || exit 1

reload_status=1
check 'install fails without a reload' step_exits 1 0.root.sh
check 'nothing left after a failed reload' nothing_installed
check 'condition runs the install after a failed reload' step_exits 0 0.root.sh.condition
mkdir -p "$folder" "$session_folder" || exit 1
: >"$folder/other.conf" && : >"$session_folder/other.conf" || exit 1
check 'install next to another drop-in fails without a reload' step_exits 1 0.root.sh
check 'failed install keeps another drop-in' [ "$(ls "$folder")" = other.conf ]
check 'failed install keeps another session drop-in' [ "$(ls "$session_folder")" = other.conf ]
rm -r -- "$folder" "$session_folder"
reload_status=0

check 'install succeeds' step_exits 0 0.root.sh
check 'systemd reloaded after the install' calls_are daemon-reload
check 'drop-in sets 300 for the service manager' [ "$(cat "$drop_in")" = "[Service]
OOMScoreAdjust=300" ]
check 'drop-in sets 400 for the sessions' [ "$(cat "$session_drop_in")" = "[Service]
OOMScoreAdjust=400" ]
check 'drop-ins have mode 644' [ "$(stat -c '%a' "$drop_in" "$session_drop_in" | sort -u)" = 644 ]
check 'condition skips installed drop-ins' step_exits 1 0.root.sh.condition

for resource in agent-oom-score.conf agent-session-oom-score.conf; do
	mv "$mod/resources/$resource" "$tmp/resource" || exit 1
	check "install over the drop-ins fails without $resource" step_exits 1 0.root.sh
	mv "$tmp/resource" "$mod/resources/$resource" || exit 1
	check "drop-ins stay without $resource" step_exits 1 0.root.sh.condition
done

for changed in "$drop_in" "$session_drop_in"; do
	printf '[Service]\nOOMScoreAdjust=100\n' >"$changed"
	check "condition runs the install for a changed ${changed#"$units/"}" step_exits 0 0.root.sh.condition
	rm -- "$changed" || exit 1
	check "condition runs the install without ${changed#"$units/"}" step_exits 0 0.root.sh.condition
	check "install restores ${changed#"$units/"}" step_exits 0 0.root.sh
	check 'condition skips the restored drop-ins' step_exits 1 0.root.sh.condition
done

: >"$folder/other.conf" && : >"$session_folder/other.conf" || exit 1
chmod 500 "$folder" || exit 1
check 'removal fails without write access' step_exits 1 r0.root.sh
chmod 700 "$folder" || exit 1
check 'removal next to another drop-in succeeds' step_exits 0 r0.root.sh
check 'removal keeps another drop-in' [ "$(ls "$folder")" = other.conf ]
check 'removal keeps another session drop-in' [ "$(ls "$session_folder")" = other.conf ]

rm -- "$folder/other.conf" "$session_folder/other.conf"
reload_status=1
check 'removal fails without a reload' step_exits 1 r0.root.sh
reload_status=0
check 'removal without a drop-in succeeds' step_exits 0 r0.root.sh
check 'systemd reloaded after the removal' calls_are daemon-reload
check 'removal deletes the empty folders' nothing_installed

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
