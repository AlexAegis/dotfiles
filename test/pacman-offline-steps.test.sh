#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
mod="$root/modules/pacman-offline"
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
		-e "s|/etc/|$fake_root/etc/|g" \
		-e "s|/usr/local/bin|$fake_root/usr/local/bin|g" \
		-e "s|/usr/bin/pacman-offline|$fake_root/usr/bin/pacman-offline|g" \
		-e "s|/var/cache/pacman/pkg|$fake_root/var/cache/pacman/pkg|g" \
		-e "s|/system-update|$fake_root/system-update|g" \
		-e "s|/run/systemd/system/|$fake_root/run/systemd/system/|g" \
		"$src" >"$dst" || exit 1
	chmod +x "$dst" || exit 1
	grep -Fq -- "$fake_root" "$dst" || {
		fail "rewrite_script did not rewrite any path in $src"
		exit 1
	}
}

test_install_script() {
	d="$tmp/install"
	mkdir -p "$d/bin" "$d/root/etc" || exit 1
	rewrite_script "$mod/1.root.sh" "$d/1.root.sh" "$d/root"

	write_stub "$d/bin/pacman" <<'EOF'
[ "${TEST_PKG_INSTALLED:-1}" = 1 ]
EOF
	write_stub "$d/bin/systemctl" <<EOF
printf '%s\n' "\$*" >>"$d/systemctl.log"
EOF

	printf '[options]\n' >"$d/root/etc/pacman.conf"
	if (cd "$mod" && env PATH="$d/bin:$PATH" TEST_PKG_INSTALLED=0 sh "$d/1.root.sh"); then
		fail "1.root.sh succeeded without pacman-offline package"
	elif [ ! -e "$d/root/etc/pacman.d/offline.conf" ] &&
		! grep -q 'offline.conf' "$d/root/etc/pacman.conf"; then
		pass "1.root.sh aborts before editing files when pacman-offline is missing"
	else
		fail "1.root.sh modified files even when pacman-offline was missing"
	fi

	printf '[core]\n' >"$d/root/etc/pacman.conf"
	if (cd "$mod" && env PATH="$d/bin:$PATH" sh "$d/1.root.sh"); then
		fail "1.root.sh succeeded when [options] was missing from pacman.conf"
	else
		pass "1.root.sh fails when [options] is missing from pacman.conf"
	fi

	rm -rf -- "${d:?}/root" "$d/systemctl.log"
	mkdir -p "$d/root/etc" || exit 1
	printf '[options]   \n#Include = %s/root/etc/pacman.d/offline.conf\nColor\n' "$d" \
		>"$d/root/etc/pacman.conf"
	if (
		umask 077
		cd "$mod" && env PATH="$d/bin:$PATH" sh "$d/1.root.sh"
	); then
		pass "1.root.sh installs with trailing spaces and commented Include under umask 077"
	else
		fail "1.root.sh failed under umask 077"
		return
	fi

	bad_mode=0
	for f in \
		"$d/root/etc/pacman.d/offline.conf" \
		"$d/root/etc/pacman.d/hooks/pacman-offline-schedule.hook" \
		"$d/root/etc/systemd/system/pacman-offline-schedule.service" \
		"$d/root/etc/systemd/system/pacman-offline-schedule.timer" \
		"$d/root/etc/systemd/system/pacman-offline.service.d/run-with-bash.conf" \
		"$d/root/etc/systemd/system/pacman-offline.service.d/network.conf" \
		"$d/root/etc/systemd/system/pacman-offline-done-reboot.service.d/full-reboot.conf"; do
		mode=$(stat -c '%a' "$f" 2>/dev/null)
		if [ "$mode" != 644 ]; then
			fail "1.root.sh installed $f with mode $mode (expected 644)"
			bad_mode=1
		fi
	done
	for f in \
		"$d/root/usr/local/bin/pacman-offline-schedule" \
		"$d/root/usr/local/bin/pacman-idle-wait"; do
		mode=$(stat -c '%a' "$f" 2>/dev/null)
		if [ "$mode" != 755 ]; then
			fail "1.root.sh installed $f with mode $mode (expected 755)"
			bad_mode=1
		fi
	done
	[ "$bad_mode" -eq 0 ] &&
		pass "1.root.sh sets 644 on config/units and 755 on helpers under umask 077"

	if [ "$(readlink "$d/root/etc/pacman.d/hooks/99-pacman-offline.hook")" = /dev/null ]; then
		pass "1.root.sh masks 99-pacman-offline.hook to /dev/null"
	else
		fail "1.root.sh did not mask 99-pacman-offline.hook to /dev/null"
	fi

	expected_ctl=$(printf '%s\n' \
		'daemon-reload' \
		'enable --now pacman-offline-schedule.timer' \
		'start --no-block pacman-offline-schedule.service')
	if [ "$(cat "$d/systemctl.log")" = "$expected_ctl" ]; then
		pass "1.root.sh reloads systemd, enables timer and starts schedule service"
	else
		fail "1.root.sh ran unexpected systemctl commands"
	fi

	include_count=$(grep -cxF "Include = $d/root/etc/pacman.d/offline.conf" \
		"$d/root/etc/pacman.conf")
	if [ "$include_count" -eq 1 ]; then
		pass "1.root.sh adds exact Include line despite commented Include"
	else
		fail "1.root.sh wrote $include_count exact Include lines (expected 1)"
	fi

	(cd "$mod" && env PATH="$d/bin:$PATH" sh "$d/1.root.sh") ||
		fail "1.root.sh failed on second idempotent run"
	include_count=$(grep -cxF "Include = $d/root/etc/pacman.d/offline.conf" \
		"$d/root/etc/pacman.conf")
	if [ "$include_count" -eq 1 ]; then
		pass "1.root.sh keeps one Include line in pacman.conf across reruns"
	else
		fail "1.root.sh wrote $include_count Include lines on rerun (expected 1)"
	fi
}

