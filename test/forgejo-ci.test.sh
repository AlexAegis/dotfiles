#!/bin/sh

set -u

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd -P) || exit 1
failures=0

scratch=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${scratch:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM
scratch=$(CDPATH='' cd -- "$scratch" && pwd -P) || exit 1

git rev-parse --local-env-vars >"$scratch/git-vars" 2>/dev/null || :
while IFS= read -r git_var; do
	[ -n "$git_var" ] || continue
	unset "$git_var"
done <"$scratch/git-vars"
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
	HOME="$scratch/home" XDG_CONFIG_HOME="$scratch/config" \
		GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 \
		GIT_AUTHOR_NAME='test' GIT_AUTHOR_EMAIL='test@example.invalid' \
		GIT_COMMITTER_NAME='test' GIT_COMMITTER_EMAIL='test@example.invalid' \
		git -C "$target" "$@"
}

mkdir -p "$scratch/home" "$scratch/config" || exit 1

write_logging_test() {
	cat >"$1" <<EOF || exit 1
#!/bin/sh
printf '%s\n' "$2" >>"\$TEST_LOG"
[ "\${FAIL_TEST:-}" != "$2" ] || exit 1
EOF
	chmod +x "$1" || exit 1
}

test_makefile_targets() {
	suite=$scratch/suite
	mkdir -p "$suite/test" || exit 1
	cp "$repo_root/Makefile" "$suite/Makefile" || exit 1
	write_logging_test "$suite/test/forgejo.test.sh" forgejo
	write_logging_test "$suite/test/forgejo-a.test.sh" forgejo-a
	write_logging_test "$suite/test/other-a.test.sh" other-a
	write_logging_test "$suite/test/other-b.test.sh" other-b

	log=$scratch/all.log
	: >"$log"
	if TEST_LOG="$log" make -C "$suite" --no-print-directory test \
		>"$scratch/all.out" 2>"$scratch/all.err" &&
		[ "$(LC_ALL=C sort "$log" | tr '\n' ' ')" = \
			'forgejo forgejo-a other-a other-b ' ] &&
		grep -qF 'Success, all tests passed.' "$scratch/all.out"; then
		pass 'make test runs all Forgejo and non-Forgejo tests'
	else
		fail 'make test runs all Forgejo and non-Forgejo tests'
	fi

	log=$scratch/limited.log
	: >"$log"
	if make -C "$suite" --no-print-directory "test_limit=env TEST_LOG=$log" test \
		>"$scratch/limited.out" 2>"$scratch/limited.err" &&
		[ "$(LC_ALL=C sort "$log" | tr '\n' ' ')" = \
			'forgejo forgejo-a other-a other-b ' ]; then
		pass 'make starts each test file with test_limit'
	else
		fail 'make starts each test file with test_limit'
	fi

	log=$scratch/forgejo.log
	: >"$log"
	if TEST_LOG="$log" make -C "$suite" --no-print-directory test-forgejo \
		>"$scratch/forgejo.out" 2>"$scratch/forgejo.err" &&
		[ "$(LC_ALL=C sort "$log" | tr '\n' ' ')" = 'forgejo forgejo-a ' ] &&
		grep -qF 'Success, all Forgejo tests passed.' "$scratch/forgejo.out"; then
		pass 'make test-forgejo runs only Forgejo tests'
	else
		fail 'make test-forgejo runs only Forgejo tests'
	fi

	log=$scratch/non-forgejo.log
	: >"$log"
	if TEST_LOG="$log" make -C "$suite" --no-print-directory test-non-forgejo \
		>"$scratch/non-forgejo.out" 2>"$scratch/non-forgejo.err" &&
		[ "$(LC_ALL=C sort "$log" | tr '\n' ' ')" = 'other-a other-b ' ] &&
		grep -qF 'Success, all non-Forgejo tests passed.' \
			"$scratch/non-forgejo.out"; then
		pass 'make test-non-forgejo runs only non-Forgejo tests'
	else
		fail 'make test-non-forgejo runs only non-Forgejo tests'
	fi

	log=$scratch/forgejo-fail.log
	: >"$log"
	if TEST_LOG="$log" FAIL_TEST=forgejo-a make -C "$suite" --no-print-directory \
		test-forgejo >"$scratch/forgejo-fail.out" 2>"$scratch/forgejo-fail.err"; then
		fail 'make test-forgejo fails when a Forgejo test fails'
	elif [ "$(LC_ALL=C sort "$log" | tr '\n' ' ')" = 'forgejo forgejo-a ' ] &&
		! grep -qF 'Success, all Forgejo tests passed.' \
			"$scratch/forgejo-fail.out"; then
		pass 'make test-forgejo keeps running and exits non-zero on failure'
	else
		fail 'make test-forgejo keeps running and exits non-zero on failure'
	fi

	log=$scratch/non-forgejo-fail.log
	: >"$log"
	if TEST_LOG="$log" FAIL_TEST=other-a make -C "$suite" --no-print-directory \
		test-non-forgejo >"$scratch/non-forgejo-fail.out" \
		2>"$scratch/non-forgejo-fail.err"; then
		fail 'make test-non-forgejo fails when a non-Forgejo test fails'
	elif [ "$(LC_ALL=C sort "$log" | tr '\n' ' ')" = 'other-a other-b ' ] &&
		! grep -qF 'Success, all non-Forgejo tests passed.' \
			"$scratch/non-forgejo-fail.out"; then
		pass 'make test-non-forgejo keeps running and exits non-zero on failure'
	else
		fail 'make test-non-forgejo keeps running and exits non-zero on failure'
	fi

	only_non=$scratch/only-non-forgejo
	mkdir -p "$only_non/test" || exit 1
	cp "$repo_root/Makefile" "$only_non/Makefile" || exit 1
	write_logging_test "$only_non/test/other-a.test.sh" other-a
	if TEST_LOG="$scratch/empty.log" make -C "$only_non" --no-print-directory \
		test-forgejo >"$scratch/only-non.out" 2>"$scratch/only-non.err"; then
		fail 'make test-forgejo fails when no Forgejo tests exist'
	elif grep -qF 'No Forgejo tests listed' "$scratch/only-non.err"; then
		pass 'make test-forgejo refuses an empty test list'
	else
		fail 'make test-forgejo refuses an empty test list'
	fi

	only_fg=$scratch/only-forgejo
	mkdir -p "$only_fg/test" || exit 1
	cp "$repo_root/Makefile" "$only_fg/Makefile" || exit 1
	write_logging_test "$only_fg/test/forgejo-a.test.sh" forgejo-a
	if TEST_LOG="$scratch/empty.log" make -C "$only_fg" --no-print-directory \
		test-non-forgejo >"$scratch/only-fg.out" 2>"$scratch/only-fg.err"; then
		fail 'make test-non-forgejo fails when no non-Forgejo tests exist'
	elif grep -qF 'No non-Forgejo tests listed' "$scratch/only-fg.err"; then
		pass 'make test-non-forgejo refuses an empty test list'
	else
		fail 'make test-non-forgejo refuses an empty test list'
	fi
}

