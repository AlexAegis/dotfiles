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

check_make_rust_target() {
	target=$1
	cargo_args=$2
	success_msg=$3
	stub_bin="$tmp/bin"

	expected_log="$tmp/expected-${target}.log"
	printf "%s\t%s\t0\n" \
		"$repo/modules/alpha" "$cargo_args" \
		"$repo/modules/beta/tool" "$cargo_args" \
		"$repo/modules/with space/crate" "$cargo_args" \
		"$repo/modules/ws-extra" "$cargo_args" \
		"$repo/modules/ws" "$cargo_args" \
		"$repo/modules/ws_extra" "$cargo_args" >"$expected_log" || exit 1

	log_ok="$tmp/cargo-${target}-ok.log"
	: >"$log_ok"
	if PATH="$stub_bin:$PATH" CARGO_LOG="$log_ok" \
		make -C "$repo" --no-print-directory "$target" >"$tmp/${target}-ok.out" 2>"$tmp/${target}-ok.err"; then
		if cmp -s "$expected_log" "$log_ok" &&
			grep -qF "$success_msg" "$tmp/${target}-ok.out"; then
			pass "make $target runs cargo in every crate with empty stdin"
		else
			fail "make $target did not invoke cargo as expected"
			cat "$log_ok"
		fi
	else
		fail "make $target failed when stub cargo succeeded"
		cat "$tmp/${target}-ok.err"
	fi

	log_fail="$tmp/cargo-${target}-fail.log"
	: >"$log_fail"
	if PATH="$stub_bin:$PATH" CARGO_LOG="$log_fail" FAIL_DIR="$repo/modules/alpha" \
		make -C "$repo" --no-print-directory "$target" >"$tmp/${target}-fail.out" 2>"$tmp/${target}-fail.err"; then
		fail "make $target succeeded after first crate failed"
	elif cmp -s "$expected_log" "$log_fail" &&
		! grep -qF "$success_msg" "$tmp/${target}-fail.out"; then
		pass "make $target keeps checking remaining crates and exits non-zero on failure"
	else
		fail "make $target did not finish all crates or printed success on failure"
		cat "$log_fail"
	fi

	log_empty="$tmp/cargo-${target}-empty.log"
	: >"$log_empty"
	if PATH="$stub_bin:$PATH" CARGO_LOG="$log_empty" \
		make -C "$empty" --no-print-directory "$target" >"$tmp/${target}-empty.out" 2>"$tmp/${target}-empty.err"; then
		fail "make $target succeeded with no Cargo projects"
	elif [ ! -s "$log_empty" ] && ! grep -qF "$success_msg" "$tmp/${target}-empty.out"; then
		pass "make $target fails without invoking cargo when no crate exists"
	else
		fail "make $target invoked cargo or reported success on empty repository"
	fi

	log_nongit="$tmp/cargo-${target}-nongit.log"
	: >"$log_nongit"
	if GIT_CEILING_DIRECTORIES="$tmp" PATH="$stub_bin:$PATH" CARGO_LOG="$log_nongit" \
		make -C "$nongit" --no-print-directory "$target" >"$tmp/${target}-nongit.out" 2>"$tmp/${target}-nongit.err"; then
		fail "make $target succeeded outside a Git repository"
	elif [ ! -s "$log_nongit" ] && ! grep -qF "$success_msg" "$tmp/${target}-nongit.out"; then
		pass "make $target fails without invoking cargo outside a Git repository"
	else
		fail "make $target invoked cargo or reported success outside a Git repository"
	fi
}

test_make_rust_targets() {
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

	check_make_rust_target \
		test-rust \
		'test --locked --workspace' \
		'Success, all Rust tests passed.'
	check_make_rust_target \
		lint-rust \
		'clippy --workspace --all-targets --all-features --locked -- -D warnings' \
		'Success, all Rust lints passed.'
	check_make_rust_target \
		format-check-rust \
		'fmt --all -- --check' \
		'Success, all Rust files are formatted.'
}

