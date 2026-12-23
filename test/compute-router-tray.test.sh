#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
failures=0

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

modules="$tmp/modules"
mod="$modules/compute-router-tray"
crate="$modules/compute-router/crates/compute_router_tray"
unit="$mod/XDG_CONFIG_HOME.compute-router-tray/systemd/user/compute-router-tray.service"
stubs="$tmp/stubs"
calls="$tmp/calls"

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

holds() {
	env -i PATH="$2" systemd="$3" AGENT_USER="$4" PONT_MODULES_HOME="$modules" \
		/bin/sh -c "$1"
}

applies() {
	holds "$module_condition" "$@" && holds "$ghostty_condition" "$@"
}

skips() {
	! holds "$module_condition" "$@" && ! holds "$ghostty_condition" "$@"
}

run_step() {
	: >"$calls"
	(cd "$mod" && env PATH="$stubs:/usr/bin:/bin" CALLS_FILE="$calls" FAIL_ON="$2" \
		XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" sh "./$1")
}

calls_are() {
	[ "$(cat "$calls")" = "$1" ]
}

step_fails() {
	! run_step "$@"
}

unit_setting() {
	awk -v section="[$1]" -v name="$2" '
		/^\[/ { inside = $0 == section }
		inside && index($0, name "=") == 1 { print substr($0, length(name) + 2) }
	' "$unit"
}

mkdir -p "$crate" "$stubs" "$tmp/no-plasma" || exit 1
cp -R "$root/modules/compute-router-tray" "$mod" || exit 1
module_condition=$(cat "$mod/.condition") || exit 1
ghostty_condition=$(sed -n 's/^ghostty ? //p' "$mod/.dependencies")
printf '#!/bin/sh\n' >"$stubs/plasmashell"
cat <<'STUB' >"$stubs/getent"
#!/bin/sh
[ "$*" = "passwd agent" ] && [ "$AGENT_USER" ]
STUB
cat <<'STUB' >"$stubs/systemctl"
#!/bin/sh
printf '%s\n' "$*" >>"$CALLS_FILE"
[ "$2" != "$FAIL_ON" ]
STUB
cat <<'STUB' >"$stubs/cargo"
#!/bin/sh
while [ "$#" -gt 1 ]; do
	case $1 in
		--path) crate=$2 ;;
		--root) install_root=$2 ;;
		--target-dir) build_folder=$2 ;;
	esac
	shift
done
[ -f "$crate/Cargo.toml" ] || exit 101
mkdir -p "$install_root/bin" "$build_folder" && cp "$0" "$install_root/bin/compute-router-tray"
STUB
chmod +x "$stubs"/* && cp "$stubs/getent" "$tmp/no-plasma/" || exit 1

check "module and Ghostty skipped without a checkout of the submodule" skips "$stubs" 1 1
: >"$modules/compute-router/Cargo.toml"
check "module and Ghostty skipped with a submodule without the tray" skips "$stubs" 1 1
: >"$crate/Cargo.toml"
check "module and Ghostty apply with the tray, systemd, Plasma and the user" applies "$stubs" 1 1
check "module and Ghostty skipped without systemd" skips "$stubs" "" 1
check "module and Ghostty skipped without Plasma" skips "$tmp/no-plasma" 1 1
check "module and Ghostty skipped without the user" skips "$stubs" 1 ""

check "xdg and rust installed for the build" \
	[ "$(grep -v '?' "$mod/.dependencies" | sort | tr '\n' ' ')" = "rust xdg " ]

check "step of the unit fails without the program" step_fails 2.user.systemctl.sh ""
check "unit neither enabled nor started without the program" calls_are ""

check "program installed" run_step 1.user.sh ""
check "build output in the cache" [ -d "$tmp/cache/compute-router-tray/target" ]
start_command=$(unit_setting Service ExecStart)
program=${start_command%% *}
check "unit starts the installed program" [ -x "$tmp/data${program#%D}" ]
check "unit opens the logs of the user that the condition needs" \
	[ "${start_command#* }" = "--log-user agent" ]

all_calls="--user daemon-reload
--user enable compute-router-tray.service
--user is-active --quiet graphical-session.target
--user reset-failed compute-router-tray.service
--user restart compute-router-tray.service"
check "unit started in a graphical session" run_step 2.user.systemctl.sh ""
check "unit reloaded, enabled and restarted in order" calls_are "$all_calls"
check "unit started when it was not loaded before" run_step 2.user.systemctl.sh reset-failed
check "unit restarted after the failed reset" calls_are "$all_calls"
check "unit enabled outside a graphical session" run_step 2.user.systemctl.sh is-active
check "unit not started outside a graphical session" calls_are "--user daemon-reload
--user enable compute-router-tray.service
--user is-active --quiet graphical-session.target"
for verb in daemon-reload enable restart; do
	check "step of the unit fails when $verb fails" step_fails 2.user.systemctl.sh "$verb"
done

while read -r section setting; do
	check "unit has [$section] $setting" \
		[ "$(unit_setting "$section" "${setting%%=*}")" = "${setting#*=}" ]
done <<'SETTINGS'
Unit PartOf=graphical-session.target
Unit After=graphical-session.target
Install WantedBy=graphical-session.target
Service Restart=on-failure
Service RestartSec=5
Service RuntimeDirectory=compute-router-tray
Service RuntimeDirectoryMode=0700
Service MemoryMax=48M
Service MemorySwapMax=0
Service TasksMax=20
Service NoNewPrivileges=yes
Service PrivateUsers=self
Service ProtectSystem=strict
Service PrivateTmp=yes
Service LockPersonality=yes
Service MemoryDenyWriteExecute=yes
Service RestrictRealtime=yes
Service RestrictSUIDSGID=yes
Service SystemCallArchitectures=native
Service RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6
SETTINGS
check "unit has no capability" grep -qx 'CapabilityBoundingSet=' "$unit"

restart_seconds=$(unit_setting Service RestartSec)
limit_seconds=$(unit_setting Unit StartLimitIntervalSec)
check "restarts of a failing tray reach the default limit of 5 starts" \
	[ "${limit_seconds:-10}" -gt "$((restart_seconds * 5))" ]

check "removal succeeds without the unit" run_step r0.user.systemctl.sh disable
check "unit disabled and stopped" calls_are "--user disable --now compute-router-tray.service"
mkdir -p "$tmp/data/neighbour" "$tmp/cache/neighbour" || exit 1
check "removal of the files succeeds" run_step r1.user.sh ""
check "only the files of the module removed" \
	[ "$(cd "$tmp" && ls data cache)" = "$(printf 'cache:\nneighbour\n\ndata:\nneighbour')" ]

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
