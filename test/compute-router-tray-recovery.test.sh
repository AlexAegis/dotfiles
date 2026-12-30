#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=compute-router-tray-helpers.sh
. "$(dirname -- "$0")/compute-router-tray-helpers.sh"

init_tray_fixture
: >"$modules/compute-router/Cargo.toml"
: >"$crate/Cargo.toml"
: >"$manager_crate/Cargo.toml"
: >"$window_crate/Cargo.toml"

mv_stubs="$tmp/mv-stubs"
ln_stubs="$tmp/ln-stubs"
ln_kill_stubs="$tmp/ln-kill-stubs"
rl_stubs="$tmp/rl-stubs"
conc_stubs="$tmp/conc-stubs"
waiter_stubs="$tmp/waiter-stubs"
mkdir -p "$mv_stubs" "$ln_stubs" "$ln_kill_stubs" "$rl_stubs" "$conc_stubs" "$waiter_stubs" || exit 1

cat <<'STUB' >"$mv_stubs/mv"
#!/bin/sh
prev=""
last=""
for arg in "$@"; do
	prev=$last
	last=$arg
done
case $last in
	*/"${MV_FAIL:-__never__}")
		if [ "${MV_FAIL_RESTORE:-0}" = 1 ]; then
			exit 77
		fi
		case $prev in
			*/.backup-*) ;;
			*) exit 77 ;;
		esac
		;;
esac
if [ "${MV_FAIL_RESTORE:-0}" = 1 ]; then
	case $prev in
		*/.backup-*) exit 77 ;;
	esac
fi
/usr/bin/mv "$@" || exit $?
case $last in
	*/"${MV_CHMOD_RO_AFTER:-__never__}")
		case $prev in
			*/.stage-*) chmod 555 "$(dirname -- "$last")" ;;
		esac
		;;
esac
case $last in
	*/"${MV_KILL_AFTER:-__never__}")
		case $prev in
			*/.stage-*) kill -TERM "$PPID" ;;
		esac
		;;
esac
STUB
cat <<'STUB' >"$ln_stubs/ln"
#!/bin/sh
exit 77
STUB
cat <<'STUB' >"$ln_kill_stubs/ln"
#!/bin/sh
/usr/bin/ln "$@" || exit $?
kill -TERM "$PPID"
STUB
cat <<'STUB' >"$rl_stubs/readlink"
#!/bin/sh
exit 1
STUB
cat <<'STUB' >"$conc_stubs/ln"
#!/bin/sh
printf 'entered\n' >"$ENTERED_FIFO"
read -r _ <"$RELEASE_FIFO"
exec /usr/bin/ln "$@"
STUB
cat <<'STUB' >"$waiter_stubs/flock"
#!/bin/sh
printf '%s\n' "$$" >"$WAITER_FIFO"
exec /usr/bin/flock "$@"
STUB
chmod +x "$mv_stubs/mv" "$ln_stubs/ln" "$ln_kill_stubs/ln" "$rl_stubs/readlink" "$conc_stubs/ln" "$waiter_stubs/flock" || exit 1

check "initial install succeeds" run_step 1.user.sh ""

mkdir -p "$tmp/data/compute-router-tray/bin/model-manager.new"
printf 'keep-dir\n' >"$tmp/data/compute-router-tray/bin/model-manager.new/marker"
printf 'keep-ext\n' >"$tmp/outside-marker"
ln -s "$tmp/outside-marker" "$tmp/data/compute-router-tray/bin/compute-router-tray.new"
check "failed build keeps pre-existing .new directory and symlink target" step_fails 1.user.sh "" compute-router-tray
check "failed build preserved .new dir marker" [ "$(cat "$tmp/data/compute-router-tray/bin/model-manager.new/marker")" = "keep-dir" ]
check "failed build preserved outside symlink target" [ "$(cat "$tmp/outside-marker")" = "keep-ext" ]
check "successful install keeps pre-existing .new directory and symlink target" run_step 1.user.sh ""
check "successful install preserved .new dir marker" [ "$(cat "$tmp/data/compute-router-tray/bin/model-manager.new/marker")" = "keep-dir" ]
check "successful install preserved outside symlink target" [ "$(cat "$tmp/outside-marker")" = "keep-ext" ]
rm -rf -- "$tmp/data/compute-router-tray/bin/model-manager.new" "$tmp/data/compute-router-tray/bin/compute-router-tray.new" "$tmp/outside-marker"

