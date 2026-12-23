# shellcheck shell=sh
# shellcheck disable=SC2034

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd) || exit 1
traefik_module=$repo_root/modules/traefik
test_domain=$(cat "$traefik_module/resources/domain") || exit 1
test_token=01234567-89ab-cdef-0123-456789abcdef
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
	python3 -I -c 'import socket
listener = socket.socket()
listener.bind(("127.0.0.1", 0))
print(listener.getsockname()[1])'
}

wait_for_port() {
	port_tries=100
	until [ "$port_tries" -eq 0 ]; do
		port_status=0
		curl -q --silent --noproxy '*' --output /dev/null \
			"http://127.0.0.1:$1/" || port_status=$?
		[ "$port_status" -eq 7 ] || return 0
		port_tries=$((port_tries - 1))
		sleep 0.1
	done
	return 1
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
