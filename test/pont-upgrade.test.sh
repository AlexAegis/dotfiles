#!/bin/sh

set -e

root=$(cd "$(dirname "$0")/.." && pwd)
script="$root/modules/pont-extra/XDG_BIN_HOME.pont-extra/pontupgrade"
tmp=$(mktemp -d)
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

mkdir -p "$tmp/bin" "$tmp/bin/dir-hook"
log="$tmp/calls.log"

fail() {
	printf 'FAIL: %s\n' "$*" >&2
	exit 1
}

write_stub() {
	printf '#!/bin/sh\n%s\n' "$2" >"$tmp/bin/$1"
	chmod +x "$tmp/bin/$1"
}

stub_uid() {
	cat >"$tmp/bin/id" <<EOF
#!/bin/sh
if [ "\$1" = -u ]; then
	echo "$1"
else
	/usr/bin/id "\$@"
fi
EOF
	chmod +x "$tmp/bin/id"
}

run_cmd() {
	env -i PATH="$tmp/bin:/usr/bin:/bin" HOME="$tmp" \
		PONT_POST_UPGRADE="$1" "$script"
}

run_cmd_with_shell() {
	env -i PATH="$tmp/bin:/usr/bin:/bin" HOME="$tmp" \
		PONT_POST_UPGRADE="$2" "$1" "$script"
}

run_cmd_unset() {
	env -i PATH="$tmp/bin:/usr/bin:/bin" HOME="$tmp" "$script"
}

run_cmd_with_preset() {
	env -i PATH="$tmp/bin:/usr/bin:/bin" HOME="$tmp" \
		PONT_UPGRADE_PRESET="$1" PONT_POST_UPGRADE=my-hook "$script"
}

stub_pont_with_presets() {
	write_stub pont \
		"printf 'pont %s\\n' \"\$*\" >>\"$log\"
[ \"\$1\" != \"$1\" ] || exit 6
[ \"\$1\" != -P ] || printf 'agent\\nai\\narch\\n'"
}

stub_uid 1000
write_stub pont "printf 'pont %s\\n' \"\$*\" >>\"$log\""
write_stub my-hook "printf 'hook\\n' >>\"$log\""
printf '#!/bin/sh\necho nonexec\n' >"$tmp/bin/nonexec-hook"

expected_pont_only='pont -p
pont -ox'

: >"$log"
run_cmd my-hook
expected_all='pont -p
pont -ox
hook'
[ "$(cat "$log")" = "$expected_all" ] ||
	fail "unexpected execution order: $(cat "$log")"

: >"$log"
run_cmd ''
[ "$(cat "$log")" = "$expected_pont_only" ] ||
	fail "unexpected execution with empty hook: $(cat "$log")"

: >"$log"
run_cmd_unset
[ "$(cat "$log")" = "$expected_pont_only" ] ||
	fail "unexpected execution with unset hook: $(cat "$log")"

: >"$log"
cat >"$tmp/bin/pont" <<EOF
#!/bin/sh
printf 'pont %s\n' "\$*" >>"$log"
if [ "\$1" = -ox ]; then
	printf '#!/bin/sh\nprintf "late\\n" >>"%s"\n' "$log" >"$tmp/bin/late-hook"
	chmod +x "$tmp/bin/late-hook"
fi
EOF
chmod +x "$tmp/bin/pont"
run_cmd late-hook
expected_late='pont -p
pont -ox
late'
[ "$(cat "$log")" = "$expected_late" ] ||
	fail "hook installed by pont -ox did not run: $(cat "$log")"
rm -f "$tmp/bin/late-hook"

: >"$log"
cat >"$tmp/bin/pont" <<EOF
#!/bin/sh
printf 'pont %s:%s\n' "\$*" "\${LC_ALL-}" >>"$log"
EOF
chmod +x "$tmp/bin/pont"
env -i PATH="$tmp/bin:/usr/bin:/bin" HOME="$tmp" \
	LC_ALL=en_US.UTF-8 PONT_POST_UPGRADE=my-hook "$script"
expected_locale='pont -p:en_US.UTF-8
pont -ox:en_US.UTF-8
hook'
[ "$(cat "$log")" = "$expected_locale" ] ||
	fail "pont did not inherit LC_ALL: $(cat "$log")"

: >"$log"
write_stub pont \
	"printf 'pont %s\\n' \"\$*\" >>\"$log\"
[ \"\$1\" = -p ] && exit 3
exit 0"
rc=0
run_cmd my-hook || rc=$?
[ "$rc" -eq 3 ] || fail "expected exit 3 from pont -p, got $rc"
[ "$(cat "$log")" = 'pont -p' ] ||
	fail "continued after pont -p failure: $(cat "$log")"

: >"$log"
write_stub pont \
	"printf 'pont %s\\n' \"\$*\" >>\"$log\"
[ \"\$1\" = -ox ] && exit 4
exit 0"
rc=0
run_cmd my-hook || rc=$?
[ "$rc" -eq 4 ] || fail "expected exit 4 from pont -ox, got $rc"
[ "$(cat "$log")" = "$expected_pont_only" ] ||
	fail "hook ran after pont -ox failure: $(cat "$log")"

: >"$log"
write_stub pont "printf 'pont %s\\n' \"\$*\" >>\"$log\""
write_stub my-hook "printf 'hook\\n' >>\"$log\"; exit 5"
rc=0
run_cmd my-hook || rc=$?
[ "$rc" -eq 5 ] || fail "expected exit 5 from hook, got $rc"

: >"$log"
stub_uid 0
rc=0
err=$(run_cmd my-hook 2>&1) || rc=$?
[ "$rc" -eq 1 ] || fail "root run exited $rc instead of 1"
[ "$err" = 'pontupgrade: run as a regular user, not root' ] ||
	fail "root error message mismatch: $err"
[ ! -s "$log" ] || fail "commands ran under root: $(cat "$log")"

utf8_bad=$(printf 'foo\303\251bar')
stub_uid 1000
for bad in 'a b' '/bin/true' 'foo;bar' '-flag' '.' '..' "$utf8_bad"; do
	: >"$log"
	rc=0
	err=$(env -i PATH="$tmp/bin:/usr/bin:/bin" HOME="$tmp" \
		LC_ALL=en_US.UTF-8 PONT_POST_UPGRADE="$bad" "$script" 2>&1) || rc=$?
	[ "$rc" -eq 1 ] || fail "invalid hook '$bad' exited $rc instead of 1"
	case "$err" in
		*'invalid PONT_POST_UPGRADE'*) ;;
		*) fail "invalid hook '$bad' error mismatch: $err" ;;
	esac
	[ ! -s "$log" ] ||
		fail "pont ran despite invalid PONT_POST_UPGRADE '$bad'"
done

for sh_name in sh dash bash; do
	sh_bin=$(command -v "$sh_name" 2>/dev/null) || continue
	for missing in nonexistent-cmd export if eval exit dir-hook nonexec-hook; do
		: >"$log"
		rc=0
		err=$(run_cmd_with_shell "$sh_bin" "$missing" 2>&1) || rc=$?
		[ "$rc" -eq 1 ] ||
			fail "$sh_name: non-executable hook '$missing' exited $rc"
		case "$err" in
			*'not found'*) ;;
			*) fail "$sh_name: hook '$missing' error mismatch: $err" ;;
		esac
		[ "$(cat "$log")" = "$expected_pont_only" ] ||
			fail "$sh_name: pont did not run before resolving '$missing'"
	done
