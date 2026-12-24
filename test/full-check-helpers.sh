# shellcheck shell=sh
# shellcheck disable=SC2034

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd) || exit 1
full_check_module=$repo_root/modules/full-check
full_check_command=${FULL_CHECK_TEST_COMMAND:-$full_check_module/resources/aegis-full-check}
wait_limit_seconds=${FULL_CHECK_TEST_WAIT_LIMIT_SECONDS:-60}
failures=0

if [ "$(id -u)" = 0 ]; then
	printf 'skipped: tests cannot run as root (AEGIS_FULL_CHECK_TEST_* is ignored for uid 0)\n'
	[ -z "${CI:-}" ] || exit 1
	exit 0
fi

scratch=$(mktemp -d) && scratch=$(cd -P -- "$scratch" && pwd -P) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${scratch:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM
command_output=$scratch/command-output
records="$scratch/check records"
export_parent="$scratch/export parent"
lock_file=$scratch/lock
mkdir -p "$records" "$export_parent" "$scratch/home" || exit 1
: >"$lock_file" || exit 1

env | sed -n 's/^\(GIT_[A-Za-z0-9_]*\)=.*/\1/p' >"$scratch/git-vars" || exit 1
while IFS= read -r git_var; do
	unset "$git_var"
done <"$scratch/git-vars"
unset CDPATH FULL_CHECK_CHANGED AEGIS_FULL_CHECK_QUEUED \
	AEGIS_FULL_CHECK_SESSION AEGIS_FULL_CHECK_GRACE_SECONDS

HOME=$scratch/home
XDG_CONFIG_HOME=$scratch/home/.config
GIT_CONFIG_NOSYSTEM=1
TMPDIR=$export_parent
AEGIS_FULL_CHECK_TEST_LOCK=$lock_file
export HOME XDG_CONFIG_HOME GIT_CONFIG_NOSYSTEM TMPDIR records \
	full_check_command AEGIS_FULL_CHECK_TEST_LOCK
cat >"$HOME/.gitconfig" <<'EOT' || exit 1
[user]
	name = test
	email = test@example.invalid
[init]
	defaultBranch = main
[protocol "file"]
	allow = always
EOT

pass() {
	printf 'ok: %s\n' "$1"
}

fail() {
	printf 'FAIL: %s\n' "$1"
	failures=$((failures + 1))
}

expect() {
	expectation=$1
	shift
	if "$@"; then
		pass "$expectation"
	else
		fail "$expectation"
	fi
}

expect_status() {
	wanted_status=$1
	expectation=$2
	shift 2
	actual_status=0
	"$@" >"$command_output" 2>&1 || actual_status=$?
	if [ "$actual_status" -eq "$wanted_status" ]; then
		pass "$expectation"
	else
		fail "$expectation (status $actual_status, expected $wanted_status)"
		sed 's/^/    /' "$command_output"
	fi
}

expect_text() {
	if [ "$2" = "$3" ]; then
		pass "$1"
	else
		fail "$1"
		printf '    expected: %s\n    got: %s\n' "$2" "$3"
	fi
}

output_has() {
	grep -qF -- "$1" "$command_output"
}

output_lacks() {
	! grep -qF -- "$1" "$command_output"
}

record_text() {
	cat "$records/$1" 2>/dev/null || printf 'no record %s\n' "$1"
}

has_record() {
	[ -e "$records/$1" ]
}

lacks_record() {
	[ ! -e "$records/$1" ]
}

clear_records() {
	rm -rf -- "${records:?}" && mkdir -p "$records" || exit 1
}

no_export_left() {
	[ -z "$(find "$export_parent" -mindepth 1 -maxdepth 1)" ]
}

is_running() {
	case $(ps -o stat= -p "$1" 2>/dev/null) in
		'' | Z*) return 1 ;;
	esac
}

is_gone() {
	[ -n "$1" ] && ! is_running "$1"
}

read_fifo() {
	timeout "$wait_limit_seconds" cat "$1" || {
		fail "no event on $1 within $wait_limit_seconds s" >&2
		finish_tests >&2
	}
}

wait_for() {
	awaited=$1
	shift
	deadline=$(($(date +%s) + wait_limit_seconds))
	until "$@"; do
		if [ "$(date +%s)" -ge "$deadline" ]; then
			fail "$awaited did not happen within $wait_limit_seconds s"
			finish_tests
		fi
		sleep 0.02
	done
}

lock_is_free() {
	flock -n "$lock_file" true
}

make_fifos() {
	ready=$scratch/ready
	release=$scratch/release
	export ready release
	mkfifo "$ready" "$release" || exit 1
}

open_fifo() {
	timeout "$wait_limit_seconds" sh -c ': >"$1"' sh "$1" || {
		fail "no reader of $1 within $wait_limit_seconds s"
		finish_tests
	}
}

open_release() {
	open_fifo "$release"
}

wait_for_exit() {
	wait_for "end of process $1" is_gone "$1"
	wait "$1"
}

end_started() {
	started_status=0
	wait_for_exit "$started_pid" || started_status=$?
}

start_queue() {
	env --default-signal=HUP,INT,TERM "$full_check_command" queue "$@" \
		>"$scratch/started-output" 2>&1 &
	started_pid=$!
}

write_shim() {
	real_program=$(command -v "$1") || exit 1
	shims=$scratch/shims
	rm -rf -- "${shims:?}" && mkdir "$shims" || exit 1
	{
		printf '#!/bin/sh\n'
		cat
		printf 'exec %s "$@"\n' "$real_program"
	} >"$shims/$1" || exit 1
	chmod +x "$shims/$1" || exit 1
}

in_dir() {
	(
		target_dir=$1
		shift
		cd -- "$target_dir" && "$@"
	)
}

write_check() {
	mkdir -p "$1/.githooks" || exit 1
	{
		printf '#!/bin/sh\n'
		cat
	} >"$1/.githooks/full-check" || exit 1
	chmod +x "$1/.githooks/full-check" || exit 1
}

make_repository() {
	git init -q "$1" || exit 1
	for hook_name in pre-commit pre-merge-commit; do
		# shellcheck disable=SC2016
		printf '#!/bin/sh\nexec "$full_check_command" staged\n' \
			>"$1/.git/hooks/$hook_name" || exit 1
		chmod +x "$1/.git/hooks/$hook_name" || exit 1
	done
}

commit_unchecked() {
	git -C "$1" add -A && git -C "$1" commit -q --no-verify -m "$2" || exit 1
}

finish_tests() {
	[ "$failures" -eq 0 ] || {
		printf '%s test(s) failed\n' "$failures"
		exit 1
	}
	exit 0
}
