# shellcheck shell=sh
# shellcheck disable=SC2034

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
failures=0

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; chmod -R u+rwx -- "${tmp:?}" 2>/dev/null || :; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; chmod -R u+rwx -- "${tmp:?}" 2>/dev/null || :; exit 1' HUP INT TERM

modules="$tmp/modules"
mod="$modules/compute-router-tray"
crate="$modules/compute-router/crates/compute_router_tray"
manager_crate="$modules/compute-router/crates/model_manager"
window_crate="$modules/compute-router/window"
unit="$mod/XDG_CONFIG_HOME.compute-router-tray/systemd/user/compute-router-tray.service"
stubs="$tmp/stubs"
calls="$tmp/calls"
cargo_log="$tmp/cargo-calls"
err_log="$tmp/err.log"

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

run_step() {
	: >"$calls"
	(cd "$mod" && env PATH="$stubs:/usr/bin:/bin" CALLS_FILE="$calls" FAIL_ON="$2" \
		CARGO_LOG="$cargo_log" CARGO_FAIL="${3:-}" \
		XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME="$tmp/bin" \
		sh "./$1")
}

calls_are() {
	[ "$(cat "$calls")" = "$1" ]
}

step_fails() {
	! run_step "$@" 2>/dev/null
}

run_in_mod() (
	script_name=$1
	shift
	cd "$mod" && env "$@" sh "./$script_name"
)

run_in_mod_fails() (
	script_name=$1
	shift
	cd "$mod" && ! env "$@" sh "./$script_name" 2>/dev/null
)

run_in_mod_fails_logged() (
	script_name=$1
	shift
	cd "$mod" && ! env "$@" sh "./$script_name" 2>"$err_log"
)

lock_is_held() {
	! flock -sn "$1" true
}

write_v1_bins() {
	for name in compute-router-tray model-manager model-manager-window; do
		printf '#!/bin/sh\necho %s-v1\n' "$name" >"$tmp/data/compute-router-tray/bin/$name"
		chmod +x "$tmp/data/compute-router-tray/bin/$name"
	done
}

all_bins_v1() {
	grep -Fq "compute-router-tray-v1" "$tmp/data/compute-router-tray/bin/compute-router-tray" &&
		grep -Fq "model-manager-v1" "$tmp/data/compute-router-tray/bin/model-manager" &&
		grep -Fq "model-manager-window-v1" "$tmp/data/compute-router-tray/bin/model-manager-window"
}

all_bins_v2() {
	grep -Fq "compute-router-tray-v2" "$tmp/data/compute-router-tray/bin/compute-router-tray" &&
		grep -Fq "model-manager-v2" "$tmp/data/compute-router-tray/bin/model-manager" &&
		grep -Fq "model-manager-window-v2" "$tmp/data/compute-router-tray/bin/model-manager-window"
}

init_tray_fixture() {
	mkdir -p "$crate" "$manager_crate" "$window_crate" "$stubs" "$tmp/no-plasma" "$tmp/bin" || exit 1
	cp -R "$root/modules/compute-router-tray" "$mod" || exit 1
	: >"$cargo_log"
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
[ "$1" = install ] || exit 99
printf '%s\n' "$*" >>"$CARGO_LOG"
shift
crate=""
install_root=""
build_folder=""
bin_name=""
while [ "$#" -gt 0 ]; do
	case $1 in
		--path) crate=$2; shift 2 ;;
		--root) install_root=$2; shift 2 ;;
		--target-dir) build_folder=$2; shift 2 ;;
		--bin) bin_name=$2; shift 2 ;;
		*) shift ;;
	esac
done
[ -f "$crate/Cargo.toml" ] || exit 101
if [ -z "$bin_name" ]; then
	case $crate in
		*compute_router_tray) bin_name=compute-router-tray ;;
		*model_manager) bin_name=model-manager ;;
		*) exit 102 ;;
	esac
fi
[ "${CARGO_FAIL:-}" != "$bin_name" ] || exit 103
mkdir -p "$install_root/bin" "$build_folder" &&
	printf '#!/bin/sh\necho %s-v2\n' "$bin_name" >"$install_root/bin/$bin_name" &&
	chmod +x "$install_root/bin/$bin_name"
STUB
	chmod +x "$stubs"/* && cp "$stubs/getent" "$tmp/no-plasma/" || exit 1
}

finish_tests() {
	[ "$failures" -eq 0 ] || {
		printf '%s test(s) failed\n' "$failures"
		exit 1
	}
}
