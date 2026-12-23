#!/usr/bin/env python3
"""Count the watchdog messages of a command that systemd would start."""

import os
import signal
import socket
import sys
import time

socket_path, seconds, *command = sys.argv[1:]
try:
    listener = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
except PermissionError:
    sys.exit(77)
listener.bind(socket_path)
listener.settimeout(0.1)
environment = dict(os.environ, NOTIFY_SOCKET=socket_path, WATCHDOG_USEC="1000000")
discard_output = (os.POSIX_SPAWN_OPEN, 1, os.devnull, os.O_WRONLY, 0)
process_id = os.posix_spawnp(
    command[0], command, environment, file_actions=[discard_output]
)
count = 0
end = time.monotonic() + float(seconds)
while time.monotonic() < end:
    try:
        count += listener.recv(4096) == b"WATCHDOG=1"
    except TimeoutError:
        pass
os.kill(process_id, signal.SIGTERM)
os.waitpid(process_id, 0)
print(count)
