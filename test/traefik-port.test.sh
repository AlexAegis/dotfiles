#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=traefik-helpers.sh
. "$(dirname -- "$0")/traefik-helpers.sh"

holder_pid=
trap 'trap "" HUP INT TERM; stop_process "$holder_pid"; rm -rf -- "${scratch:?}"' EXIT

ask_for_any_free_port() {
	python3 -I -c 'import socket, struct, sys
IP_LOCAL_PORT_RANGE = 51
only_port = int(sys.argv[1])
with socket.socket() as asking:
    asking.setsockopt(
        socket.IPPROTO_IP,
        IP_LOCAL_PORT_RANGE,
        struct.pack("I", only_port << 16 | only_port),
    )
    asking.bind(("127.0.0.1", 0))' "$1"
}

connect_to_port() {
	python3 -I -c 'import socket, sys
socket.create_connection(("127.0.0.1", int(sys.argv[1]))).close()' "$1"
}

start_and_stop_server() {
	python3 -I -c 'import socket, sys
socket.create_server(("127.0.0.1", int(sys.argv[1]))).close()' "$1"
}

pick_with_combined_output() {
	# shellcheck disable=SC2016 # the child shell expands them
	timeout -k 1 5 sh -c \
		'. "$0" && out=$(pick_free_port 2>&1) && test "$out" -gt 0' \
		"$repo_root/test/traefik-helpers.sh"
}

pick_with_open_fifo() {
	fifo=$scratch/pick-fifo
	rm -f -- "$fifo"
	mkfifo "$fifo" || return 1
	# shellcheck disable=SC2016 # the child shell expands them
	timeout -k 1 5 sh -c '
		. "$0"
		cat "$1" >/dev/null &
		reader=$!
		exec 8>"$1"
		picked=$(pick_free_port) || exit 1
		test "$picked" -gt 0 || exit 1
		exec 8>&-
		wait "$reader"
	' "$repo_root/test/traefik-helpers.sh" "$fifo"
}

pick_with_open_fifo_above_soft_limit() {
	fifo=$scratch/pick-limit-fifo
	rm -f -- "$fifo"
	mkfifo "$fifo" || return 1
	timeout -k 1 5 python3 -I - "$repo_root/test/traefik-helpers.sh" "$fifo" <<'EOF'
import os, subprocess, sys

helper, fifo = sys.argv[1], sys.argv[2]
reader = subprocess.Popen(["cat", fifo], stdout=subprocess.DEVNULL)
try:
    raw = os.open(fifo, os.O_WRONLY)
    os.dup2(raw, 9)
    if raw != 9:
        os.close(raw)
    os.set_inheritable(9, True)
    shell = subprocess.Popen(
        [
            "sh",
            "-c",
            '. "$0" && p=$(ulimit -n 9 && pick_free_port) && test "$p" -gt 0 && exec 9>&- && cat >/dev/null',
            helper,
        ],
        pass_fds=(9,),
        stdin=subprocess.PIPE,
    )
    os.close(9)
    try:
        reader.wait(timeout=3)
    finally:
        shell.stdin.close()
        shell.wait(timeout=3)
    if shell.returncode != 0 or reader.returncode != 0:
        sys.exit(1)
finally:
    if reader.poll() is None:
        reader.kill()
        reader.wait()
EOF
}