test_workflow_structure() {
	wf=$repo_root/.github/workflows/lint.yml
	if awk '
		/^[[:space:]]*#/ { next }
		{
			line = $0
			sub(/[[:space:]]+#.*/, "", line)
		}
		line ~ /^on:[[:space:]]*$/ { in_on = 1; next }
		in_on && line ~ /^[A-Za-z0-9_-]+:/ { in_on = 0 }
		in_on {
			if (line ~ /^[[:space:]]*paths(-ignore)?:/) bad_paths = 1
			if (line ~ /^  push:[[:space:]]*$/) { has_push = 1; on_key = "push" }
			else if (line ~ /^  pull_request:[[:space:]]*$/) { has_pr = 1; on_key = "pr" }
			else if (line ~ /^  workflow_dispatch:[[:space:]]*$/) { has_dispatch = 1; on_key = "" }
			else if (line ~ /^    branches:[[:space:]]*\[master\][[:space:]]*$/) {
				if (on_key == "push") push_master = 1
				if (on_key == "pr") pr_master = 1
			}
		}
		line ~ /^  lint:[[:space:]]*$/ { job = "lint"; step = 0; next }
		line ~ /^  forgejo-test:[[:space:]]*$/ { job = "forgejo"; step = 0; next }
		line ~ /^  [A-Za-z0-9_-]+:[[:space:]]*$/ { job = ""; step = 0; next }
		job == "lint" {
			if (line ~ /^    if:/) lint_job_if = 1
			if (line ~ /^    name:/ && line !~ /^    name:[[:space:]]*lint[[:space:]]*$/) lint_bad_name = 1
			if (line ~ /^        run:[[:space:]]*make lint[[:space:]]*$/) lint_lint = 1
			if (line ~ /^        run:[[:space:]]*make format-check[[:space:]]*$/) lint_fmt = 1
			if (line ~ /^        run:[[:space:]]*make test-non-forgejo[[:space:]]*$/) lint_test = 1
			if (line ~ /^        run:[[:space:]]*make test([[:space:]]|$)/) lint_full_test = 1
			if (index(line, " test-forgejo") > 0 ||
				index(line, "/usr/local/bin/forgejo") > 0 ||
				index(line, "forgejo/forgejo/releases") > 0 ||
				index(line, "code.forgejo.org") > 0) lint_forgejo = 1
		}
		job == "forgejo" {
			if (line ~ /^    needs:/) fg_needs = 1
			if (line ~ /^    if:/) fg_job_if = 1
			if (line ~ /^    runs-on:[[:space:]]*ubuntu-latest[[:space:]]*$/) fg_runner = 1
			if (line ~ /^      - /) { step++; in_env = 0 }
			if (step > 0) {
				if (line ~ /^        env:[[:space:]]*$/) in_env = 1
				else if (line ~ /^        [A-Za-z0-9_-]+:/) in_env = 0
				if (line ~ /^        if:/) {
					step_has_if[step] = 1
					if (line ~ /^        if:[[:space:]]*\$\{\{ steps\.changes\.outputs\.run == '\''true'\'' \}\}[[:space:]]*$/) {
						step_if_ok[step] = 1
					}
				}
				if (line ~ /^      - uses:[[:space:]]*actions\/checkout@v7[[:space:]]*$/) checkout_step = step
				if (line ~ /^          fetch-depth:[[:space:]]*2[[:space:]]*$/) depth_step = step
				if (line ~ /^        id:[[:space:]]*changes[[:space:]]*$/) changes_step = step
				if (in_env && line ~ /^          EVENT_NAME:[[:space:]]*\$\{\{ github\.event_name \}\}[[:space:]]*$/) event_env_step = step
				if (index(line, "sha256sum --check") > 0) install_step = step
				if (line ~ /^        run:[[:space:]]*\*install-traefik[[:space:]]*$/) traefik_step = step
				if (line ~ /^        run:[[:space:]]*make -j"\$\(nproc\)" --output-sync=target test_limit="timeout -k 1m 10m" test-forgejo[[:space:]]*$/) test_step = step
			}
		}
		END {
			if (bad_paths || !has_push || !push_master || !has_pr || !pr_master || !has_dispatch) exit 1
			if (lint_job_if || lint_bad_name || !lint_lint || !lint_fmt || !lint_test || lint_full_test || lint_forgejo) exit 1
			if (fg_needs || fg_job_if || !fg_runner) exit 1
			if (!checkout_step || depth_step != checkout_step || step_has_if[checkout_step]) exit 1
			if (!changes_step || event_env_step != changes_step || step_has_if[changes_step]) exit 1
			if (!install_step || !step_if_ok[install_step]) exit 1
			if (!traefik_step || !step_if_ok[traefik_step] || traefik_step > test_step) exit 1
			if (!test_step || !step_if_ok[test_step]) exit 1
			if (!(checkout_step < changes_step && changes_step < install_step && install_step < test_step)) exit 1
		}
	' "$wf"; then
		pass 'lint.yml splits lint and path-filtered parallel forgejo-test cleanly'
	else
		fail 'lint.yml splits lint and path-filtered parallel forgejo-test cleanly'
	fi
}

extract_filter_script() {
	awk '
		/^  forgejo-test:[[:space:]]*$/ { in_job = 1; next }
		in_job && /^  [A-Za-z0-9_-]+:[[:space:]]*$/ { in_job = 0; in_step = 0; in_run = 0 }
		in_job && /^      - name: Check Forgejo paths[[:space:]]*$/ { in_step = 1; next }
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

run_filter_case() {
	case_name=$1
	event_name=$2
	expected=$3
	work_repo=$4
	for runner in sh bash; do
		out_file=$scratch/gh-out-$case_name-$runner
		: >"$out_file"
		if [ "$runner" = bash ]; then
			(cd "$work_repo" && EVENT_NAME="$event_name" GITHUB_OUTPUT="$out_file" \
				bash --noprofile --norc -eo pipefail "$filter_script")
		else
			(cd "$work_repo" && EVENT_NAME="$event_name" GITHUB_OUTPUT="$out_file" \
				sh -e "$filter_script")
		fi
		status=$?
		if [ "$status" -eq 0 ] &&
			[ "$(cat "$out_file")" = "run=$expected" ] &&
			[ "$(wc -l <"$out_file")" -eq 1 ]; then
			pass "path filter ($runner) returns run=$expected for $case_name"
		else
			fail "path filter ($runner) returns run=$expected for $case_name"
			sed 's/^/    /' "$out_file"
		fi
	done
}

make_pr_merge_checkout() {
	case_dir=$scratch/case-$1
	rel_path=$2
	action=$3
	mkdir -p "$case_dir/origin" "$case_dir/shallow" || exit 1
	run_git "$case_dir/origin" init -q -b master || exit 1
	mkdir -p "$case_dir/origin/modules/forgejo" "$case_dir/origin/test" || exit 1
	printf 'base\n' >"$case_dir/origin/README.md"
	printf 'old\n' >"$case_dir/origin/test/forgejo-old.test.sh"
	run_git "$case_dir/origin" add README.md test/forgejo-old.test.sh &&
		run_git "$case_dir/origin" commit -q -m 'base' || exit 1

	run_git "$case_dir/origin" switch -q -c pr || exit 1
	case $action in
		add)
			mkdir -p "$case_dir/origin/$(dirname -- "$rel_path")" || exit 1
			printf 'change\n' >"$case_dir/origin/$rel_path"
			run_git "$case_dir/origin" add -- "$rel_path" || exit 1
			;;
		rename-out)
			run_git "$case_dir/origin" mv test/forgejo-old.test.sh \
				test/renamed-other.test.sh || exit 1
			;;
	esac
	run_git "$case_dir/origin" commit -q -m 'pr change 1' || exit 1
	printf 'second\n' >>"$case_dir/origin/README.md"
	run_git "$case_dir/origin" add README.md &&
		run_git "$case_dir/origin" commit -q -m 'pr change 2' || exit 1

	run_git "$case_dir/origin" switch -q master || exit 1
	mkdir -p "$case_dir/origin/modules/forgejo" || exit 1
	printf 'master\n' >"$case_dir/origin/modules/forgejo/master-only.txt"
	run_git "$case_dir/origin" add modules/forgejo/master-only.txt &&
		run_git "$case_dir/origin" commit -q -m 'master move' || exit 1

	run_git "$case_dir/origin" switch -q --detach master || exit 1
	run_git "$case_dir/origin" merge -q --no-ff pr -m 'pr merge' || exit 1
	run_git "$case_dir/origin" update-ref refs/pull/1/merge HEAD || exit 1

	run_git "$case_dir/shallow" init -q || exit 1
	run_git "$case_dir/shallow" remote add origin "file://$case_dir/origin" || exit 1
	run_git "$case_dir/shallow" fetch -q --no-tags --depth=2 origin \
		+refs/pull/1/merge:refs/remotes/pull/1/merge || exit 1
	run_git "$case_dir/shallow" switch -q --detach refs/remotes/pull/1/merge || exit 1
}

