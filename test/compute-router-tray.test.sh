#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=compute-router-tray-helpers.sh
. "$(dirname -- "$0")/compute-router-tray-helpers.sh"

init_tray_fixture
rm_stubs="$tmp/rm-stubs"
rm_log="$tmp/rm-calls"
mkdir -p "$rm_stubs" || exit 1
: >"$rm_log"
cat <<'STUB' >"$rm_stubs/rm"
#!/bin/sh
printf '%s\n' "$*" >>"$RM_LOG"
exit 0
STUB
chmod +x "$rm_stubs/rm" || exit 1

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

unit_setting() {
	awk -v section="[$1]" -v name="$2" '
		/^\[/ { inside = $0 == section }
		inside && index($0, name "=") == 1 { print substr($0, length(name) + 2) }
	' "$unit"
}

module_condition=$(cat "$mod/.condition") || exit 1
ghostty_condition=$(sed -n 's/^ghostty ? //p' "$mod/.dependencies")

check "module and Ghostty skipped without a checkout of the submodule" skips "$stubs" 1 1
: >"$modules/compute-router/Cargo.toml"
check "module and Ghostty skipped with a submodule without the tray" skips "$stubs" 1 1
: >"$crate/Cargo.toml"
check "module and Ghostty skipped without model_manager and window" skips "$stubs" 1 1
: >"$window_crate/Cargo.toml"
check "module and Ghostty skipped when only model_manager is missing" skips "$stubs" 1 1
rm -f "$window_crate/Cargo.toml"
: >"$manager_crate/Cargo.toml"
check "module and Ghostty skipped when only window is missing" skips "$stubs" 1 1
: >"$window_crate/Cargo.toml"
check "module and Ghostty apply with tray, model_manager, window, systemd, Plasma and user" applies "$stubs" 1 1
check "module and Ghostty skipped without systemd" skips "$stubs" "" 1
check "module and Ghostty skipped without Plasma" skips "$tmp/no-plasma" 1 1
check "module and Ghostty skipped without the user" skips "$stubs" 1 ""

check "xdg and rust installed for the build" \
	[ "$(grep -v '?' "$mod/.dependencies" | sort | tr '\n' ' ')" = "rust xdg " ]

check "step of the unit fails without the programs" step_fails 2.user.systemctl.sh ""
check "unit neither enabled nor started without the programs" calls_are ""

check "1.user.sh fails on empty XDG_DATA_HOME" \
	run_in_mod_fails_logged 1.user.sh PATH="$stubs:/usr/bin:/bin" CARGO_LOG="$cargo_log" \
	XDG_DATA_HOME="" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME="$tmp/bin"
check "1.user.sh empty XDG_DATA_HOME reports variable" grep -Fq "XDG_DATA_HOME" "$err_log"
check "1.user.sh fails on empty XDG_CACHE_HOME" \
	run_in_mod_fails_logged 1.user.sh PATH="$stubs:/usr/bin:/bin" CARGO_LOG="$cargo_log" \
	XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="" XDG_BIN_HOME="$tmp/bin"
check "1.user.sh fails on empty XDG_BIN_HOME" \
	run_in_mod_fails_logged 1.user.sh PATH="$stubs:/usr/bin:/bin" CARGO_LOG="$cargo_log" \
	XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME=""
: >"$calls"
check "2.user.systemctl.sh fails on empty XDG_DATA_HOME" \
	run_in_mod_fails_logged 2.user.systemctl.sh PATH="$stubs:/usr/bin:/bin" \
	CALLS_FILE="$calls" XDG_DATA_HOME=""
check "2.user.systemctl.sh empty XDG_DATA_HOME reports variable" grep -Fq "XDG_DATA_HOME" "$err_log"
check "2.user.systemctl.sh empty XDG_DATA_HOME makes no systemctl calls" calls_are ""
: >"$rm_log"
check "r1.user.sh fails on empty XDG_DATA_HOME with rm stub" \
	run_in_mod_fails_logged r1.user.sh PATH="$rm_stubs:$stubs:/usr/bin:/bin" RM_LOG="$rm_log" \
	XDG_DATA_HOME="" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME="$tmp/bin"
check "r1.user.sh empty XDG_DATA_HOME reports variable" grep -Fq "XDG_DATA_HOME" "$err_log"
check "r1.user.sh fails on empty XDG_CACHE_HOME with rm stub" \
	run_in_mod_fails_logged r1.user.sh PATH="$rm_stubs:$stubs:/usr/bin:/bin" RM_LOG="$rm_log" \
	XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="" XDG_BIN_HOME="$tmp/bin"
check "r1.user.sh fails on empty XDG_BIN_HOME with rm stub" \
	run_in_mod_fails_logged r1.user.sh PATH="$rm_stubs:$stubs:/usr/bin:/bin" RM_LOG="$rm_log" \
	XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME=""
check "empty XDG r1.user.sh checks invoked no rm" [ ! -s "$rm_log" ]
check "empty XDG checks invoked no cargo" [ ! -s "$cargo_log" ]

check "1.user.sh fails if model_manager build fails" step_fails 1.user.sh "" model-manager
check "failed build leaves no symlink" [ ! -L "$tmp/bin/model-manager-window" ]
check "failed build leaves no partial tray binary" [ ! -e "$tmp/data/compute-router-tray/bin/compute-router-tray" ]

: >"$cargo_log"
check "programs installed" run_step 1.user.sh ""
check "cargo invoked with --locked --force for tray in target" \
	grep -Fq -- "install --locked --force --path ../compute-router/crates/compute_router_tray --target-dir $tmp/cache/compute-router-tray/target --root " "$cargo_log"
check "cargo invoked with --locked --force for model_manager in target" \
	grep -Fq -- "install --locked --force --path ../compute-router/crates/model_manager --target-dir $tmp/cache/compute-router-tray/target --root " "$cargo_log"
check "cargo invoked with --locked --force --bin model-manager-window in window-target" \
	grep -Fq -- "install --locked --force --path ../compute-router/window --bin model-manager-window --target-dir $tmp/cache/compute-router-tray/window-target --root " "$cargo_log"
check "tray binary installed" [ -x "$tmp/data/compute-router-tray/bin/compute-router-tray" ]
check "model-manager installed beside tray" [ -x "$tmp/data/compute-router-tray/bin/model-manager" ]
check "model-manager-window installed beside tray" [ -x "$tmp/data/compute-router-tray/bin/model-manager-window" ]
check "model-manager-window symlink created" [ -L "$tmp/bin/model-manager-window" ]
check "model-manager-window symlink points to installed binary" \
	[ "$(readlink -- "$tmp/bin/model-manager-window")" = "$tmp/data/compute-router-tray/bin/model-manager-window" ]
check "model-manager not linked in XDG_BIN_HOME" [ ! -e "$tmp/bin/model-manager" ]
check "model-manager not a dangling link in XDG_BIN_HOME" [ ! -L "$tmp/bin/model-manager" ]
check "compute-router-tray not linked in XDG_BIN_HOME" [ ! -e "$tmp/bin/compute-router-tray" ]
check "build output in the cache" [ -d "$tmp/cache/compute-router-tray/target" ]
check "window build output in window-target" [ -d "$tmp/cache/compute-router-tray/window-target" ]
check "re-running 1.user.sh with existing owned symlink succeeds" run_step 1.user.sh ""

rm -f "$tmp/data/compute-router-tray/bin/model-manager"
check "unit step fails when only model-manager is missing" step_fails 2.user.systemctl.sh ""
check "unit step makes no systemctl calls when model-manager is missing" calls_are ""
mkdir "$tmp/data/compute-router-tray/bin/model-manager"
check "unit step rejects directory at model-manager path" step_fails 2.user.systemctl.sh ""
check "1.user.sh rejects directory at model-manager path" step_fails 1.user.sh ""
rmdir "$tmp/data/compute-router-tray/bin/model-manager"
check "reinstall restores model-manager binary" run_step 1.user.sh ""

rm -f "$tmp/data/compute-router-tray/bin/model-manager-window"
check "unit step fails when only model-manager-window is missing" step_fails 2.user.systemctl.sh ""
check "unit step makes no systemctl calls when model-manager-window is missing" calls_are ""
check "reinstall restores model-manager-window binary" run_step 1.user.sh ""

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
printf '#!/bin/sh\n' >"$tmp/bin/neighbour"
printf '#!/bin/sh\n' >"$tmp/bin/model-manager"
check "removal of the files succeeds" run_step r1.user.sh ""
check "model-manager-window link removed" [ ! -L "$tmp/bin/model-manager-window" ]
check "neighbour in XDG_BIN_HOME kept" [ -f "$tmp/bin/neighbour" ]
check "model-manager in XDG_BIN_HOME kept" [ -f "$tmp/bin/model-manager" ]
check "only the files of the module removed" \
	[ "$(cd "$tmp" && ls data cache)" = "$(printf 'cache:\nneighbour\n\ndata:\nneighbour')" ]
check "r1.user.sh succeeds when link is already absent" run_step r1.user.sh ""

mkdir -p "$tmp/bin/model-manager-window"
check "1.user.sh refuses existing directory at link path" step_fails 1.user.sh ""
check "existing directory stays intact without nested link" [ -d "$tmp/bin/model-manager-window" ]
check "no nested symlink created inside existing directory" [ ! -L "$tmp/bin/model-manager-window/model-manager-window" ]
rmdir "$tmp/bin/model-manager-window"

printf 'user-owned\n' >"$tmp/bin/model-manager-window"
check "1.user.sh refuses existing regular file at link path" step_fails 1.user.sh ""
check "existing regular file stays intact" [ "$(cat "$tmp/bin/model-manager-window")" = "user-owned" ]
check "r1.user.sh keeps existing regular file" run_step r1.user.sh ""
check "regular file still intact after r1.user.sh" [ "$(cat "$tmp/bin/model-manager-window")" = "user-owned" ]
rm -f "$tmp/bin/model-manager-window"

ln -s /other/model-manager-window "$tmp/bin/model-manager-window"
check "1.user.sh refuses foreign symlink at link path" step_fails 1.user.sh ""
check "foreign symlink stays intact" [ "$(readlink -- "$tmp/bin/model-manager-window")" = "/other/model-manager-window" ]
check "r1.user.sh keeps foreign symlink" run_step r1.user.sh ""
check "foreign symlink still intact after r1.user.sh" [ "$(readlink -- "$tmp/bin/model-manager-window")" = "/other/model-manager-window" ]
rm -f "$tmp/bin/model-manager-window"

check "install with trailing slash on XDG paths succeeds" \
	run_in_mod 1.user.sh PATH="$stubs:/usr/bin:/bin" CALLS_FILE="$calls" CARGO_LOG="$cargo_log" \
	XDG_DATA_HOME="$tmp/data/" XDG_CACHE_HOME="$tmp/cache/" XDG_BIN_HOME="$tmp/bin/"
rm -rf "$tmp/data/compute-router-tray"
check "r1.user.sh removes dangling owned symlink even without trailing slash" run_step r1.user.sh ""
check "dangling owned symlink removed" [ ! -L "$tmp/bin/model-manager-window" ]

finish_tests
