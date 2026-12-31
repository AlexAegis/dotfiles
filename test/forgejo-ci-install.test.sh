#!/bin/sh
# shellcheck source-path=SCRIPTDIR

set -u

# shellcheck source=forgejo-ci-install-helpers.sh
. "$(dirname -- "$0")/forgejo-ci-install-helpers.sh"

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd -P) || exit 1
failures=0

scratch=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${scratch:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM
scratch=$(CDPATH='' cd -- "$scratch" && pwd -P) || exit 1

pass() {
	printf 'ok: %s\n' "$1"
}

fail() {
	printf 'FAIL: %s\n' "$1"
	failures=$((failures + 1))
}

extract_install_script() {
	awk '
		/^  forgejo-test:[[:space:]]*$/ { in_job = 1; next }
		in_job && /^  [A-Za-z0-9_-]+:[[:space:]]*$/ { in_job = 0; in_step = 0; in_run = 0 }
		in_job && /^      - name: Install latest Forgejo release[[:space:]]*$/ { in_step = 1; next }
		in_step && /^      - / { in_step = 0; in_run = 0 }
		in_step && /^        run: \|[[:space:]]*$/ { in_run = 1; next }
		in_run {
			if ($0 ~ /^          /) {
				sub(/^          /, "")
				print
			} else if ($0 ~ /^[[:space:]]*$/) {
				print ""
			} else {
				in_run = 0
			}
		}
	' "$repo_root/.github/workflows/lint.yml" >"$1" || return 1
	[ -s "$1" ]
}

assert_stub_rejects_ua() {
	desc=$1
	shift
	url='https://codeberg.org/api/v1/repos/forgejo/forgejo/releases?draft=false&pre-release=false&limit=50'
	rc=0
	STUB_CURL_LOG="$scratch/bad-ua.log" \
		STUB_RELEASES_JSON="$scratch/fixtures/releases.json" \
		"$scratch/bin/curl" --fail --silent --show-error --location \
		--connect-timeout 15 --max-time 30 --retry 2 "$@" "$url" \
		>"$scratch/bad-ua.out" 2>"$scratch/bad-ua.err" || rc=$?
	if [ "$rc" -eq 22 ] && grep -qF '403' "$scratch/bad-ua.err"; then
		pass "$desc"
	else
		fail "$desc"
		sed 's/^/    /' "$scratch/bad-ua.err"
	fi
}

assert_stub_requires_flag() {
	desc=$1
	flag=$2
	shift 2
	url='https://code.forgejo.org/api/v1/repos/forgejo/forgejo/releases?draft=false&pre-release=false&limit=50'
	rc=0
	STUB_CURL_LOG="$scratch/bad-ua.log" \
		STUB_RELEASES_JSON="$scratch/fixtures/releases.json" \
		"$scratch/bin/curl" "$@" "$url" \
		>"$scratch/flag.out" 2>"$scratch/flag.err" || rc=$?
	if [ "$rc" -eq 2 ] && grep -qF -- "$flag" "$scratch/flag.err"; then
		pass "$desc"
	else
		fail "$desc"
		sed 's/^/    /' "$scratch/flag.err"
	fi
}

test_stub_curl_checks() {
	: >"$scratch/bad-ua.log"
	valid_ua='AlexAegis-dotfiles-ci/1.0 (+https://github.com/AlexAegis/dotfiles)'

	assert_stub_rejects_ua 'stub curl rejects request without user-agent'
	assert_stub_rejects_ua 'stub curl rejects generic curl user-agent' \
		--user-agent 'curl/8.12.0'
	assert_stub_rejects_ua 'stub curl rejects generic curl prefix with contact URL' \
		--user-agent 'curl (+https://github.com/AlexAegis/dotfiles)'
	assert_stub_rejects_ua 'stub curl rejects leading whitespace before generic UA' \
		--user-agent ' curl/8.12.0 (+https://github.com/AlexAegis/dotfiles)'
	assert_stub_rejects_ua 'stub curl rejects multi-space User-Agent header with generic UA' \
		-H 'User-Agent:   curl/8.12.0 (+https://github.com/AlexAegis/dotfiles)'
	assert_stub_rejects_ua 'stub curl rejects bare contact URL user-agent' \
		--user-agent 'https://github.com/AlexAegis/dotfiles'
	assert_stub_rejects_ua 'stub curl rejects user-agent without contact URL' \
		--user-agent 'AlexAegis-dotfiles-ci/1.0'

	assert_stub_requires_flag 'stub curl requires --fail on release requests' \
		'--fail' --silent --show-error --location --connect-timeout 15 --max-time 30 \
		--retry 2 --user-agent "$valid_ua"
	assert_stub_requires_flag 'stub curl requires --location on release requests' \
		'--location' --fail --silent --show-error --connect-timeout 15 --max-time 30 \
		--retry 2 --user-agent "$valid_ua"
	assert_stub_requires_flag 'stub curl requires --retry on release requests' \
		'--retry' --fail --silent --show-error --location --connect-timeout 15 \
		--max-time 30 --user-agent "$valid_ua"
	assert_stub_requires_flag 'stub curl requires --connect-timeout on release requests' \
		'--connect-timeout' --fail --silent --show-error --location --max-time 30 \
		--retry 2 --user-agent "$valid_ua"
	assert_stub_requires_flag 'stub curl requires --max-time on release requests' \
		'--max-time' --fail --silent --show-error --location --connect-timeout 15 \
		--retry 2 --user-agent "$valid_ua"
}

assert_curl_log_urls() {
	log_file=$1
	expected_file=$2
	awk -F '\t' '
		FNR == NR { exp_urls[FNR] = $0; exp_n = FNR; next }
		{
			got_n++
			if (NF != 2 || $1 == "" ||
				index($1, "https://github.com/AlexAegis/dotfiles") == 0 ||
				$2 != exp_urls[got_n]) exit 1
		}
		END { if (got_n + 0 != exp_n + 0 || exp_n + 0 == 0) exit 1 }
	' "$expected_file" "$log_file"
}

run_install_case() {
	case_dir=$scratch/case-$1
	sha_file=$2
	fail_host=$3
	partial_api_host=$4
	fail_bin_host=$5
	fail_sha_host=$6
	require_clean_host=$7
	mkdir -p "$case_dir/dest" "$case_dir/tmp" || exit 1
	: >"$case_dir/curl.log"
	: >"$case_dir/sudo.log"
	case_rc=0
	LC_ALL=C PATH="$scratch/bin:$case_dir/dest:$PATH" \
		TMPDIR="$case_dir/tmp" \
		STUB_CURL_LOG="$case_dir/curl.log" \
		STUB_SUDO_LOG="$case_dir/sudo.log" \
		STUB_DEST="$case_dir/dest" \
		STUB_RELEASES_JSON="$scratch/fixtures/releases.json" \
		STUB_BINARY_FILE="$scratch/fixtures/forgejo-17.0.5-linux-amd64" \
		STUB_SHA256_FILE="$sha_file" \
		STUB_FAIL_HOST="$fail_host" \
		STUB_PARTIAL_API_HOST="$partial_api_host" \
		STUB_FAIL_BIN_HOST="$fail_bin_host" \
		STUB_FAIL_SHA_HOST="$fail_sha_host" \
		STUB_REQUIRE_CLEAN_HOST="$require_clean_host" \
		bash --noprofile --norc -e "$install_script" \
		>"$case_dir/out" 2>"$case_dir/err" || case_rc=$?
}

assert_install_ok() {
	desc=$1
	if [ "$case_rc" -eq 0 ] &&
		[ "$(cat "$case_dir/out")" = "$expected_out" ] &&
		[ -x "$case_dir/dest/forgejo" ] &&
		cmp -s "$scratch/fixtures/forgejo-17.0.5-linux-amd64" "$case_dir/dest/forgejo" &&
		[ "$(cat "$case_dir/sudo.log")" = 'install -m 0755 forgejo-17.0.5-linux-amd64 /usr/local/bin/forgejo' ] &&
		assert_curl_log_urls "$case_dir/curl.log" "$case_dir/expected-urls" &&
		[ -z "$(find "$case_dir/tmp" -mindepth 1 -maxdepth 1)" ]; then
		pass "$desc"
	else
		fail "$desc"
		sed 's/^/    /' "$case_dir/out"
		sed 's/^/    /' "$case_dir/err"
	fi
}

test_install_step() {
	install_script=$scratch/install-forgejo.sh
	extract_install_script "$install_script" || {
		fail 'could not extract Install latest Forgejo release script from lint.yml'
		return
	}
	good_sha=$scratch/fixtures/forgejo-17.0.5-linux-amd64.sha256
	bad_sha=$scratch/fixtures/forgejo-17.0.5-linux-amd64.bad.sha256
	malformed_sha=$scratch/fixtures/forgejo-17.0.5-linux-amd64.malformed.sha256
	expected_out=$(printf 'forgejo-17.0.5-linux-amd64: OK\nForgejo stub version 17.0.5')

	run_install_case primary "$good_sha" '' '' '' '' ''
	cat >"$case_dir/expected-urls" <<'EOF'
https://code.forgejo.org/api/v1/repos/forgejo/forgejo/releases?draft=false&pre-release=false&limit=50
https://code.forgejo.org/forgejo/forgejo/releases/download/v17.0.5/forgejo-17.0.5-linux-amd64
https://code.forgejo.org/forgejo/forgejo/releases/download/v17.0.5/forgejo-17.0.5-linux-amd64.sha256
EOF
	assert_install_ok 'Install latest Forgejo release installs from code.forgejo.org with descriptive UA'

	run_install_case fallback-api "$good_sha" 'https://code.forgejo.org' '' '' '' ''
	cat >"$case_dir/expected-urls" <<'EOF'
https://code.forgejo.org/api/v1/repos/forgejo/forgejo/releases?draft=false&pre-release=false&limit=50
https://codeberg.org/api/v1/repos/forgejo/forgejo/releases?draft=false&pre-release=false&limit=50
https://codeberg.org/forgejo/forgejo/releases/download/v17.0.5/forgejo-17.0.5-linux-amd64
https://codeberg.org/forgejo/forgejo/releases/download/v17.0.5/forgejo-17.0.5-linux-amd64.sha256
EOF
	assert_install_ok 'Install latest Forgejo release falls back to codeberg.org on primary 504'

	run_install_case fallback-partial-api "$good_sha" '' 'https://code.forgejo.org' '' '' ''
	cp "$scratch/case-fallback-api/expected-urls" "$case_dir/expected-urls"
	assert_install_ok 'Install latest Forgejo release falls back on partial primary API response'

	run_install_case fallback-binary "$good_sha" '' '' 'https://code.forgejo.org' '' ''
	cat >"$case_dir/expected-urls" <<'EOF'
https://code.forgejo.org/api/v1/repos/forgejo/forgejo/releases?draft=false&pre-release=false&limit=50
https://code.forgejo.org/forgejo/forgejo/releases/download/v17.0.5/forgejo-17.0.5-linux-amd64
https://codeberg.org/api/v1/repos/forgejo/forgejo/releases?draft=false&pre-release=false&limit=50
https://codeberg.org/forgejo/forgejo/releases/download/v17.0.5/forgejo-17.0.5-linux-amd64
https://codeberg.org/forgejo/forgejo/releases/download/v17.0.5/forgejo-17.0.5-linux-amd64.sha256
EOF
	assert_install_ok 'Install latest Forgejo release fails early and falls back on primary binary error'

	run_install_case fallback-sha "$good_sha" '' '' '' 'https://code.forgejo.org' 'https://codeberg.org'
	cat >"$case_dir/expected-urls" <<'EOF'
https://code.forgejo.org/api/v1/repos/forgejo/forgejo/releases?draft=false&pre-release=false&limit=50
https://code.forgejo.org/forgejo/forgejo/releases/download/v17.0.5/forgejo-17.0.5-linux-amd64
https://code.forgejo.org/forgejo/forgejo/releases/download/v17.0.5/forgejo-17.0.5-linux-amd64.sha256
https://codeberg.org/api/v1/repos/forgejo/forgejo/releases?draft=false&pre-release=false&limit=50
https://codeberg.org/forgejo/forgejo/releases/download/v17.0.5/forgejo-17.0.5-linux-amd64
https://codeberg.org/forgejo/forgejo/releases/download/v17.0.5/forgejo-17.0.5-linux-amd64.sha256
EOF
	assert_install_ok 'Install latest Forgejo release removes stale files and falls back after partial download'

	run_install_case bad-sha "$bad_sha" '' '' '' '' ''
	if [ "$case_rc" -ne 0 ] &&
		grep -qxF 'forgejo-17.0.5-linux-amd64: FAILED' "$case_dir/out" &&
		! grep -qF 'https://codeberg.org/' "$case_dir/curl.log" &&
		[ ! -s "$case_dir/sudo.log" ] &&
		[ ! -e "$case_dir/dest/forgejo" ] &&
		[ -z "$(find "$case_dir/tmp" -mindepth 1 -maxdepth 1)" ]; then
		pass 'Install latest Forgejo release aborts without fallback or install on bad sha256'
	else
		fail 'Install latest Forgejo release aborts without fallback or install on bad sha256'
		sed 's/^/    /' "$case_dir/out"
		sed 's/^/    /' "$case_dir/err"
	fi

	run_install_case malformed-sha "$malformed_sha" '' '' '' '' ''
	if [ "$case_rc" -ne 0 ] &&
		grep -qF 'improperly formatted' "$case_dir/err" &&
		! grep -qF 'https://codeberg.org/' "$case_dir/curl.log" &&
		[ ! -s "$case_dir/sudo.log" ] &&
		[ ! -e "$case_dir/dest/forgejo" ] &&
		[ -z "$(find "$case_dir/tmp" -mindepth 1 -maxdepth 1)" ]; then
		pass 'Install latest Forgejo release rejects malformed sha256 lines under --strict'
	else
		fail 'Install latest Forgejo release rejects malformed sha256 lines under --strict'
		sed 's/^/    /' "$case_dir/out"
		sed 's/^/    /' "$case_dir/err"
	fi

	run_install_case all-fail "$good_sha" all '' '' '' ''
	if [ "$case_rc" -ne 0 ] && [ ! -s "$case_dir/sudo.log" ] &&
		[ ! -e "$case_dir/dest/forgejo" ] &&
		[ -z "$(find "$case_dir/tmp" -mindepth 1 -maxdepth 1)" ]; then
		pass 'Install latest Forgejo release fails cleanly when all hosts fail'
	else
		fail 'Install latest Forgejo release fails cleanly when all hosts fail'
		sed 's/^/    /' "$case_dir/err"
	fi
}

setup_forgejo_ci_stubs "$scratch"
test_stub_curl_checks
test_install_step

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