write_v1_bins
check "partial upgrade failure in window build fails 1.user.sh" step_fails 1.user.sh "" model-manager-window
check "partial upgrade failure keeps all three v1 binaries" all_bins_v1

for fail_bin in compute-router-tray model-manager model-manager-window; do
	write_v1_bins
	check "publication mv failure on $fail_bin fails 1.user.sh" \
		run_in_mod_fails 1.user.sh PATH="$mv_stubs:$stubs:/usr/bin:/bin" MV_FAIL="$fail_bin" \
		CARGO_LOG="$cargo_log" XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME="$tmp/bin"
	check "publication mv failure on $fail_bin rolls back to all v1 binaries" all_bins_v1
done

write_v1_bins
rm -f "$tmp/bin/model-manager-window"
check "link creation failure fails 1.user.sh" \
	run_in_mod_fails 1.user.sh PATH="$ln_stubs:$stubs:/usr/bin:/bin" \
	CARGO_LOG="$cargo_log" XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME="$tmp/bin"
check "link creation failure rolls back to all v1 binaries" all_bins_v1
check "link creation failure leaves no symlink" [ ! -L "$tmp/bin/model-manager-window" ]

for kill_bin in compute-router-tray model-manager; do
	write_v1_bins
	check "SIGTERM after moving $kill_bin fails 1.user.sh" \
		run_in_mod_fails 1.user.sh PATH="$mv_stubs:$stubs:/usr/bin:/bin" MV_KILL_AFTER="$kill_bin" \
		CARGO_LOG="$cargo_log" XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME="$tmp/bin"
	check "SIGTERM after moving $kill_bin rolls back to all v1 binaries" all_bins_v1
done

write_v1_bins
check "failed rollback keeps backup copies and reports them" \
	run_in_mod_fails_logged 1.user.sh PATH="$mv_stubs:$stubs:/usr/bin:/bin" \
	MV_FAIL=model-manager MV_FAIL_RESTORE=1 CARGO_LOG="$cargo_log" \
	XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME="$tmp/bin"
kept_backup=$(sed -n 's/^rollback failed; previous binaries kept in //p' "$err_log")
check "failed rollback reports kept backup directory" [ -n "$kept_backup" ]
check "kept backup preserves previous tray binary" \
	grep -Fq "compute-router-tray-v1" "$kept_backup/compute-router-tray"
rm -rf -- "$kept_backup"

write_v1_bins
check "read-only bin dir during rollback still fails 1.user.sh" \
	run_in_mod_fails_logged 1.user.sh PATH="$mv_stubs:$stubs:/usr/bin:/bin" \
	MV_CHMOD_RO_AFTER=compute-router-tray CARGO_LOG="$cargo_log" \
	XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME="$tmp/bin"
chmod 755 "$tmp/data/compute-router-tray/bin"
ro_backup=$(sed -n 's/^rollback failed; previous binaries kept in //p' "$err_log")
check "read-only bin dir rollback still reports kept backup directory" [ -n "$ro_backup" ]
check "read-only kept backup preserves previous tray binary" \
	grep -Fq "compute-router-tray-v1" "$ro_backup/compute-router-tray"
rm -rf -- "$ro_backup" "$tmp/data/compute-router-tray/bin"/.stage-*

rm -rf -- "$tmp/data/compute-router-tray" "$tmp/bin/model-manager-window"
check "SIGTERM after ln on fresh install fails 1.user.sh" \
	run_in_mod_fails 1.user.sh PATH="$ln_kill_stubs:$stubs:/usr/bin:/bin" \
	CARGO_LOG="$cargo_log" XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME="$tmp/bin"
check "SIGTERM after ln on fresh install leaves no tray binary" [ ! -e "$tmp/data/compute-router-tray/bin/compute-router-tray" ]
check "SIGTERM after ln on fresh install leaves no dangling symlink" [ ! -L "$tmp/bin/model-manager-window" ]

