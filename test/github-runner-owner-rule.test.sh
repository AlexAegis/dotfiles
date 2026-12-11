#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
mod="$root/modules/github-runner"
render="$mod/resources/render-owner-rule.sh"
template="$mod/resources/51-aegis-runner-owner.rules.in"
step="$mod/2.root.sh"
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

stand_in="$tmp/bin"
mkdir -p "$stand_in" || exit 1
cat <<'EOF' >"$stand_in/id"
#!/bin/sh
[ "$*" = '-un' ] || exit 2
[ -z "${TEST_ID_SILENT:-}" ] || exit 0
[ -n "${TEST_ID_NAME:-}" ] || {
	printf 'id: cannot find name for user ID\n' >&2
	exit 1
}
printf '%s\n' "$TEST_ID_NAME"
EOF
chmod +x "$stand_in/id" || exit 1

render_for() {
	env SUDO_USER="$1" sh "$render" >"$tmp/out" 2>"$tmp/err"
}

render_by_id() {
	env -u SUDO_USER PATH="$stand_in:$PATH" TEST_ID_NAME="$1" sh "$render" >"$tmp/out" 2>"$tmp/err"
}

expect_rule() {
	label="$1"
	owner="$2"
	status="$3"
	if [ "$status" -eq 0 ] &&
		sed "s/@OWNER@/$owner/g" "$template" | cmp -s - "$tmp/out" &&
		grep -Fq "\"$owner\"" "$tmp/out" &&
		! grep -Fq '@OWNER@' "$tmp/out"; then
		pass "$label"
	else
		fail "$label: status $status, output: $(cat "$tmp/out")"
	fi
}

expect_refusal() {
	label="$1"
	status="$2"
	if [ "$status" -ne 0 ] && [ ! -s "$tmp/out" ] && [ -s "$tmp/err" ]; then
		pass "$label"
	else
		fail "$label: status $status, output: $(cat "$tmp/out")"
	fi
}

expect_no_rule() {
	label="$1"
	status="$2"
	if [ "$status" -eq 0 ] && [ ! -s "$tmp/out" ]; then
		pass "$label"
	else
		fail "$label: status $status, output: $(cat "$tmp/out")"
	fi
}

test_render() {
	if [ -x "$render" ]; then
		pass "render-owner-rule.sh exists and is executable"
	else
		fail "render-owner-rule.sh missing or not executable"
	fi
	if grep -Fq '@OWNER@' "$template"; then
		pass "51-aegis-runner-owner.rules.in names @OWNER@"
	else
		fail "51-aegis-runner-owner.rules.in does not name @OWNER@"
	fi

	render_for owner_1-x
	expect_rule "SUDO_USER owner_1-x: rule for owner_1-x" owner_1-x $?
	render_for _owner
	expect_rule "SUDO_USER _owner: rule for _owner" _owner $?

	for name in Owner 1owner -owner own.er 'own er' 'own"er' 'own/er' 'own\er' \
		'own$' "$(printf 'own\ner')" "$(printf 'own\303\251r')"; do
		render_for "$name"
		expect_refusal "SUDO_USER '$(printf '%s' "$name" | LC_ALL=C tr -c '[:print:]' '?')': refused" $?
	done

	render_by_id owner_2
	expect_rule "SUDO_USER unset: rule for the name of id -un" owner_2 $?
	render_by_id Owner
	expect_refusal "SUDO_USER unset, id -un prints Owner: refused" $?
	render_by_id ''
	expect_refusal "SUDO_USER unset, id -un fails: refused" $?
	env -u SUDO_USER PATH="$stand_in:$PATH" TEST_ID_SILENT=1 sh "$render" >"$tmp/out" 2>"$tmp/err"
	expect_refusal "SUDO_USER unset, id -un prints nothing with status 0: refused" $?

	render_for root
	expect_no_rule "SUDO_USER root: no rule" $?
	render_by_id root
	expect_no_rule "SUDO_USER unset, id -un prints root: no rule" $?
}

step_rules="$tmp/step/rules.d"
step_copies="$tmp/step/share"
step_check="$tmp/owner-step.sh"

sed -n -e '1,2p' -e '/^owner_rule=/p' \
	-e '/^for owner_rule_file in/,/^done$/p' "$step" |
	sed -e "s#/etc/polkit-1/rules.d#$step_rules#g" \
		-e "s#/usr/local/share/aegis-runner#$step_copies#g" >"$step_check"

reset_step_folders() {
	chmod -R u+rwx "$tmp/step" 2>/dev/null
	rm -rf -- "${tmp:?}/step"
	mkdir -p "$step_rules" "$step_copies"
}

place_old() {
	for folder in "$step_rules" "$step_copies"; do
		printf 'old\n' >"$folder/51-aegis-runner-owner.rules"
	done
}

run_step() {
	(cd "$mod" && env SUDO_USER="$1" sh "$step_check") >/dev/null 2>&1
}

is_old() {
	[ "$(cat "$1/51-aegis-runner-owner.rules" 2>/dev/null)" = old ]
}

is_rule_for() {
	file="$1/51-aegis-runner-owner.rules"
	sed "s/@OWNER@/$2/g" "$template" | cmp -s - "$file" &&
		[ "$(stat -c '%a' "$file")" = 644 ]
}

test_step() {
	render_at=$(grep -n '^owner_rule=' "$step" | head -n 1 | cut -d: -f1)
	install_at=$(grep -n '^install ' "$step" | head -n 1 | cut -d: -f1)
	if [ -n "$render_at" ] && [ -n "$install_at" ] && [ "$render_at" -lt "$install_at" ]; then
		pass "2.root.sh renders the owner rule before its first install"
	else
		fail "2.root.sh does not render the owner rule before its first install"
	fi

	reset_step_folders
	place_old
	if run_step owner_1 && is_rule_for "$step_rules" owner_1 &&
		is_rule_for "$step_copies" owner_1; then
		pass "2.root.sh installs the owner rule and its copy"
	else
		fail "2.root.sh does not install the owner rule and its copy"
	fi

	reset_step_folders
	place_old
	if run_step root && [ ! -e "$step_rules/51-aegis-runner-owner.rules" ] &&
		[ ! -e "$step_copies/51-aegis-runner-owner.rules" ]; then
		pass "2.root.sh as root removes the owner rule and its copy"
	else
		fail "2.root.sh as root does not remove the owner rule and its copy"
	fi

	reset_step_folders
	place_old
	if ! run_step Owner && is_old "$step_rules" && is_old "$step_copies"; then
		pass "2.root.sh fails on a refused name and keeps both files"
	else
		fail "2.root.sh succeeded on a refused name or changed a file"
	fi

	[ "$(id -u)" -ne 0 ] || return 0

	reset_step_folders
	printf 'old\n' >"$step_copies/51-aegis-runner-owner.rules"
	chmod 0555 "$step_rules"
	if ! run_step owner_1 && is_old "$step_copies"; then
		pass "2.root.sh does not write the copy when the rule fails to install"
	else
		fail "2.root.sh wrote the copy after the rule failed to install"
	fi

	reset_step_folders
	place_old
	chmod 0555 "$step_rules"
	if ! run_step root && is_old "$step_copies"; then
		pass "2.root.sh as root keeps the copy when the rule fails to remove"
	else
		fail "2.root.sh as root removed the copy after the rule failed to remove"
	fi
}

test_render
test_step

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