done

write_stub my-hook "printf 'hook\\n' >>\"$log\""
stub_pont_with_presets no-failure

: >"$log"
run_cmd_with_preset ai
expected_preset='pont -p
pont -ox
pont -P
pont -bex +ai
hook'
[ "$(cat "$log")" = "$expected_preset" ] ||
	fail "unexpected execution with a preset: $(cat "$log")"

: >"$log"
run_cmd_with_preset ''
[ "$(cat "$log")" = "$expected_all" ] ||
	fail "unexpected execution with an empty preset: $(cat "$log")"

two_lines='ai
arch'
for unknown in a arc aii +ai 'ai arch' "$two_lines" x/ai a. -v 'ai ? true'; do
	: >"$log"
	rc=0
	err=$(run_cmd_with_preset "$unknown" 2>&1) || rc=$?
	[ "$rc" -eq 1 ] || fail "unknown preset '$unknown' exited $rc instead of 1"
	[ "$err" = "pontupgrade: PONT_UPGRADE_PRESET preset not found: $unknown" ] ||
		fail "unknown preset '$unknown' error mismatch: $err"
	[ "$(cat "$log")" = "$expected_pont_only
pont -P" ] || fail "continued with unknown preset '$unknown': $(cat "$log")"
done

for step in -p -ox -bex; do
	stub_pont_with_presets "$step"
	: >"$log"
	rc=0
	run_cmd_with_preset ai || rc=$?
	[ "$rc" -eq 6 ] || fail "expected exit 6 from pont $step, got $rc"
	case "$(tail -n 1 "$log")" in
		"pont $step"*) ;;
		*) fail "continued after pont $step failure: $(cat "$log")" ;;
	esac
done

printf 'ok: pontupgrade runs pull, reinstall, optional preset and post-upgrade hook\n'
