#!/usr/bin/env python3
"""Lead every host to one local port and hold each upload after 1 MiB."""

import contextlib
import socket
import sys
import threading
import time

HOLD_AFTER_BYTES = 1024 * 1024


def relay(source, target, hold_seconds):
    passed_bytes = 0
    with contextlib.suppress(OSError):
        while chunk := source.recv(65536):
            target.sendall(chunk)
            passed_bytes += len(chunk)
            if hold_seconds and passed_bytes >= HOLD_AFTER_BYTES:
                time.sleep(hold_seconds)
                hold_seconds = 0
    with contextlib.suppress(OSError):
        target.shutdown(socket.SHUT_WR)


def read_request(client):
    request = b""
    while not request.endswith(b"\r\n\r\n"):
        chunk = client.recv(1)
        if not chunk:
            return b""
        request += chunk
    return request


def serve_client(client, target_port, hold_seconds):
    with client:
        if not read_request(client).startswith(b"CONNECT "):
            return
        with socket.create_connection(("127.0.0.1", target_port)) as target:
            client.sendall(b"HTTP/1.1 200 Connection established\r\n\r\n")
            answers = threading.Thread(target=relay, args=(target, client, 0))
            answers.start()
            relay(client, target, hold_seconds)
            answers.join()


def main():
    listen_port, target_port, hold_seconds = map(int, sys.argv[1:4])
    with socket.create_server(("127.0.0.1", listen_port)) as listener:
        while True:
            client, _ = listener.accept()
            threading.Thread(
                target=serve_client,
                args=(client, target_port, hold_seconds),
                daemon=True,
            ).start()


main()
