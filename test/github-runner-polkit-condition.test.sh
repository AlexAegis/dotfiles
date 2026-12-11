#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
mod="$root/modules/github-runner"
condition="$mod/2.root.sh.condition"
failures=0

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; chmod -R u+rwx "${tmp:?}" 2>/dev/null; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

pass() {
	printf 'ok: %s\n' "$1"
}

fail() {
	printf 'FAIL: %s\n' "$1"
	failures=$((failures + 1))
}

rules="$tmp/rules.d"
copies="$tmp/share"
check="$tmp/rule-check.sh"

{
	sed -n '/^needs_install() {$/,/^}$/p' "$condition"
	printf 'if\n'
	grep -F '50-aegis-runner.rules' "$condition" | sed '$s/ ||$//'
	printf 'then exit 0; else exit 1; fi\n'
} | sed -e "s#/etc/polkit-1/rules.d#$rules#g" \
	-e "s#/usr/local/share/aegis-runner#$copies#g" \
	-e "s#root:root#$(id -un):$(id -gn)#g" >"$check"

reset_folders() {
	chmod 0755 "$rules" 2>/dev/null
	rm -rf -- "${rules:?}" "${copies:?}"
	mkdir -p "$rules" "$copies"
}

place() {
	folder="$1"
	content="$2"
	if [ "$content" = rule ]; then
		cp "$mod/resources/50-aegis-runner.rules" "$folder/50-aegis-runner.rules"
	else
		printf '%s\n' "$content" >"$folder/50-aegis-runner.rules"
	fi
	chmod 0644 "$folder/50-aegis-runner.rules"
}

expect() {
	label="$1"
	want="$2"
	(cd "$mod" && sh "$check")
	got=$?
	if [ "$got" -eq "$want" ]; then
		pass "$label"
	else
		fail "$label: status $got, expected $want"
	fi
}

if grep -Fc '50-aegis-runner.rules' "$condition" | grep -qx 2; then
	pass "2.root.sh.condition checks the polkit rule and its copy"
else
	fail "2.root.sh.condition does not have one line for the rule and one for its copy"
fi

reset_folders
place "$copies" rule
place "$rules" rule
expect "rule and copy equal: skip" 1

reset_folders
place "$rules" rule
expect "no copy: run" 0

reset_folders
place "$copies" old
place "$rules" old
expect "copy of an older rule: run" 0

reset_folders
place "$copies" rule
chmod 0600 "$copies/50-aegis-runner.rules"
place "$rules" rule
expect "copy with mode 600: run" 0

reset_folders
place "$copies" rule
place "$rules" old
expect "installed rule older than its copy: run" 0

reset_folders
place "$copies" rule
expect "installed rule missing: run" 0

reset_folders
place "$copies" rule
rmdir "$rules"
expect "rules folder missing: run" 0

if [ "$(id -u)" -ne 0 ]; then
	reset_folders
	place "$copies" rule
	place "$rules" old
	chmod 0000 "$rules"
	expect "rules folder not searchable, copy equal: skip" 1
fi

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
