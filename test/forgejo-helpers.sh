# shellcheck shell=sh
# shellcheck disable=SC2034

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd) || exit 1
forgejo_module=$repo_root/modules/forgejo
forgejo_resources=$forgejo_module/resources
stub_secret=stub-secret-value
failures=0

if [ "$(id -u)" = 0 ]; then
	printf 'skipped: tests cannot run as root (AEGIS_FORGEJO_TEST_ROOT is ignored for uid 0)\n'
	[ -z "${CI:-}" ] || exit 1
	exit 0
fi

scratch=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${scratch:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM
command_output=$scratch/command-output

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

output_has() {
	grep -qF -- "$1" "$command_output"
}

write_stub() {
	{
		printf '#!/bin/sh\nstub_host="%s"\nstub_root="%s"\n' "$host" "$host_root"
		cat <<'EOF'
stub_value() {
	cat "$stub_host/stubs/$1" 2>/dev/null || printf '%s\n' "$2"
}
printf '%s %s\n' "${0##*/}" "$*" >>"$stub_host/commands.log"
EOF
		cat
	} >"$1" || exit 1
	chmod +x "$1" || exit 1
}

set_stub() {
	printf '%s\n' "$2" >"$host/stubs/$1" || exit 1
}

make_empty_host() {
	host=$scratch/$1
	host_root=$host/root
	host_bin=$host/bin
	host_log=$host/commands.log
	mkdir -p "$host_bin" "$host/stubs" "$host_root/etc" "$host_root/run" \
		"$host_root/usr/bin" || exit 1
	: >"$host_log" || exit 1
	write_stub "$host_bin/systemctl" <<'EOF'
case $1 in
	is-active) exit "$(stub_value service-active-status 3)" ;;
	is-enabled) exit "$(stub_value unit-enabled-status 0)" ;;
	show)
		case " $* " in
			*' LoadState '*) stub_value unit-load-state loaded ;;
			*' ExecMainStartTimestamp '*) stub_value service-started-at '' ;;
		esac
		;;
	enable | start | restart | disable) exit "$(stub_value "$1-status" 0)" ;;
esac
EOF
	write_stub "$host_bin/systemd-tmpfiles" <<'EOF'
[ "$(stub_value tmpfiles-status 0)" -eq 0 ] || exit 1
mkdir -p "$stub_root/var/lib/aegis-forgejo"
: >>"$stub_root/run/aegis-forgejo.lock"
EOF
	write_stub "$host_bin/curl" <<'EOF'
exit "$(stub_value curl-status 0)"
EOF
	write_stub "$host_bin/pacman" <<'EOF'
exit "$(stub_value pacman-status 0)"
EOF
	write_stub "$host_root/usr/bin/forgejo" <<'EOF'
[ "$1 $2" = 'generate secret' ] || exit 2
case $(stub_value generator-mode ok) in
	ok) printf 'stub-secret-value-%s' "$3" ;;
	fails)
		printf 'partial'
		exit 1
		;;
	silent) ;;
esac
EOF
}

run_in_host() {
	env "PATH=$host_bin:$PATH" "AEGIS_FORGEJO_TEST_ROOT=$host_root" \
		AEGIS_FORGEJO_TEST_HEALTH_WAIT_SECONDS=1 "$@"
}

make_host() {
	make_empty_host "$1"
	run_in_host sh "$forgejo_resources/manifest.sh" install || exit 1
}

aegis_forgejo() {
	run_in_host "$host_root/usr/local/bin/aegis-forgejo" "$@"
}

run_job() {
	job_name=$1
	shift
	run_in_host "$host_root/usr/local/libexec/aegis-forgejo/$job_name" "$@"
}

write_instance_env() {
	mkdir -p "$host_root/etc/aegis-forgejo" || exit 1
	printf '%s\n' "$@" >"$host_root/etc/aegis-forgejo/instance.env" || exit 1
}

snapshot_host() {
	find "$host_root" -printf '%p %y %m %s %T@ %C@\n' | LC_ALL=C sort
}

logged() {
	grep -qxF -- "$1" "$host_log"
}

logs_expose_secret() {
	[ -n "$(find "$1" -name commands.log \
		-exec grep -lF -- "$stub_secret" {} +)" ]
}

finish_tests() {
	if logs_expose_secret "$scratch"; then
		fail 'stubbed command arguments leaked the stub secret'
	fi
	[ "$failures" -eq 0 ] || {
		printf '%s test(s) failed\n' "$failures"
		exit 1
	}
}
