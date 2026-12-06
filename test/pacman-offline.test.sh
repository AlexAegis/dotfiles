#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
res="$root/modules/pacman-offline/resources"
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

write_stub() {
	{
		printf '#!/bin/sh\n'
		cat
	} >"$1" || exit 1
	chmod +x "$1" || exit 1
}

rewrite_script() {
	src="$1"
	dst="$2"
	fake_root="$3"
	sed \
		-e "s|/usr/bin/pacman-offline|$fake_root/usr/bin/pacman-offline|g" \
		-e "s|/var/cache/pacman/pkg|$fake_root/var/cache/pacman/pkg|g" \
		-e "s|/var/lib/pacman/db.lck|$fake_root/var/lib/pacman/db.lck|g" \
		-e "s|/system-update|$fake_root/system-update|g" \
		-e "s|/run/systemd/system/|$fake_root/run/systemd/system/|g" \
		"$src" >"$dst" || exit 1
	chmod +x "$dst" || exit 1
	grep -Fq -- "$fake_root" "$dst" || {
		fail "rewrite_script did not rewrite any path in $src"
		exit 1
	}
}

setup_schedule_case() {
	case_dir="$1"
	rm -rf -- "${case_dir:?}"
	mkdir -p "$case_dir/bin" "$case_dir/root/usr/bin" \
		"$case_dir/root/run/systemd/system" "$case_dir/root/var/cache/pacman/pkg" ||
		exit 1
	rewrite_script "$res/pacman-offline-schedule" \
		"$case_dir/schedule" "$case_dir/root"
	write_stub "$case_dir/bin/systemctl" <<'EOF'
printf '%s\n' "${TEST_ACTIVE_STATE:-inactive}"
EOF
	write_stub "$case_dir/root/usr/bin/pacman-offline" <<EOF
printf 'call:%s\n' "\$*" >>"$case_dir/calls"
if [ "\$1" = -a ]; then
	exit "\${TEST_ABORT_EXIT:-0}"
fi
if [ "\${TEST_CREATE_LINK:-0}" = 1 ]; then
	ln -s "$case_dir/root/var/cache/pacman/pkg" "$case_dir/root/system-update"
	: >"$case_dir/root/run/systemd/system/systemd-reboot.service"
	: >"$case_dir/root/run/systemd/system/systemd-poweroff.service"
fi
exit "\${TEST_MAIN_EXIT:-0}"
EOF
}

test_pacman_offline_schedule() {
	d="$tmp/sched"

	setup_schedule_case "$d"
	mkdir -p "$d/other" || exit 1
	ln -s "$d/other" "$d/root/system-update" || exit 1
	if env PATH="$d/bin:$PATH" sh "$d/schedule" && [ ! -e "$d/calls" ]; then
		pass "schedule skips foreign /system-update pointing to existing dir"
	else
		fail "schedule did not skip foreign /system-update pointing to existing dir"
	fi

	setup_schedule_case "$d"
	ln -s "$d/root/does-not-exist" "$d/root/system-update" || exit 1
	if env PATH="$d/bin:$PATH" sh "$d/schedule" && [ ! -e "$d/calls" ]; then
		pass "schedule skips dangling /system-update symlink"
	else
		fail "schedule did not skip dangling /system-update symlink"
	fi

	setup_schedule_case "$d"
	: >"$d/root/system-update"
	if env PATH="$d/bin:$PATH" sh "$d/schedule" && [ ! -e "$d/calls" ]; then
		pass "schedule skips non-symlink /system-update file"
	else
		fail "schedule did not skip non-symlink /system-update file"
	fi

	setup_schedule_case "$d"
	mkdir -p "$d/root/system-update" || exit 1
	if env PATH="$d/bin:$PATH" sh "$d/schedule" && [ ! -e "$d/calls" ]; then
		pass "schedule skips non-symlink /system-update directory"
	else
		fail "schedule did not skip non-symlink /system-update directory"
	fi

	for state in active activating; do
		setup_schedule_case "$d"
		if env PATH="$d/bin:$PATH" TEST_ACTIVE_STATE="$state" sh "$d/schedule" &&
			[ ! -e "$d/calls" ]; then
			pass "schedule skips when pacman-offline.service is $state"
		else
			fail "schedule did not skip when pacman-offline.service is $state"
		fi
	done

	setup_schedule_case "$d"
	if env PATH="$d/bin:$PATH" TEST_CREATE_LINK=1 sh "$d/schedule" &&
		[ "$(cat "$d/calls")" = 'call:' ]; then
		pass "schedule runs pacman-offline once when it creates /system-update and overrides"
	else
		fail "schedule did not skip -a when /system-update and overrides existed"
	fi

	setup_schedule_case "$d"
	if env PATH="$d/bin:$PATH" sh "$d/schedule" &&
		[ "$(cat "$d/calls")" = 'call:' ]; then
		pass "schedule runs pacman-offline once with no link and no overrides"
	else
		fail "schedule did not skip -a when no overrides existed"
	fi

	setup_schedule_case "$d"
	: >"$d/root/run/systemd/system/systemd-reboot.service"
	expected=$(printf 'call:\ncall:-a')
	if env PATH="$d/bin:$PATH" sh "$d/schedule" &&
		[ "$(cat "$d/calls")" = "$expected" ]; then
		pass "schedule runs -a for dangling systemd-reboot.service file"
	else
		fail "schedule did not run -a for dangling systemd-reboot.service file"
	fi

	setup_schedule_case "$d"
	ln -s /nonexistent "$d/root/run/systemd/system/systemd-poweroff.service" || exit 1
	if env PATH="$d/bin:$PATH" sh "$d/schedule" &&
		[ "$(cat "$d/calls")" = "$expected" ]; then
		pass "schedule runs -a for dangling systemd-poweroff.service symlink"
	else
		fail "schedule did not run -a for dangling systemd-poweroff.service symlink"
	fi

	setup_schedule_case "$d"
	: >"$d/root/run/systemd/system/systemd-reboot.service"
	rc=0
	env PATH="$d/bin:$PATH" TEST_ABORT_EXIT=5 sh "$d/schedule" || rc=$?
	if [ "$rc" -eq 5 ] && [ "$(cat "$d/calls")" = "$expected" ]; then
		pass "schedule propagates non-zero exit status from pacman-offline -a"
	else
		fail "schedule returned $rc on failing -a (expected 5)"
	fi

	setup_schedule_case "$d"
	: >"$d/root/run/systemd/system/systemd-reboot.service"
	rc=0
	env PATH="$d/bin:$PATH" TEST_MAIN_EXIT=2 TEST_ABORT_EXIT=5 sh "$d/schedule" || rc=$?
	if [ "$rc" -eq 2 ] && [ "$(cat "$d/calls")" = "$expected" ]; then
		pass "schedule keeps primary failure status when both runs fail"
	else
		fail "schedule returned $rc when both runs failed (expected 2)"
	fi
}

