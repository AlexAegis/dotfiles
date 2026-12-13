#!/bin/sh

set -u

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd -P) || exit 1
failures=0

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM
tmp=$(CDPATH='' cd -- "$tmp" && pwd -P) || exit 1

git rev-parse --local-env-vars >"$tmp/git-vars" 2>/dev/null || :
while IFS= read -r git_var; do
	[ -n "$git_var" ] || continue
	unset "$git_var"
done <"$tmp/git-vars"
unset GIT_CEILING_DIRECTORIES GIT_AUTHOR_NAME GIT_AUTHOR_EMAIL \
	GIT_AUTHOR_DATE GIT_COMMITTER_NAME GIT_COMMITTER_EMAIL GIT_COMMITTER_DATE

pass() {
	printf 'ok: %s\n' "$1"
}

fail() {
	printf 'FAIL: %s\n' "$1"
	failures=$((failures + 1))
}

run_git() {
	target=$1
	shift
	HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" \
		GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 \
		GIT_AUTHOR_NAME='test' GIT_AUTHOR_EMAIL='test@example.invalid' \
		GIT_COMMITTER_NAME='test' GIT_COMMITTER_EMAIL='test@example.invalid' \
		git -C "$target" "$@"
}

mkdir -p "$tmp/home" "$tmp/config" || exit 1

