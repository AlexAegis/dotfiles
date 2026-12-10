#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
provision="$root/modules/github-runner/resources/provision-guest.sh"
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

line_of() {
	grep -nE "$1" "$2" | sed -n 1p | cut -d: -f1
}

spc_line=$(line_of 'apt-get install -y -qq software-properties-common' "$provision")
ppa_line=$(line_of 'add-apt-repository -y -n ppa:git-core/ppa' "$provision")
gh_fi_line=$(awk '/if ! apt-cache show gh/ { s=1 } s && /^fi$/ { print NR; exit }' "$provision")
upd_line=$(awk -v after="${gh_fi_line:-0}" 'NR > after && /^apt-get update -qq$/ { print NR; exit }' "$provision")
git_pkg_line=$(awk -v after="${upd_line:-0}" 'NR > after && /^[[:space:]]*git[[:space:]]*\\?$/ { print NR; exit }' "$provision")
ver_line=$(awk '/^git_ver=/ { print NR; exit }' "$provision")

if [ -n "$spc_line" ] && [ -n "$ppa_line" ] && [ -n "$gh_fi_line" ] && [ -n "$upd_line" ] && [ -n "$git_pkg_line" ] &&
	[ "$spc_line" -lt "$ppa_line" ] && [ "$ppa_line" -lt "$upd_line" ] && [ "$gh_fi_line" -lt "$upd_line" ] && [ "$upd_line" -lt "$git_pkg_line" ]; then
	pass "provision-guest installs software-properties-common, adds git-core PPA and runs unconditional apt-get update before git"
else
	fail "provision-guest PPA or unconditional apt-get update ordering is wrong"
fi

if [ -n "$ver_line" ] && [ "$git_pkg_line" -lt "$ver_line" ] &&
	grep -Fq "printf '\\nAEGIS_STAGE: %s\\n' \"\$*\" >/dev/ttyS0" "$provision"; then
	pass "provision-guest writes AEGIS_STAGE milestones to the serial console and checks Git after its install"
else
	fail "provision-guest missing AEGIS_STAGE milestones or checks Git before its install"
fi

bin="$tmp/bin"
mkdir -p "$bin" || exit 1
cat <<'EOF' >"$bin/git"
#!/bin/sh
[ -z "${TEST_GIT_VERSION:-}" ] || printf 'git version %s\n' "$TEST_GIT_VERSION"
EOF
compare_with=dpkg
if ! command -v dpkg >/dev/null 2>&1; then
	compare_with='sort -V stand-in for dpkg'
	cat <<'EOF' >"$bin/dpkg"
#!/bin/sh
[ "$1" = --compare-versions ] && [ "$3" = ge ] || exit 2
[ "$(printf '%s\n%s\n' "$2" "$4" | sort -V | sed -n 1p)" = "$4" ]
EOF
fi
chmod +x "$bin"/* || exit 1

check="$tmp/git-check.sh"
{
	cat <<'EOF'
set -eu
log_stage() {
	printf 'AEGIS_STAGE: %s\n' "$*"
}
EOF
	awk '/^git_ver=/ { s = 1 } s { print } s && /^log_stage "verified Git/ { exit }' "$provision" |
		sed "s|/usr/bin/git|$bin/git|"
} >"$check"

run_check() {
	env PATH="$bin:$PATH" TEST_GIT_VERSION="$1" sh "$check" >"$tmp/check.out" 2>&1
}

check_case() {
	cc_version="$1"
	cc_status="$2"
	cc_line="$3"
	run_check "$cc_version"
	cc_rc=$?
	if [ "$cc_rc" -eq "$cc_status" ] && grep -Fxq "$cc_line" "$tmp/check.out"; then
		pass "Git check with version '${cc_version:-none}' exits $cc_status ($compare_with)"
	else
		fail "Git check with version '${cc_version:-none}' exited $cc_rc: $(cat "$tmp/check.out")"
	fi
}

check_case 2.53.0 1 'AEGIS_STAGE: failed: expected Git >= 2.56, got 2.53.0'
check_case '' 1 'AEGIS_STAGE: failed: expected Git >= 2.56, got unknown'
check_case 2.56.1 0 'AEGIS_STAGE: verified Git 2.56.1'
check_case 2.100.0 0 'AEGIS_STAGE: verified Git 2.100.0'

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
