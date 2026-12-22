#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
script="$root/modules/systemd/1.user.systemctl.sh"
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

cat <<'EOF' >"$tmp/systemctl"
#!/bin/sh
printf '%s\n' "$*" >>"$CALLS_FILE"
if [ -n "${FAIL_ON:-}" ] && [ "${2:-}" = "$FAIL_ON" ]; then
	exit 1
fi
EOF
chmod +x "$tmp/systemctl" || exit 1

calls="$tmp/calls"
if PATH="$tmp:/usr/bin:/bin" CALLS_FILE="$calls" sh "$script"; then
	expected='--user daemon-reload
--user enable user-service-watcher.service environment-watcher.service daemon-reload.service
--user try-restart user-service-watcher.service environment-watcher.service'
	got=$(cat "$calls")
	if [ "$got" = "$expected" ]; then
		pass "systemd 1.user.systemctl.sh reloads, enables and try-restarts watchers in order"
	else
		fail "unexpected systemctl calls: $got"
	fi
else
	fail "systemd 1.user.systemctl.sh exited non-zero on happy path"
fi

for verb in daemon-reload enable try-restart; do
	: >"$calls"
	if PATH="$tmp:/usr/bin:/bin" CALLS_FILE="$calls" FAIL_ON="$verb" sh "$script"; then
		fail "systemd 1.user.systemctl.sh succeeded when $verb failed"
	else
		pass "systemd 1.user.systemctl.sh fails when $verb fails"
	fi
done

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