test_real_repo_discovery() {
	out=$(make -C "$root" --no-print-directory -s rust-crates) || {
		fail 'make rust-crates failed on the repository'
		return
	}
	[ -n "$out" ] || {
		fail 'make rust-crates printed nothing on the repository'
		return
	}
	bad=0
	printf '%s\n' "$out" >"$tmp/real-crates"
	while IFS= read -r dir; do
		case $dir in
			modules/*) ;;
			*)
				fail "unexpected crate path outside modules/: $dir"
				bad=1
				;;
		esac
		if [ ! -f "$root/$dir/Cargo.toml" ] || [ -L "$root/$dir/Cargo.toml" ]; then
			fail "missing or symlinked Cargo.toml in $dir"
			bad=1
		fi
	done <"$tmp/real-crates"
	for expected in \
		modules/agent-open/agent-open \
		modules/agent-wayland/agent-wayland-proxy \
		modules/approval-queue/approval-queue \
		modules/github-runner/github-runner; do
		if ! grep -qxF -- "$expected" "$tmp/real-crates"; then
			fail "make rust-crates missed $expected"
			bad=1
		fi
	done
	[ "$bad" -eq 0 ] && pass 'make rust-crates lists the repository crates'
}

build_synthetic_repo() {
	repo="$tmp/repo"
	sub_origin="$tmp/sub-origin"
	mkdir -p "$sub_origin" "$repo" || return 1
	run_git "$sub_origin" init -q || return 1
	printf '[package]\nname = "sub"\nversion = "0.1.0"\n' >"$sub_origin/Cargo.toml" || return 1
	run_git "$sub_origin" add Cargo.toml &&
		run_git "$sub_origin" commit -q -m 'add sub crate' || return 1

	run_git "$repo" init -q || return 1
	cp "$root/Makefile" "$repo/Makefile" || return 1
	mkdir -p \
		"$repo/modules/alpha" \
		"$repo/modules/beta/tool" \
		"$repo/modules/ws/crates/member" \
		"$repo/modules/ws-extra" \
		"$repo/modules/ws_extra" \
		"$repo/modules/link" \
		"$repo/modules/untracked" \
		"$repo/modules/with space/crate" || return 1
	for manifest in \
		"$repo/Cargo.toml" \
		"$repo/modules/Cargo.toml" \
		"$repo/modules/alpha/Cargo.toml" \
		"$repo/modules/beta/tool/Cargo.toml" \
		"$repo/modules/ws/Cargo.toml" \
		"$repo/modules/ws/crates/member/Cargo.toml" \
		"$repo/modules/ws-extra/Cargo.toml" \
		"$repo/modules/ws_extra/Cargo.toml" \
		"$repo/modules/untracked/Cargo.toml" \
		"$repo/modules/with space/crate/Cargo.toml"; do
		printf '[package]\nname = "p"\nversion = "0.1.0"\n' >"$manifest" || return 1
	done
	ln -s ../alpha/Cargo.toml "$repo/modules/link/Cargo.toml" || return 1
	run_git "$repo" add \
		Makefile \
		Cargo.toml \
		modules/Cargo.toml \
		modules/alpha/Cargo.toml \
		modules/beta/tool/Cargo.toml \
		modules/ws/Cargo.toml \
		modules/ws/crates/member/Cargo.toml \
		modules/ws-extra/Cargo.toml \
		modules/ws_extra/Cargo.toml \
		modules/link/Cargo.toml \
		'modules/with space/crate/Cargo.toml' || return 1
	run_git "$repo" -c protocol.file.allow=always submodule -q add "$sub_origin" modules/submod || return 1
	run_git "$repo" commit -q -m 'init fixtures' || return 1
}

test_synthetic_discovery() {
	build_synthetic_repo || {
		fail 'could not create synthetic repository'
		return
	}
	actual=$(make -C "$repo" --no-print-directory -s rust-crates) || {
		fail 'make rust-crates failed on synthetic repository'
		return
	}
	expected=$(printf '%s\n' \
		'modules/alpha' \
		'modules/beta/tool' \
		'modules/with space/crate' \
		'modules/ws-extra' \
		'modules/ws' \
		'modules/ws_extra')
	if [ "$actual" = "$expected" ]; then
		pass 'make rust-crates handles nesting, hyphens, spaces, links and submodules'
	else
		fail 'make rust-crates output did not match expected set'
		printf 'expected:\n%s\nactual:\n%s\n' "$expected" "$actual"
	fi
}

test_empty_and_non_git_failures() {
	empty="$tmp/empty"
	mkdir -p "$empty/modules/plain" || exit 1
	cp "$root/Makefile" "$empty/Makefile" || exit 1
	run_git "$empty" init -q &&
		run_git "$empty" add Makefile &&
		run_git "$empty" commit -q -m 'empty' || exit 1
	if make -C "$empty" --no-print-directory -s rust-crates >"$tmp/empty.out" 2>"$tmp/empty.err"; then
		fail 'make rust-crates succeeded with no Cargo projects'
	elif grep -qF 'No Rust crates listed' "$tmp/empty.err"; then
		pass 'make rust-crates fails when no Cargo project exists'
	else
		fail 'make rust-crates missing expected empty-list error'
	fi

	nongit="$tmp/nongit"
	mkdir -p "$nongit" || exit 1
	cp "$root/Makefile" "$nongit/Makefile" || exit 1
	if GIT_CEILING_DIRECTORIES="$tmp" make -C "$nongit" --no-print-directory -s rust-crates \
		>"$tmp/nongit.out" 2>"$tmp/nongit.err"; then
		fail 'make rust-crates succeeded outside a Git repository'
	elif ! grep -qF 'No Rust crates listed' "$tmp/nongit.err"; then
		pass 'make rust-crates fails outside a Git repository'
	else
		fail 'make rust-crates printed empty-list error after git failure'
	fi
}

test_make_test_rust() {
	stub_bin="$tmp/bin"
	mkdir -p "$stub_bin" || exit 1
	cat >"$stub_bin/cargo" <<'EOF' || exit 1
#!/bin/sh
stdin_bytes=$(cat | wc -c | tr -d ' ')
printf '%s\t%s\t%s\n' "$(pwd -P)" "$*" "$stdin_bytes" >>"$CARGO_LOG"
if [ -n "${FAIL_DIR:-}" ] && [ "$(pwd -P)" = "$FAIL_DIR" ]; then
	exit 1
fi
exit 0
EOF
	chmod +x "$stub_bin/cargo" || exit 1

	expected_log="$tmp/expected-cargo.log"
	printf '%s\ttest --locked --workspace\t0\n' \
		"$repo/modules/alpha" \
		"$repo/modules/beta/tool" \
		"$repo/modules/with space/crate" \
		"$repo/modules/ws-extra" \
		"$repo/modules/ws" \
		"$repo/modules/ws_extra" >"$expected_log" || exit 1

	log_ok="$tmp/cargo-ok.log"
	: >"$log_ok"
	if PATH="$stub_bin:$PATH" CARGO_LOG="$log_ok" \
		make -C "$repo" --no-print-directory test-rust >"$tmp/test-ok.out" 2>"$tmp/test-ok.err"; then
		if cmp -s "$expected_log" "$log_ok" &&
			grep -qF 'Success, all Rust tests passed.' "$tmp/test-ok.out"; then
			pass 'make test-rust runs cargo test in every crate with empty stdin'
		else
			fail 'make test-rust did not invoke cargo as expected'
			cat "$log_ok"
		fi
	else
		fail 'make test-rust failed when stub cargo succeeded'
		cat "$tmp/test-ok.err"
	fi

	log_fail="$tmp/cargo-fail.log"
	: >"$log_fail"
	if PATH="$stub_bin:$PATH" CARGO_LOG="$log_fail" FAIL_DIR="$repo/modules/alpha" \
		make -C "$repo" --no-print-directory test-rust >"$tmp/test-fail.out" 2>"$tmp/test-fail.err"; then
		fail 'make test-rust succeeded after first crate failed'
	elif cmp -s "$expected_log" "$log_fail" &&
		! grep -qF 'Success, all Rust tests passed.' "$tmp/test-fail.out"; then
		pass 'make test-rust keeps testing remaining crates and exits non-zero on failure'
	else
		fail 'make test-rust did not finish all crates or printed success on failure'
		cat "$log_fail"
	fi

	log_empty="$tmp/cargo-empty.log"
	: >"$log_empty"
	if PATH="$stub_bin:$PATH" CARGO_LOG="$log_empty" \
		make -C "$empty" --no-print-directory test-rust >"$tmp/test-empty.out" 2>"$tmp/test-empty.err"; then
		fail 'make test-rust succeeded with no Cargo projects'
	elif [ ! -s "$log_empty" ] && ! grep -qF 'Success, all Rust tests passed.' "$tmp/test-empty.out"; then
		pass 'make test-rust fails without invoking cargo when no crate exists'
	else
		fail 'make test-rust invoked cargo or reported success on empty repository'
	fi

	log_nongit="$tmp/cargo-nongit.log"
	: >"$log_nongit"
	if GIT_CEILING_DIRECTORIES="$tmp" PATH="$stub_bin:$PATH" CARGO_LOG="$log_nongit" \
		make -C "$nongit" --no-print-directory test-rust >"$tmp/test-nongit.out" 2>"$tmp/test-nongit.err"; then
		fail 'make test-rust succeeded outside a Git repository'
	elif [ ! -s "$log_nongit" ] && ! grep -qF 'Success, all Rust tests passed.' "$tmp/test-nongit.out"; then
		pass 'make test-rust fails without invoking cargo outside a Git repository'
	else
		fail 'make test-rust invoked cargo or reported success outside a Git repository'
	fi
}

test_workflow_definition() {
	wf="$root/.github/workflows/lint.yml"
	if awk '
		/^  cargo-test:[[:space:]]*$/ { in_job = 1; next }
		in_job && /^  [A-Za-z0-9_-]+:/ { in_job = 0 }
		!in_job { next }
		/^[[:space:]]*#/ { next }
		{
			line = $0
			sub(/[[:space:]]+#.*/, "", line)
			if (line ~ /submodules:/) bad_submodules = 1
			if (!runs_on && index(line, "runs-on: ubuntu-latest") > 0) runs_on = NR
			if (!checkout && index(line, "uses: actions/checkout@v7") > 0) checkout = NR
			if (!id_crates && index(line, "id: crates") > 0) id_crates = NR
			if (!discover && index(line, "workspaces=$(make --no-print-directory -s rust-crates)") > 0) discover = NR
			if (!ws_out && index(line, "workspaces<<") > 0) ws_out = NR
			if (!gh_out && index(line, ">>\"$GITHUB_OUTPUT\"") > 0) gh_out = NR
			if (!toolchain && index(line, "uses: dtolnay/rust-toolchain@stable") > 0) toolchain = NR
			if (!cache && index(line, "uses: Swatinem/rust-cache@v2") > 0) cache = NR
			if (!ws_in && index(line, "workspaces: ${{ steps.crates.outputs.workspaces }}") > 0) ws_in = NR
			if (!run_test && index(line, "run: make test-rust") > 0) run_test = NR
		}
		END {
			if (bad_submodules || !runs_on || !checkout || !id_crates || !discover ||
				!ws_out || !gh_out || !toolchain || !cache || !ws_in || !run_test) exit 1
			if (!(checkout < id_crates && id_crates < discover && discover < ws_out && ws_out < gh_out)) exit 1
			if (!(checkout < toolchain && toolchain < cache && gh_out < cache)) exit 1
			if (!(cache < ws_in && ws_in < run_test)) exit 1
		}
	' "$wf"; then
		pass 'lint.yml defines cargo-test with ordered checkout, discovery, toolchain, cache and test'
	else
		fail 'lint.yml cargo-test job is missing required steps or has wrong order'
	fi
}

test_real_repo_discovery
test_synthetic_discovery
test_empty_and_non_git_failures
test_make_test_rust
test_workflow_definition

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