setup_remove_case() {
	case_dir="$1"
	rm -rf -- "${case_dir:?}"
	mkdir -p "$case_dir/bin" "$case_dir/root/etc/pacman.d/hooks" \
		"$case_dir/root/etc/systemd/system/pacman-offline.service.d" \
		"$case_dir/root/etc/systemd/system/pacman-offline-done-reboot.service.d" \
		"$case_dir/root/usr/bin" "$case_dir/root/usr/local/bin" \
		"$case_dir/root/run/systemd/system" "$case_dir/root/var/cache/pacman/pkg" ||
		exit 1
	rewrite_script "$mod/r0.root.sh" "$case_dir/r0.root.sh" "$case_dir/root"
	printf '[options]\nInclude = %s/root/etc/pacman.d/offline.conf\nColor\n' \
		"$case_dir" >"$case_dir/root/etc/pacman.conf"
	: >"$case_dir/root/etc/pacman.d/offline.conf"
	ln -sfT /dev/null "$case_dir/root/etc/pacman.d/hooks/99-pacman-offline.hook"
	for f in \
		"$case_dir/root/etc/pacman.d/hooks/pacman-offline-schedule.hook" \
		"$case_dir/root/usr/local/bin/pacman-offline-schedule" \
		"$case_dir/root/usr/local/bin/pacman-idle-wait" \
		"$case_dir/root/etc/systemd/system/pacman-offline-schedule.service" \
		"$case_dir/root/etc/systemd/system/pacman-offline-schedule.timer" \
		"$case_dir/root/etc/systemd/system/pacman-offline.service.d/run-with-bash.conf" \
		"$case_dir/root/etc/systemd/system/pacman-offline.service.d/network.conf" \
		"$case_dir/root/etc/systemd/system/pacman-offline-done-reboot.service.d/full-reboot.conf"; do
		: >"$f"
	done
	write_stub "$case_dir/bin/pacman" <<'EOF'
[ "${TEST_PKG_INSTALLED:-1}" = 1 ]
EOF
	write_stub "$case_dir/bin/systemctl" <<EOF
printf '%s\n' "\$*" >>"$case_dir/systemctl.log"
EOF
	write_stub "$case_dir/root/usr/bin/pacman-offline" <<EOF
printf 'abort:%s\n' "\$*" >>"$case_dir/abort.log"
EOF
}

