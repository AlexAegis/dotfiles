# shellcheck shell=sh
# shellcheck source-path=SCRIPTDIR
# shellcheck disable=SC2034

# shellcheck source=traefik-server-helpers.sh
. "$(dirname -- "$0")/traefik-server-helpers.sh"

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd) || exit 1
traefik_module=$repo_root/modules/traefik
test_domain=$(cat "$traefik_module/resources/domain") || exit 1
failures=0

if [ "$(id -u)" = 0 ]; then
	printf 'skipped: AEGIS_TRAEFIK_TEST_ROOT has no effect for root\n'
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

output_lacks() {
	! output_has "$1"
}

logged() {
	grep -qxF -- "$1" "$host_log"
}

not_logged() {
	! grep -q -- "$1" "$host_log"
}

write_stub() {
	{
		printf '#!/bin/sh\nstub_dir=%s\n' "$host/stubs"
		cat <<'STUB'
stub_value() {
	cat "$stub_dir/$1" 2>/dev/null || printf '%s\n' "$2"
}
printf '%s %s\n' "${0##*/}" "$*" >>"$stub_dir/../commands.log"
STUB
		cat
	} >"$host_bin/$1" || exit 1
	chmod +x "$host_bin/$1" || exit 1
}

set_stub() {
	printf '%s\n' "$2" >"$host/stubs/$1" || exit 1
}

make_host() {
	host=$scratch/$1
	host_root=$host/root
	host_bin=$host/bin
	host_log=$host/commands.log
	host_routes=$host_root/etc/traefik/routes
	host_token=$host_root/etc/credstore.encrypted/aegis-traefik-dns-token
	mkdir -p "$host_bin" "$host/stubs" "$host_root/run" || exit 1
	: >"$host_log" || exit 1
	write_stub systemctl <<'STUB'
exit "$(stub_value "systemctl-$1" 0)"
STUB
	write_stub pacman <<'STUB'
exit "$(stub_value "pacman$1" 0)"
STUB
	write_stub systemd-tmpfiles <<'STUB'
STUB
	write_stub journalctl <<'STUB'
stub_value certificate-error ''
STUB
	write_stub systemd-creds <<'STUB'
case $1 in
	encrypt)
		printf 'encrypted:'
		tr 0-9a-f g-v
		;;
	decrypt) exit "$(stub_value decrypt-status 0)" ;;
esac
STUB
}

run_in_host() {
	env "PATH=$host_bin:$PATH" "AEGIS_TRAEFIK_TEST_ROOT=$host_root" "$@"
}

run_step() {
	(CDPATH='' cd -- "$traefik_module" && run_in_host sh "./$1" </dev/null)
}

aegis_route() {
	run_in_host "$host_root/usr/local/bin/aegis-route" "$@"
}

pick_free_port() {
	python3 -I -c 'import fcntl, os, select, socket, sys
with socket.socket() as reservation:
    reservation.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    reservation.bind(("127.0.0.1", 0))
    test_shell = os.pidfd_open(int(sys.argv[1]))
    watched = fcntl.fcntl(test_shell, fcntl.F_DUPFD, 3)
    os.close(test_shell)
    held = fcntl.fcntl(reservation.fileno(), fcntl.F_DUPFD, 3)
    devnull = os.open(os.devnull, os.O_RDWR)
    keep = {0, 1, 2, devnull, watched, held}
    to_close = [
        fd for fd in map(int, os.listdir("/proc/self/fd")) if fd not in keep
    ]
    poller = select.poll()
    poller.register(watched, select.POLLIN)
    if os.fork() == 0:
        os.setsid()
        for fd in to_close:
            os.closerange(fd, fd + 1)
        os.dup2(devnull, 0)
        os.dup2(devnull, 2)
        os.dup2(devnull, 1)
        if devnull >= 3:
            os.close(devnull)
        poller.poll()
        os._exit(0)
    print(reservation.getsockname()[1], flush=True)' "$$"
}

snapshot_host() {
	find "$host_root" -type f -exec cksum {} + | LC_ALL=C sort
}

finish_tests() {
	[ "$failures" -eq 0 ] || {
		printf '%s test(s) failed\n' "$failures"
		exit 1
	}
}