test_path_filter_behavior() {
	filter_script=$scratch/check-forgejo-paths.sh
	extract_filter_script "$filter_script" || {
		fail 'could not extract Check Forgejo paths script from lint.yml'
		return
	}

	make_pr_merge_checkout mod-forgejo modules/forgejo/resources/service.sh add
	run_filter_case mod-forgejo pull_request true "$scratch/case-mod-forgejo/shallow"

	make_pr_merge_checkout test-forgejo test/forgejo-service.test.sh add
	run_filter_case test-forgejo pull_request true "$scratch/case-test-forgejo/shallow"

	make_pr_merge_checkout mod-traefik modules/traefik/resources/aegis-route add
	run_filter_case mod-traefik pull_request true "$scratch/case-mod-traefik/shallow"

	make_pr_merge_checkout test-traefik test/traefik-server-helpers.sh add
	run_filter_case test-traefik pull_request true "$scratch/case-test-traefik/shallow"

	make_pr_merge_checkout port-helpers test/port-helpers.sh add
	run_filter_case port-helpers pull_request true \
		"$scratch/case-port-helpers/shallow"

	make_pr_merge_checkout root-makefile Makefile add
	run_filter_case root-makefile pull_request true "$scratch/case-root-makefile/shallow"

	make_pr_merge_checkout workflow .github/workflows/lint.yml add
	run_filter_case workflow pull_request true "$scratch/case-workflow/shallow"

	make_pr_merge_checkout rename-out '' rename-out
	run_filter_case rename-out pull_request true "$scratch/case-rename-out/shallow"

	make_pr_merge_checkout quoted-path 'modules/forgejo/a"b.sh' add
	run_filter_case quoted-path pull_request true "$scratch/case-quoted-path/shallow"

	make_pr_merge_checkout backslash-path 'modules/forgejo/a\b.sh' add
	run_filter_case backslash-path pull_request true \
		"$scratch/case-backslash-path/shallow"

	make_pr_merge_checkout unrelated modules/github-runner/readme.md add
	run_filter_case unrelated pull_request false "$scratch/case-unrelated/shallow"
	run_filter_case push-always push true "$scratch/case-unrelated/shallow"
	run_filter_case dispatch-always workflow_dispatch true \
		"$scratch/case-unrelated/shallow"

	make_pr_merge_checkout prefix-trap modules/forgejo-extra/readme.md add
	run_filter_case prefix-trap pull_request false "$scratch/case-prefix-trap/shallow"

	make_pr_merge_checkout nested-makefile modules/other/Makefile add
	run_filter_case nested-makefile pull_request false \
		"$scratch/case-nested-makefile/shallow"

	make_pr_merge_checkout other-test test/other-forgejo.test.sh add
	run_filter_case other-test pull_request false "$scratch/case-other-test/shallow"

	make_pr_merge_checkout port-test test/port.test.sh add
	run_filter_case port-test pull_request false "$scratch/case-port-test/shallow"

	make_pr_merge_checkout port-suffix test/port-helpers.sh.bak add
	run_filter_case port-suffix pull_request false \
		"$scratch/case-port-suffix/shallow"

	make_pr_merge_checkout port-dot test/port-helpersXsh add
	run_filter_case port-dot pull_request false "$scratch/case-port-dot/shallow"

	make_pr_merge_checkout port-nested a/test/port-helpers.sh add
	run_filter_case port-nested pull_request false \
		"$scratch/case-port-nested/shallow"

	non_merge=$scratch/non-merge
	mkdir -p "$non_merge" || exit 1
	run_git "$non_merge" init -q -b master || exit 1
	printf 'one\n' >"$non_merge/unrelated.txt"
	run_git "$non_merge" add unrelated.txt &&
		run_git "$non_merge" commit -q -m 'single' || exit 1
	run_filter_case non-merge-fallback pull_request true "$non_merge"
}

test_makefile_targets
test_workflow_structure
test_path_filter_behavior

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
