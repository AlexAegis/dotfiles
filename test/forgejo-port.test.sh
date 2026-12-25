#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-binary-helpers.sh
. "$(dirname -- "$0")/forgejo-binary-helpers.sh"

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

start_and_stop_server() {
	python3 -I -c 'import socket, sys
socket.create_server(("127.0.0.1", int(sys.argv[1]))).close()' "$1"
}

pick_port_and_wait_for_its_release() {
	sh -c '. "$1" && pick_free_port' sh \
		"$repo_root/test/forgejo-binary-helpers.sh" 2>&1
}

picked_port=$(pick_free_port) || exit 1
expect_status 1 'a program that asks for any free port gets no picked port' \
	ask_for_any_free_port "$picked_port"
expect 'the picked port is in use for that program' output_has \
	'Address already in use'
expect_status 0 'a server starts on the picked port' \
	start_and_stop_server "$picked_port"
expect_status 0 'a server starts on the picked port again' \
	start_and_stop_server "$picked_port"

released_port=$(pick_port_and_wait_for_its_release) || exit 1
expect 'the reservation of a port ends with its test' test "$released_port" -gt 0

finish_tests
