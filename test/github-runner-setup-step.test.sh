#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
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

stub="$tmp/aegis-runner"
cat <<'EOF' >"$stub"
#!/bin/sh
printf '%s\n' "$*" >"${TEST_ARGS_FILE:?}"
exit "${TEST_EXIT:-0}"
EOF
chmod +x "$stub" || exit 1

step="$tmp/4.root.sh"
sed "s|/usr/local/libexec/aegis-runner/aegis-runner|$stub|g" \
	"$root/modules/github-runner/4.root.sh" >"$step" || exit 1
if grep -q '/usr/local/libexec' "$step" || ! grep -q "$stub" "$step"; then
	printf 'FAIL: 4.root.sh no longer calls /usr/local/libexec/aegis-runner/aegis-runner\n'
	exit 1
fi

if env TEST_ARGS_FILE="$tmp/no-tty" sh "$step" </dev/null &&
	[ "$(cat "$tmp/no-tty")" = 'setup --non-interactive' ]; then
	pass "4.root.sh runs setup --non-interactive without a terminal"
else
	fail "4.root.sh did not pass --non-interactive without a terminal"
fi

if env TEST_ARGS_FILE="$tmp/status" TEST_EXIT=1 sh "$step" </dev/null; then
	fail "4.root.sh hid the failing exit status of aegis-runner setup"
else
	pass "4.root.sh returns the failing exit status of aegis-runner setup"
fi

if ! command -v script >/dev/null 2>&1; then
	printf 'skip: no script command for the terminal cases\n'
else
	script -qec "env TEST_ARGS_FILE='$tmp/tty' sh '$step'" \
		/dev/null </dev/null >/dev/null 2>&1
	if [ "$(cat "$tmp/tty" 2>/dev/null)" = 'setup' ]; then
		pass "4.root.sh runs the interactive setup on a terminal"
	else
		fail "4.root.sh did not run the interactive setup on a terminal"
	fi
	script -qec "env TEST_ARGS_FILE='$tmp/skip' AEGIS_RUNNER_SKIP_SETUP=1 sh '$step'" \
		/dev/null </dev/null >/dev/null 2>&1
	if [ "$(cat "$tmp/skip" 2>/dev/null)" = 'setup --non-interactive' ]; then
		pass "4.root.sh honors AEGIS_RUNNER_SKIP_SETUP=1 on a terminal"
	else
		fail "4.root.sh ignored AEGIS_RUNNER_SKIP_SETUP=1 on a terminal"
	fi
fi

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
