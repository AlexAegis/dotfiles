#!/bin/sh

script_root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
helper="$script_root/modules/approval-queue/install-switch-proc.sh"
failures=0

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

pass() {
	printf 'ok: %s\n' "$1"
}

fail() {
	printf 'FAIL: %s\n' "$1"
	failures=$((failures + 1))
}

root=$tmp/data/approval-queue
runtime=$tmp/run/approval-queue
previous=$root/bin.previous
rollback=$root/bin.rollback
programs='aegis_command_center approval-queue-notify approval-queue-serve'
window_program=aegis_command_center
service_glob='approval-queue@*.service'
reopen_window=no
export root runtime previous rollback programs window_program service_glob reopen_window

# shellcheck source=/dev/null
. "$helper"

newline=$(printf '\nX')
newline=${newline%X}
zombie_newline="50 (foo${newline}bar) X) Z 1 2"
collapsed=$(printf '%s' "$zombie_newline" | tr '\n' ' ')

if stat_line_dead "$collapsed"; then
	pass "stat_line_dead detects zombie with newline and paren in comm"
else
	fail "stat_line_dead missed zombie with newline and paren in comm"
fi

if stat_line_dead '42 (aegis command) (1)) X 1 2'; then
	pass "stat_line_dead detects dead process with spaces and parens"
else
	fail "stat_line_dead missed dead process"
fi

if stat_line_dead '42 (aegis_command_center) S 1 2'; then
	fail "stat_line_dead treated sleeping live process as dead"
else
	pass "stat_line_dead treats live sleeping process as alive"
fi

non_utf8=$(printf '50 (foo\377\376bar) Z 1 2')
if LC_ALL=C.UTF-8 stat_line_dead "$non_utf8"; then
	pass "stat_line_dead detects zombie with non-UTF-8 comm under UTF-8 locale"
else
	fail "stat_line_dead missed zombie with non-UTF-8 comm under UTF-8 locale"
fi

for malformed in '42 (foo) ' 'Z malformed' ''; do
	rc=0
	stat_line_dead "$malformed" || rc=$?
	if [ "$rc" -eq 2 ]; then
		pass "stat_line_dead fails closed on malformed stat: $malformed"
	else
		fail "stat_line_dead returned $rc instead of 2 on: $malformed"
	fi
done

rc=0
printed=$(pid_stat_state sys 2>&1) || rc=$?
if [ "$rc" -eq 2 ] && [ -z "$printed" ]; then
	pass "pid_stat_state fails closed and prints nothing when stat does not open"
else
	fail "pid_stat_state returned $rc and printed: $printed"
fi

mkdir -p "$tmp/entries" || exit 1
: >"$tmp/entries/prompt" || exit 1
if check_locked_dir "$tmp/entries"; then
	pass "check_locked_dir accepts an entry without a lock"
else
	fail "check_locked_dir refused an entry without a lock"
fi

if [ "$(id -u)" -ne 0 ]; then
	chmod 000 "$tmp/entries/prompt" || exit 1
	rc=0
	printed=$(check_locked_dir "$tmp/entries" 2>&1) || rc=$?
	if [ "$rc" -eq 1 ] && [ "$printed" = "Queue busy or unavailable: $tmp/entries/prompt" ]; then
		pass "check_locked_dir prints only its refusal when an entry does not open"
	else
		fail "check_locked_dir returned $rc and printed: $printed"
	fi
fi

if exe_matches_window_target "$root/bin/aegis_command_center" &&
	exe_matches_window_target "$root/bin/native/aegis_command_center" &&
	exe_matches_window_target "$previous/aegis_command_center (deleted)" &&
	exe_matches_window_target "$previous/native/aegis_command_center (deleted)" &&
	exe_matches_window_target "$rollback/native/aegis_command_center" &&
	exe_matches_window_target "$root/.install.abc123/old/aegis_command_center" &&
	exe_matches_window_target "$root/.install.abc123/old/native/aegis_command_center"; then
	pass "exe_matches_window_target matches terminal and native window paths"
else
	fail "exe_matches_window_target missed valid window path"
fi

if exe_matches_window_target "$root/bin/sub/aegis_command_center" ||
	exe_matches_window_target "$root/bin/native/sub/aegis_command_center" ||
	exe_matches_window_target "$root/.install.abc123/sub/old/aegis_command_center" ||
	exe_matches_window_target "$root/.install.abc123/old/sub/aegis_command_center" ||
	exe_matches_window_target "$root/bin/approval-queue-notify"; then
	fail "exe_matches_window_target matched subdir or non-window binary"
else
	pass "exe_matches_window_target rejects subdir and non-window binaries"
fi

if exe_matches_managed_tree "$root/bin/sub/aegis_command_center" &&
	exe_matches_managed_tree "$root/bin/native/aegis_command_center" &&
	exe_matches_managed_tree "$previous/approval-queue-serve (deleted)"; then
	pass "exe_matches_managed_tree catches subdir and managed binaries for refusal"
else
	fail "exe_matches_managed_tree missed managed binary"
fi

if exe_matches_managed_tree "$root/bin/unrelated"; then
	fail "exe_matches_managed_tree matched unrelated binary"
else
	pass "exe_matches_managed_tree ignores unrelated binary"
fi

sleep 5 &
child_pid=$!
trap 'trap "" HUP INT TERM; kill "$child_pid" 2>/dev/null || :; wait "$child_pid" 2>/dev/null || :; rm -rf -- "${tmp:?}"' EXIT

mkdir -p "$tmp/bin-check" "$tmp/bin-match" || exit 1
printf '#!/bin/sh\nprintf "%%s\\n" "%s"\n' "$child_pid" >"$tmp/bin-check/ps"
chmod +x "$tmp/bin-check/ps" || exit 1
printf '#!/bin/sh\nprintf "%%s\\n" "%s/bin/aegis_command_center"\n' "$root" >"$tmp/bin-match/readlink"
chmod +x "$tmp/bin-match/readlink" || exit 1

if (
	# shellcheck disable=SC2329
	kill() { return 1; }
	PATH="$tmp/bin-check:/usr/bin:/bin" check_processes
); then
	pass "check_processes ignores unrelated live PID even when kill -0 fails"
else
	fail "check_processes falsely refused unrelated PID when kill -0 failed"
fi

if (
	# shellcheck disable=SC2329
	kill() { return 1; }
	PATH="$tmp/bin-match:/usr/bin:/bin" pid_matches_window "$child_pid"
); then
	fail "pid_matches_window matched target when kill -0 failed"
else
	pass "pid_matches_window requires kill -0 permission on matching window"
fi

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
