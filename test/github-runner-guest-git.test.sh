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
stow_pkg_line=$(awk -v after="${upd_line:-0}" '
	NR > after && /^apt-get install -y -qq --no-install-recommends \\$/ { inside = 1; next }
	inside {
		if (/^[[:space:]]*stow[[:space:]]*\\?$/) { print NR; exit }
		if (!/\\$/) { inside = 0 }
	}
' "$provision")
ver_line=$(awk '/^git_ver=/ { print NR; exit }' "$provision")
stow_ver_line=$(line_of '^stow_ver=' "$provision")
coreutils_pkg_line=$(line_of '^[[:space:]]*coreutils-from-gnu coreutils-from-uutils-$' "$provision")
coreutils_ver_line=$(line_of '^coreutils_ver=' "$provision")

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

if [ -n "$upd_line" ] && [ -n "$stow_pkg_line" ] && [ -n "$stow_ver_line" ] &&
	[ "$upd_line" -lt "$stow_pkg_line" ] && [ "$stow_pkg_line" -lt "$stow_ver_line" ]; then
	pass "provision-guest installs GNU Stow after apt-get update and checks it after the install"
else
	fail "provision-guest does not install GNU Stow or checks it before the install"
fi

if [ -n "$upd_line" ] && [ -n "$coreutils_pkg_line" ] && [ -n "$coreutils_ver_line" ] &&
	[ "$upd_line" -lt "$coreutils_pkg_line" ] && [ "$coreutils_pkg_line" -lt "$coreutils_ver_line" ] &&
	[ "$(sed -n "$((coreutils_pkg_line - 1))p" "$provision")" = "apt-get install -y -qq --allow-remove-essential \\" ]; then
	pass "provision-guest replaces the uutils coreutils after apt-get update and checks them after the install"
else
	fail "provision-guest does not replace the uutils coreutils or checks them before the install"
fi

mkdir -p "$tmp/bin" || exit 1
bin=$(cd "$tmp/bin" && pwd) || exit 1
for program in awk sed sh sort; do
	ln -s "$(command -v "$program")" "$bin/$program" || exit 1
done
cat <<'EOF' >"$bin/git"
#!/bin/sh
[ -z "${TEST_VERSION:-}" ] || printf 'git version %s\n' "$TEST_VERSION"
EOF
cat <<'EOF' >"$bin/stow"
#!/bin/sh
[ -z "${TEST_VERSION:-}" ] || printf '%s\nSecond line\n' "$TEST_VERSION"
EOF
cat <<'EOF' >"$bin/timeout"
#!/bin/sh
[ -z "${TEST_VERSION:-}" ] || printf '%s\nSecond line\n' "$TEST_VERSION"
EOF
chmod +x "$bin/git" "$bin/stow" "$bin/timeout" || exit 1
if dpkg_path=$(command -v dpkg); then
	compare_with=dpkg
	ln -s "$dpkg_path" "$bin/dpkg" || exit 1
else
	compare_with='sort -V stand-in for dpkg'
	cat <<'EOF' >"$bin/dpkg"
#!/bin/sh
[ "$1" = --compare-versions ] && [ "$3" = ge ] || exit 2
[ "$(printf '%s\n%s\n' "$2" "$4" | sort -V | sed -n 1p)" = "$4" ]
EOF
	chmod +x "$bin/dpkg" || exit 1
fi

write_check() {
	awk -v first="$1" -v last="$2" '
		index($0, first) == 1 { inside = 1 }
		inside { block = block $0 "\n" }
		inside && index($0, last) == 1 { printf "%s", block; exit }
	' "$provision" | sed -e 's|/usr/bin/git |git |g' -e 's|/usr/bin/stow |stow |g' -e 's|/usr/bin/timeout |timeout |g' >"$tmp/block.sh"
	if grep -F / "$tmp/block.sh"; then
		printf 'FAIL: the check from %s names a path without a stand-in\n' "$1"
		exit 1
	fi
	{
		cat <<'EOF'
set -eu
log_stage() {
	printf 'AEGIS_STAGE: %s\n' "$*"
}
EOF
		cat "$tmp/block.sh"
	} >"$tmp/check.sh"
}

check_case() {
	cc_subject="$1"
	cc_version="$2"
	cc_status="$3"
	cc_line="$4"
	(cd "$tmp" && env PATH="$bin" TEST_VERSION="$cc_version" sh ./check.sh) >"$tmp/check.out" 2>&1
	cc_rc=$?
	if [ "$cc_rc" -eq "$cc_status" ] && grep -Fxq "$cc_line" "$tmp/check.out" &&
		! grep -Fq 'Second line' "$tmp/check.out"; then
		pass "$cc_subject check with version '${cc_version:-none}' exits $cc_status"
	else
		fail "$cc_subject check with version '${cc_version:-none}' exited $cc_rc: $(cat "$tmp/check.out")"
	fi
}

write_check 'git_ver=' 'log_stage "verified Git'
check_case "Git ($compare_with)" 2.53.0 1 'AEGIS_STAGE: failed: expected Git >= 2.56, got 2.53.0'
check_case "Git ($compare_with)" '' 1 'AEGIS_STAGE: failed: expected Git >= 2.56, got unknown'
check_case "Git ($compare_with)" 2.56.1 0 'AEGIS_STAGE: verified Git 2.56.1'
check_case "Git ($compare_with)" 2.100.0 0 'AEGIS_STAGE: verified Git 2.100.0'

write_check 'stow_ver=' "log_stage \"verified \$stow_ver"
check_case stow 'other stow 1.0' 1 \
	'AEGIS_STAGE: failed: expected GNU Stow, got other stow 1.0'
check_case stow '' 1 'AEGIS_STAGE: failed: expected GNU Stow, got unknown'
check_case stow 'stow (GNU Stow) version 2.4.1' 0 'AEGIS_STAGE: verified stow (GNU Stow) version 2.4.1'

write_check 'coreutils_ver=' "log_stage \"verified \$coreutils_ver"
check_case coreutils 'timeout (uutils coreutils) 0.8.0' 1 \
	'AEGIS_STAGE: failed: expected GNU coreutils, got timeout (uutils coreutils) 0.8.0'
check_case coreutils '' 1 'AEGIS_STAGE: failed: expected GNU coreutils, got unknown'
check_case coreutils 'timeout (GNU coreutils) 9.7' 0 'AEGIS_STAGE: verified timeout (GNU coreutils) 9.7'

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