test_workflow_definition() {
	wf="$root/.github/workflows/lint.yml"
	expected_if="\${{ !cancelled() && steps.cache.outcome == 'success' }}"
	if awk -v expected_if="$expected_if" '
		/^  cargo-test:[[:space:]]*$/ { in_job = 1; next }
		in_job && /^  [A-Za-z0-9_-]+:/ { in_job = 0 }
		!in_job { next }
		/^[[:space:]]*#/ { next }
		{
			line = $0
			sub(/[[:space:]]+#.*/, "", line)
			if (line ~ /^[[:space:]]*$/) next
			if (line ~ /^[[:space:]]*-[[:space:]]/) step++
			if (line ~ /submodules:/ || line ~ /continue-on-error:/) bad_flag = 1
			if ((!step && line ~ /^[[:space:]]+if:/) || line ~ /^    if:/) bad_flag = 1
			if (!runs_on && line ~ /^[[:space:]]+runs-on:[[:space:]]+ubuntu-latest[[:space:]]*$/) runs_on = 1
			if (!step) next
			if (line ~ /^[[:space:]]+(-[[:space:]]+)?uses:[[:space:]]+actions\/checkout@v7[[:space:]]*$/) checkout = step
			if (line ~ /^[[:space:]]+(-[[:space:]]+)?id:[[:space:]]+crates[[:space:]]*$/) id_crates = step
			if (index(line, "workspaces=$(make --no-print-directory -s rust-crates)") > 0) discover = step
			if (index(line, "workspaces<<") > 0) ws_out = step
			if (index(line, ">>\"$GITHUB_OUTPUT\"") > 0) gh_out = step
			if (line ~ /^[[:space:]]+(-[[:space:]]+)?uses:[[:space:]]+dtolnay\/rust-toolchain@stable[[:space:]]*$/) toolchain = step
			if (line ~ /^[[:space:]]+with:[[:space:]]*$/) has_with[step] = 1
			if (line ~ /^[[:space:]]+components:[[:space:]]+/) {
				comp = line
				sub(/^[[:space:]]+components:[[:space:]]+/, "", comp)
				if (("," comp ",") ~ /[,[:space:]]clippy[,[:space:]]/ &&
					("," comp ",") ~ /[,[:space:]]rustfmt[,[:space:]]/) comp_step = step
			}
			if (line ~ /^[[:space:]]+(-[[:space:]]+)?uses:[[:space:]]+Swatinem\/rust-cache@v2[[:space:]]*$/) cache = step
			if (line ~ /^[[:space:]]+(-[[:space:]]+)?id:[[:space:]]+cache[[:space:]]*$/) id_cache = step
			if (line ~ /^[[:space:]]+workspaces:[[:space:]]+\$\{\{[[:space:]]*steps\.crates\.outputs\.workspaces[[:space:]]*\}\}[[:space:]]*$/) ws_in = step
			if (line ~ /^[[:space:]]+(-[[:space:]]+)?if:[[:space:]]+/) {
				cond = line
				sub(/^[[:space:]]+(-[[:space:]]+)?if:[[:space:]]+/, "", cond)
				sub(/[[:space:]]+$/, "", cond)
				step_if[step] = cond
			}
			if (line ~ /^[[:space:]]+(-[[:space:]]+)?run:[[:space:]]+make format-check-rust[[:space:]]*$/) run_fmt = step
			if (line ~ /^[[:space:]]+(-[[:space:]]+)?run:[[:space:]]+make lint-rust[[:space:]]*$/) run_lint = step
			if (line ~ /^[[:space:]]+(-[[:space:]]+)?run:[[:space:]]+make test-rust[[:space:]]*$/) run_test = step
			if (line ~ /^        working-directory: modules\/approval-queue\/approval-queue$/) queue_dir[step] = 1
			if (line ~ /^        run: cargo /) {
				sub(/^        run: cargo /, "", line)
				cargo[line] = step
			}
		}
		function queue_step(command, n) {
			n = cargo[command]
			return n > run_test && queue_dir[n] && step_if[n] == expected_if
		}
		END {
			if (bad_flag || !runs_on || !checkout || !id_crates || !discover ||
				!ws_out || !gh_out || !toolchain || !comp_step || !cache ||
				!id_cache || !ws_in || !run_fmt || !run_lint || !run_test) exit 1
			if (!(id_crates == discover && discover == ws_out && ws_out == gh_out)) exit 1
			if (!(comp_step == toolchain && has_with[toolchain])) exit 1
			if (!(id_cache == cache && ws_in == cache && has_with[cache])) exit 1
			if (!(checkout < discover && discover < cache && checkout < toolchain && toolchain < cache)) exit 1
			if (!(cache < run_fmt && run_fmt < run_lint && run_lint < run_test)) exit 1
			if (step_if[checkout] != "" || step_if[discover] != "" ||
				step_if[toolchain] != "" || step_if[cache] != "" ||
				step_if[run_fmt] != "") exit 1
			if (step_if[run_lint] != expected_if || step_if[run_test] != expected_if) exit 1
			if (!queue_step("test --locked -p approval-queue --no-default-features") ||
				!queue_step("test --locked -p command_center_backend") ||
				!queue_step("test --locked -p command_center_rune --no-default-features") ||
				!queue_step("test --locked -p approval-queue --features rune-devtools --test rune_projection_test --test rune_queue_test") ||
				!queue_step("build --locked -p approval-queue --bins") ||
				!queue_step("build --locked -p approval-queue --features rune --bin aegis_command_center_rune")) exit 1
		}
	' "$wf"; then
		pass 'lint.yml defines cargo-test with ordered checkout, discovery, toolchain, cache, format, lint and test'
	else
		fail 'lint.yml cargo-test job is missing required steps or has wrong order'
	fi
}

test_real_repo_discovery
test_synthetic_discovery
test_empty_and_non_git_failures
test_make_rust_targets
test_workflow_definition

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