test_pacman_idle_wait() {
	d="$tmp/wait"
	mkdir -p "$d/bin" "$d/root/var/lib/pacman" || exit 1
	rewrite_script "$res/pacman-idle-wait" "$d/wait" "$d/root"

	write_stub "$d/bin/systemctl" <<'EOF'
printf '%s\n' "${TEST_ACTIVE_STATE:-inactive}"
EOF
	write_stub "$d/bin/pgrep" <<EOF
if [ -n "\${TEST_PGREP_BUSY_ON:-}" ]; then
	n=\$(wc -l <"$d/sleeps")
	[ "\$n" -eq "\$TEST_PGREP_BUSY_ON" ] && exit 0
fi
exit 1
EOF
	write_stub "$d/bin/sleep" <<EOF
printf 'sleep %s\n' "\$*" >>"$d/sleeps"
if [ -n "\${TEST_UNLOCK_AFTER:-}" ]; then
	n=\$(wc -l <"$d/sleeps")
	[ "\$n" -lt "\$TEST_UNLOCK_AFTER" ] || rm -f -- "$d/root/var/lib/pacman/db.lck"
fi
EOF

	for state in active activating; do
		rm -f -- "$d/sleeps"
		if env PATH="$d/bin:$PATH" TEST_ACTIVE_STATE="$state" sh "$d/wait" &&
			[ ! -e "$d/sleeps" ]; then
			pass "idle-wait exits immediately when pacman-offline.service is $state"
		else
			fail "idle-wait did not exit immediately when pacman-offline.service is $state"
		fi
	done

	rm -f -- "$d/sleeps" "$d/root/var/lib/pacman/db.lck"
	if env PATH="$d/bin:$PATH" sh "$d/wait" &&
		[ "$(wc -l <"$d/sleeps")" -eq 3 ]; then
		pass "idle-wait waits for 3 idle checks when inactive"
	else
		fail "idle-wait did not run 3 idle checks"
	fi

	rm -f -- "$d/sleeps"
	: >"$d/root/var/lib/pacman/db.lck"
	if env PATH="$d/bin:$PATH" TEST_UNLOCK_AFTER=2 sh "$d/wait" &&
		[ "$(wc -l <"$d/sleeps")" -eq 4 ]; then
		pass "idle-wait resets counter while db.lck exists"
	else
		fail "idle-wait did not reset counter while db.lck existed"
	fi

	rm -f -- "$d/sleeps" "$d/root/var/lib/pacman/db.lck"
	if env PATH="$d/bin:$PATH" TEST_PGREP_BUSY_ON=2 sh "$d/wait" &&
		[ "$(wc -l <"$d/sleeps")" -eq 5 ]; then
		pass "idle-wait resets non-zero counter when pgrep reports busy on check 2"
	else
		fail "idle-wait did not reset non-zero counter when pgrep reported busy on check 2"
	fi
}

test_pacman_offline_schedule
test_pacman_idle_wait

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
