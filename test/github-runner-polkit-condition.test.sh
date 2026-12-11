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
main_rule=50-aegis-runner.rules
owner_rule=51-aegis-runner-owner.rules
main_check="$tmp/main-rule-check.sh"
owner_check="$tmp/owner-rule-check.sh"

write_check() {
	{
		sed -n '/^[a-z_]*() {$/,/^}$/p' "$condition"
		grep '^owner_rule=' "$condition"
		printf 'if\n'
		grep -F "$1" "$condition" | sed '$s/ ||$//'
		printf 'then exit 0; else exit 1; fi\n'
	} | sed -e "s#/etc/polkit-1/rules.d#$rules#g" \
		-e "s#/usr/local/share/aegis-runner#$copies#g" \
		-e "s#root:root#$(id -un):$(id -gn)#g" >"$2"
}

write_check "$main_rule" "$main_check"
write_check "$owner_rule" "$owner_check"

owner_text_for() {
	env SUDO_USER="$1" sh "$mod/resources/render-owner-rule.sh"
}

main_text=$(cat "$mod/resources/$main_rule")
owner_text=$(owner_text_for owner_1)
other_owner_text=$(owner_text_for owner_2)

reset_folders() {
	chmod 0755 "$rules" 2>/dev/null
	rm -rf -- "${rules:?}" "${copies:?}"
	mkdir -p "$rules" "$copies"
}

place() {
	printf '%s\n' "$3" >"$1/$2"
	chmod 0644 "$1/$2"
}

expect() {
	check="$1"
	owner="$2"
	label="$3"
	want="$4"
	(cd "$mod" && env SUDO_USER="$owner" sh "$check" 2>/dev/null)
	got=$?
	if [ "$got" -eq "$want" ]; then
		pass "$label"
	else
		fail "$label: status $got, expected $want"
	fi
}

expect_main() {
	expect "$main_check" owner_1 "$@"
}

expect_owner() {
	expect "$owner_check" owner_1 "owner rule: $1" "$2"
}

expect_root() {
	expect "$owner_check" root "owner rule as root: $1" "$2"
}

for rule in "$main_rule" "$owner_rule"; do
	if grep -Fc "$rule" "$condition" | grep -qx 2; then
		pass "2.root.sh.condition checks $rule and its copy"
	else
		fail "2.root.sh.condition does not have one line for $rule and one for its copy"
	fi
done

reset_folders
place "$copies" "$main_rule" "$main_text"
place "$rules" "$main_rule" "$main_text"
expect_main "rule and copy equal: skip" 1

reset_folders
place "$rules" "$main_rule" "$main_text"
expect_main "no copy: run" 0

reset_folders
place "$copies" "$main_rule" old
place "$rules" "$main_rule" old
expect_main "copy of an older rule: run" 0

reset_folders
place "$copies" "$main_rule" "$main_text"
chmod 0600 "$copies/$main_rule"
place "$rules" "$main_rule" "$main_text"
expect_main "copy with mode 600: run" 0

reset_folders
place "$copies" "$main_rule" "$main_text"
place "$rules" "$main_rule" old
expect_main "installed rule older than its copy: run" 0

reset_folders
place "$copies" "$main_rule" "$main_text"
expect_main "installed rule missing: run" 0

reset_folders
place "$copies" "$main_rule" "$main_text"
rmdir "$rules"
expect_main "rules folder missing: run" 0

reset_folders
place "$copies" "$owner_rule" "$owner_text"
place "$rules" "$owner_rule" "$owner_text"
expect_owner "rule and copy equal: skip" 1

reset_folders
place "$rules" "$owner_rule" "$owner_text"
expect_owner "no copy: run" 0

reset_folders
place "$copies" "$owner_rule" "$other_owner_text"
place "$rules" "$owner_rule" "$other_owner_text"
expect_owner "copy of the rule of another user: run" 0

reset_folders
place "$copies" "$owner_rule" "$owner_text"
place "$rules" "$owner_rule" "$other_owner_text"
expect_owner "installed rule differs from its copy: run" 0

reset_folders
place "$copies" "$owner_rule" "$owner_text"
expect_owner "installed rule missing: run" 0

reset_folders
place "$copies" "$owner_rule" "$owner_text"
rmdir "$rules"
expect_owner "rules folder missing: run" 0

reset_folders
expect_root "no rule and no copy: skip" 1

reset_folders
place "$copies" "$owner_rule" "$owner_text"
expect_root "copy left: run" 0

reset_folders
place "$rules" "$owner_rule" "$owner_text"
expect_root "installed rule left: run" 0

reset_folders
expect "$owner_check" Owner "owner rule: refused name: fail" 2

if [ "$(id -u)" -ne 0 ]; then
	reset_folders
	place "$copies" "$main_rule" "$main_text"
	place "$rules" "$main_rule" old
	chmod 0000 "$rules"
	expect_main "rules folder not searchable, copy equal: skip" 1

	reset_folders
	place "$copies" "$owner_rule" "$owner_text"
	place "$rules" "$owner_rule" "$other_owner_text"
	chmod 0000 "$rules"
	expect_owner "rules folder not searchable, copy equal: skip" 1

	reset_folders
	place "$copies" "$owner_rule" "$other_owner_text"
	place "$rules" "$owner_rule" "$owner_text"
	chmod 0000 "$rules"
	expect_owner "rules folder not searchable, copy of another user: run" 0

	reset_folders
	place "$rules" "$owner_rule" "$owner_text"
	chmod 0000 "$rules"
	expect_owner "rules folder not searchable, no copy: run" 0

	reset_folders
	place "$rules" "$owner_rule" "$owner_text"
	chmod 0000 "$rules"
	expect_root "rules folder not searchable, no copy: skip" 1
fi

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