rm -rf -- "$tmp/data/compute-router-tray" "$tmp/bin/model-manager-window"
mkfifo "$tmp/entered.fifo" "$tmp/release.fifo" "$tmp/waiter.fifo" || exit 1
(cd "$mod" && env PATH="$conc_stubs:$stubs:/usr/bin:/bin" \
	ENTERED_FIFO="$tmp/entered.fifo" RELEASE_FIFO="$tmp/release.fifo" \
	CARGO_LOG="$cargo_log" XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" \
	XDG_BIN_HOME="$tmp/bin" sh ./1.user.sh) &
pid1=$!
entered=$(timeout 10 cat "$tmp/entered.fifo") || entered=""
check "first concurrent installer reaches link creation" [ "$entered" = "entered" ]
check "installer holds exclusive install.lock during link creation" \
	lock_is_held "$tmp/cache/compute-router-tray/install.lock"
(cd "$mod" && env PATH="$waiter_stubs:$stubs:/usr/bin:/bin" \
	WAITER_FIFO="$tmp/waiter.fifo" \
	CARGO_LOG="$cargo_log" XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" \
	XDG_BIN_HOME="$tmp/bin" sh ./1.user.sh) &
pid2=$!
flock_pid=$(timeout 10 cat "$tmp/waiter.fifo") || flock_pid=""
waiter_blocked=0
if [ -n "$flock_pid" ]; then
	deadline=$(($(date +%s) + 5))
	while [ "$(date +%s)" -lt "$deadline" ]; do
		comm=$(cat "/proc/$flock_pid/comm" 2>/dev/null) || comm=""
		wchan=$(cat "/proc/$flock_pid/wchan" 2>/dev/null) || wchan=""
		if [ "$comm" = "flock" ]; then
			case $wchan in
				*lock*)
					waiter_blocked=1
					break
					;;
			esac
		fi
		case $(ps -o stat= -p "$flock_pid" 2>/dev/null) in
			'' | Z*) break ;;
		esac
		sleep 0.02
	done
fi
check "second concurrent installer blocks on install.lock" [ "$waiter_blocked" -eq 1 ]
check "second concurrent installer waits without creating window symlink" [ ! -L "$tmp/bin/model-manager-window" ]
printf 'go\n' | timeout 10 tee "$tmp/release.fifo" >/dev/null || kill -TERM "$pid1" "$pid2" 2>/dev/null || :
wait "$pid1"
s1=$?
wait "$pid2"
s2=$?
check "first concurrent installer succeeds" [ "$s1" -eq 0 ]
check "second concurrent installer succeeds" [ "$s2" -eq 0 ]
check "concurrent installers leave all v2 binaries" all_bins_v2
check "concurrent installers leave valid window symlink" \
	[ "$(readlink -- "$tmp/bin/model-manager-window")" = "$tmp/data/compute-router-tray/bin/model-manager-window" ]

check "r1.user.sh fails when readlink fails" \
	run_in_mod_fails r1.user.sh PATH="$rl_stubs:$stubs:/usr/bin:/bin" \
	XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME="$tmp/bin"
check "readlink failure keeps installed data intact" [ -d "$tmp/data/compute-router-tray" ]

chmod 444 "$tmp/bin"
check "r1.user.sh fails when XDG_BIN_HOME is not searchable" step_fails r1.user.sh ""
check "non-searchable XDG_BIN_HOME keeps installed data intact" [ -d "$tmp/data/compute-router-tray" ]
chmod 555 "$tmp/bin"
check "r1.user.sh fails when symlink cannot be removed" step_fails r1.user.sh ""
check "failed r1.user.sh keeps installed data intact" [ -d "$tmp/data/compute-router-tray" ]
chmod 755 "$tmp/bin"

mkdir -p "$tmp/locked-parent/bin" || exit 1
ln -s "$tmp/data/compute-router-tray/bin/model-manager-window" "$tmp/locked-parent/bin/model-manager-window"
chmod 444 "$tmp/locked-parent"
check "r1.user.sh fails when parent of XDG_BIN_HOME is not searchable" \
	run_in_mod_fails r1.user.sh PATH="$stubs:/usr/bin:/bin" \
	XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME="$tmp/locked-parent/bin"
check "non-searchable parent keeps installed data intact" [ -d "$tmp/data/compute-router-tray" ]
check "1.user.sh fails when parent of XDG_BIN_HOME is not searchable" \
	run_in_mod_fails 1.user.sh PATH="$stubs:/usr/bin:/bin" CARGO_LOG="$cargo_log" \
	XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_BIN_HOME="$tmp/locked-parent/bin"
chmod 755 "$tmp/locked-parent"

finish_tests