pick_with_high_fds() {
	timeout -k 1 15 python3 -I - "$repo_root/test/traefik-helpers.sh" <<'EOF'
import ctypes, errno, os, resource, socket, struct, subprocess, sys

helper = sys.argv[1]
libc = ctypes.CDLL(None, use_errno=True)
if libc.prctl(36, 1, 0, 0, 0) != 0:
    raise OSError(ctypes.get_errno(), "prctl(PR_SET_CHILD_SUBREAPER)")
soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
if soft < 1100:
    resource.setrlimit(resource.RLIMIT_NOFILE, (1100, hard))
null_fd = os.open(os.devnull, os.O_RDONLY)
fds = list(range(3, 1031))
try:
    for fd in fds:
        if fd != null_fd:
            os.dup2(null_fd, fd)
        os.set_inheritable(fd, True)
    if null_fd not in fds:
        os.close(null_fd)
    shell = subprocess.Popen(
        [
            "sh",
            "-c",
            '. "$0" && p=$(pick_free_port) && printf "%s\n" "$p" && exec 1>&- && cat >/dev/null',
            helper,
        ],
        pass_fds=fds,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
finally:
    for fd in fds:
        try:
            os.close(fd)
        except OSError:
            pass
failed = False
try:
    port_text = shell.stdout.readline().strip()
    if not port_text:
        sys.stderr.write(shell.stderr.read())
        failed = True
    else:
        only_port = int(port_text)
        with socket.socket() as asking:
            asking.setsockopt(
                socket.IPPROTO_IP,
                51,
                struct.pack("I", only_port << 16 | only_port),
            )
            try:
                asking.bind(("127.0.0.1", 0))
            except OSError as exc:
                if exc.errno != errno.EADDRINUSE:
                    raise
            else:
                sys.stderr.write(f"port {only_port} was not reserved\n")
                failed = True
finally:
    shell.stdin.close()
    try:
        shell.wait(timeout=10)
    except subprocess.TimeoutExpired:
        shell.kill()
        shell.wait()
if shell.returncode != 0:
    sys.stderr.write(shell.stderr.read())
    failed = True
reaped = 0
while True:
    try:
        _, status = os.waitpid(-1, 0)
    except ChildProcessError:
        break
    reaped += 1
    exit_code = os.waitstatus_to_exitcode(status)
    if exit_code != 0:
        sys.stderr.write(f"reservation child exited with {exit_code}\n")
        failed = True
if reaped == 0:
    sys.stderr.write("no reservation child reaped\n")
    failed = True
if failed:
    sys.exit(1)
EOF
}

pick_without_wide_closerange() {
	real_python=$(command -v python3) || return 1
	guarded_bin=$scratch/guarded-bin
	guarded_marker=$scratch/guarded-python-called
	rm -f -- "$guarded_marker"
	mkdir -p "$guarded_bin" || return 1
	cat >"$guarded_bin/python3" <<EOF || return 1
#!/bin/sh
if [ "\$1" = -I ] && [ "\$2" = -c ]; then
	: >"$guarded_marker"
	code=\$3
	shift 3
	exec "$real_python" -I -c 'import os, sys
real_closerange = os.closerange
def guarded(low, high):
    if high - low > 1024:
        raise RuntimeError(f"closerange span too wide: {low}..{high}")
    real_closerange(low, high)
os.closerange = guarded
code = sys.argv[1]
sys.argv = ["-c", *sys.argv[2:]]
exec(code, {"__name__": "__main__"})' "\$code" "\$@"
fi
printf 'unexpected python3 invocation: %s\n' "\$*" >&2
exit 1
EOF
	chmod +x "$guarded_bin/python3" || return 1
	timeout -k 1 15 "$real_python" -I - \
		"$repo_root/test/traefik-helpers.sh" "$guarded_bin:$PATH" \
		"$guarded_marker" <<'EOF'
import ctypes, errno, os, socket, struct, subprocess, sys

helper, guarded_path, marker = sys.argv[1], sys.argv[2], sys.argv[3]
libc = ctypes.CDLL(None, use_errno=True)
if libc.prctl(36, 1, 0, 0, 0) != 0:
    raise OSError(ctypes.get_errno(), "prctl(PR_SET_CHILD_SUBREAPER)")
env = os.environ.copy()
env["PATH"] = guarded_path
shell = subprocess.Popen(
    [
        "sh",
        "-c",
        '. "$0" && p=$(pick_free_port) && printf "%s\n" "$p" && exec 1>&- && cat >/dev/null',
        helper,
    ],
    env=env,
    stdin=subprocess.PIPE,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
)
failed = False
try:
    port_text = shell.stdout.readline().strip()
    if not port_text:
        sys.stderr.write(shell.stderr.read())
        failed = True
    else:
        only_port = int(port_text)
        with socket.socket() as asking:
            asking.setsockopt(
                socket.IPPROTO_IP,
                51,
                struct.pack("I", only_port << 16 | only_port),
            )
            try:
                asking.bind(("127.0.0.1", 0))
            except OSError as exc:
                if exc.errno != errno.EADDRINUSE:
                    raise
            else:
                sys.stderr.write(f"port {only_port} was not reserved\n")
                failed = True
finally:
    shell.stdin.close()
    try:
        shell.wait(timeout=10)
    except subprocess.TimeoutExpired:
        shell.kill()
        shell.wait()
if shell.returncode != 0:
    sys.stderr.write(shell.stderr.read())
    failed = True
if not os.path.exists(marker):
    sys.stderr.write("guarded python3 wrapper was not called\n")
    failed = True
reaped = 0
while True:
    try:
        _, status = os.waitpid(-1, 0)
    except ChildProcessError:
        break
    reaped += 1
    exit_code = os.waitstatus_to_exitcode(status)
    if exit_code != 0:
        sys.stderr.write(f"reservation child exited with {exit_code}\n")
        failed = True
if reaped == 0:
    sys.stderr.write("no reservation child reaped\n")
    failed = True
if failed:
    sys.exit(1)
EOF
}

pick_with_fd_limit() {
	limit_status=0
	limit_port=$(sh -c '. "$0" && (ulimit -n 6 && pick_free_port)' \
		"$repo_root/test/traefik-helpers.sh") || limit_status=$?
	[ "$limit_status" -ne 0 ] && [ -z "$limit_port" ]
}

test_release_on_exit() {
	ready_fifo=$scratch/ready-fifo
	release_fifo=$scratch/release-fifo
	stderr_file=$scratch/holder-stderr
	rm -f -- "$ready_fifo" "$release_fifo" "$stderr_file"
	mkfifo "$ready_fifo" "$release_fifo" || exit 1
	# shellcheck disable=SC2016 # the child shell expands them
	timeout -k 1 30 sh -c '
		. "$0"
		picked=$(pick_free_port) || exit 1
		printf "%s\n" "$picked"
		exec 1>&-
		cat "$1" >/dev/null
	' "$repo_root/test/traefik-helpers.sh" "$release_fifo" \
		>"$ready_fifo" 2>"$stderr_file" &
	holder_pid=$!
	released_port=
	# shellcheck disable=SC2016 # the child shell expands them
	released_port=$(timeout -k 1 10 sh -c \
		'IFS= read -r line <"$1" && printf "%s\n" "$line"' \
		sh "$ready_fifo") || true
	if [ -z "$released_port" ] || [ "$released_port" -le 0 ] 2>/dev/null; then
		stop_process "$holder_pid"
		holder_pid=
		fail 'a separate test prints a picked port'
		sed 's/^/    /' "$stderr_file"
		return
	fi
	expect_status 1 'the port stays reserved while the other test runs' \
		ask_for_any_free_port "$released_port"
	# shellcheck disable=SC2016 # the child shell expands them
	if ! timeout -k 1 10 sh -c ': >"$1"' sh "$release_fifo"; then
		stop_process "$holder_pid"
		holder_pid=
		fail 'the other test receives the release signal'
		sed 's/^/    /' "$stderr_file"
		return
	fi
	holder_status=0
	wait "$holder_pid" || holder_status=$?
	holder_pid=
	if [ "$holder_status" -eq 0 ] && [ ! -s "$stderr_file" ]; then
		pass 'the other test exits cleanly'
	else
		fail "the other test exits cleanly (status $holder_status)"
		sed 's/^/    /' "$stderr_file"
	fi
	release_deadline=$(($(date +%s) + 10))
	until ask_for_any_free_port "$released_port" >"$command_output" 2>&1; do
		if [ "$(date +%s)" -ge "$release_deadline" ]; then
			fail 'the reservation of a port ends with its test'
			sed 's/^/    /' "$command_output"
			return
		fi
		sleep 0.05
	done
	pass 'the reservation of a port ends with its test'
}

picked_port=$(pick_free_port) || exit 1
expect_status 1 'a program that asks for any free port gets no picked port' \
	ask_for_any_free_port "$picked_port"
expect 'the picked port is in use for that program' output_has \
	'Address already in use'
expect_status 1 'nothing listens on the picked port before a server starts' \
	connect_to_port "$picked_port"
expect 'the connection to the picked port is refused' output_has \
	'Connection refused'
expect_status 0 'a server starts on the picked port' \
	start_and_stop_server "$picked_port"
expect_status 0 'a server starts on the picked port again' \
	start_and_stop_server "$picked_port"

closed_stdin_port=$(pick_free_port <&-) || exit 1
expect_status 1 'a port picked with closed stdin stays reserved' \
	ask_for_any_free_port "$closed_stdin_port"
closed_streams_port=$(pick_free_port <&- 2>&-) || exit 1
expect_status 1 'a port picked with closed stdin and stderr stays reserved' \
	ask_for_any_free_port "$closed_streams_port"

expect_status 0 'pick_free_port does not block when stderr is captured' \
	pick_with_combined_output
expect_status 0 'pick_free_port closes inherited file descriptors' \
	pick_with_open_fifo
expect_status 0 'pick_free_port closes descriptors above the soft fd limit' \
	pick_with_open_fifo_above_soft_limit
hard_limit=$(ulimit -Hn)
if [ "$hard_limit" = unlimited ] || [ "$hard_limit" -ge 1100 ]; then
	expect_status 0 \
		'pick_free_port reserves a port with more than 1024 open fds' \
		pick_with_high_fds
else
	printf 'skipped: hard fd limit %s is below 1100\n' "$hard_limit"
fi
expect_status 0 'pick_free_port does not scan wide fd ranges' \
	pick_without_wide_closerange
expect_status 0 'pick_free_port fails with no port under a low fd limit' \
	pick_with_fd_limit

test_release_on_exit
finish_tests