assert_removed_files() {
	base="$1"
	leftover=0
	for f in \
		"$base/etc/pacman.d/hooks/pacman-offline-schedule.hook" \
		"$base/usr/local/bin/pacman-offline-schedule" \
		"$base/usr/local/bin/pacman-idle-wait" \
		"$base/etc/systemd/system/pacman-offline-schedule.service" \
		"$base/etc/systemd/system/pacman-offline-schedule.timer" \
		"$base/etc/systemd/system/pacman-offline.service.d/run-with-bash.conf" \
		"$base/etc/systemd/system/pacman-offline.service.d/network.conf" \
		"$base/etc/systemd/system/pacman-offline-done-reboot.service.d/full-reboot.conf"; do
		[ ! -e "$f" ] || {
			fail "r0.root.sh left installed file $f"
			leftover=1
		}
	done
	[ "$leftover" -eq 0 ]
}

test_remove_script() {
	d="$tmp/remove"

	setup_remove_case "$d"
	mkdir -p "$d/other" || exit 1
	ln -s "$d/other" "$d/root/system-update" || exit 1
	: >"$d/root/run/systemd/system/systemd-reboot.service"
	if env PATH="$d/bin:$PATH" sh "$d/r0.root.sh" &&
		[ ! -e "$d/abort.log" ] &&
		[ "$(readlink "$d/root/system-update")" = "$d/other" ]; then
		pass "r0.root.sh never touches foreign /system-update pointing to existing dir"
	else
		fail "r0.root.sh touched foreign /system-update"
	fi

	setup_remove_case "$d"
	ln -s "$d/root/does-not-exist" "$d/root/system-update" || exit 1
	: >"$d/root/run/systemd/system/systemd-reboot.service"
	if env PATH="$d/bin:$PATH" sh "$d/r0.root.sh" &&
		[ ! -e "$d/abort.log" ] &&
		[ -L "$d/root/system-update" ]; then
		pass "r0.root.sh never touches foreign dangling /system-update symlink"
	else
		fail "r0.root.sh touched foreign dangling /system-update symlink"
	fi

	setup_remove_case "$d"
	: >"$d/root/system-update"
	: >"$d/root/run/systemd/system/systemd-reboot.service"
	if env PATH="$d/bin:$PATH" sh "$d/r0.root.sh" &&
		[ ! -e "$d/abort.log" ] &&
		[ -f "$d/root/system-update" ]; then
		pass "r0.root.sh never touches foreign regular file /system-update"
	else
		fail "r0.root.sh touched foreign regular file /system-update"
	fi

	setup_remove_case "$d"
	ln -s "$d/root/var/cache/pacman/pkg" "$d/root/system-update" || exit 1
	if env PATH="$d/bin:$PATH" sh "$d/r0.root.sh" &&
		[ "$(cat "$d/abort.log")" = 'abort:-a' ]; then
		pass "r0.root.sh aborts owned /system-update"
	else
		fail "r0.root.sh did not abort owned /system-update"
	fi

	setup_remove_case "$d"
	: >"$d/root/run/systemd/system/systemd-reboot.service"
	if env PATH="$d/bin:$PATH" sh "$d/r0.root.sh" &&
		[ "$(cat "$d/abort.log")" = 'abort:-a' ]; then
		pass "r0.root.sh aborts dangling systemd-reboot.service file when /system-update is absent"
	else
		fail "r0.root.sh did not abort dangling systemd-reboot.service file"
	fi

	setup_remove_case "$d"
	ln -s /nonexistent "$d/root/run/systemd/system/systemd-poweroff.service" || exit 1
	if env PATH="$d/bin:$PATH" sh "$d/r0.root.sh" &&
		[ "$(cat "$d/abort.log")" = 'abort:-a' ]; then
		pass "r0.root.sh aborts dangling override symlink when /system-update is absent"
	else
		fail "r0.root.sh did not abort dangling override symlink"
	fi

	setup_remove_case "$d"
	rm -f -- "$d/root/usr/bin/pacman-offline"
	ln -s "$d/root/var/cache/pacman/pkg" "$d/root/system-update" || exit 1
	: >"$d/root/run/systemd/system/systemd-reboot.service"
	if env PATH="$d/bin:$PATH" sh "$d/r0.root.sh" &&
		[ ! -e "$d/abort.log" ] &&
		grep -qx 'daemon-reload' "$d/systemctl.log"; then
		pass "r0.root.sh succeeds without calling -a when /usr/bin/pacman-offline is absent"
	else
		fail "r0.root.sh failed when /usr/bin/pacman-offline was absent"
	fi

	setup_remove_case "$d"
	: >"$d/root/etc/systemd/system/pacman-offline.service.d/99-user.conf"
	if env PATH="$d/bin:$PATH" sh "$d/r0.root.sh" &&
		assert_removed_files "$d/root" &&
		[ -e "$d/root/etc/systemd/system/pacman-offline.service.d/99-user.conf" ] &&
		[ ! -d "$d/root/etc/systemd/system/pacman-offline-done-reboot.service.d" ]; then
		pass "r0.root.sh preserves non-empty drop-in dir with sibling user file"
	else
		fail "r0.root.sh failed on non-empty drop-in dir with sibling user file"
	fi

	setup_remove_case "$d"
	expected_ctl=$(printf '%s\n' \
		'disable --now pacman-offline-schedule.timer' \
		'stop pacman-offline-schedule.service' \
		'daemon-reload')
	expected_conf=$(printf '[options]\nColor\n')
	if env PATH="$d/bin:$PATH" sh "$d/r0.root.sh" &&
		assert_removed_files "$d/root" &&
		[ ! -e "$d/abort.log" ] &&
		[ "$(cat "$d/root/etc/pacman.conf")" = "$expected_conf" ] &&
		[ "$(cat "$d/systemctl.log")" = "$expected_ctl" ] &&
		[ ! -d "$d/root/etc/systemd/system/pacman-offline.service.d" ] &&
		[ ! -d "$d/root/etc/systemd/system/pacman-offline-done-reboot.service.d" ] &&
		[ -e "$d/root/etc/pacman.d/offline.conf" ] &&
		[ -L "$d/root/etc/pacman.d/hooks/99-pacman-offline.hook" ]; then
		pass "r0.root.sh cleans installed files, pacman.conf, units and empty drop-in dirs"
	else
		fail "r0.root.sh did not clean installed files, pacman.conf, units and empty drop-in dirs"
	fi

	rm -f -- "$d/systemctl.log"
	if [ ! -d "$d/root/etc/systemd/system/pacman-offline.service.d" ] &&
		[ ! -d "$d/root/etc/systemd/system/pacman-offline-done-reboot.service.d" ] &&
		env PATH="$d/bin:$PATH" TEST_PKG_INSTALLED=0 sh "$d/r0.root.sh" &&
		[ "$(cat "$d/systemctl.log")" = 'daemon-reload' ] &&
		[ ! -e "$d/root/etc/pacman.d/offline.conf" ] &&
		[ ! -L "$d/root/etc/pacman.d/hooks/99-pacman-offline.hook" ]; then
		pass "r0.root.sh succeeds when drop-in dirs are absent and removes orphaned config"
	else
		fail "r0.root.sh failed on rerun with missing drop-in dirs or orphaned config"
	fi
}

test_install_script
test_remove_script

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
