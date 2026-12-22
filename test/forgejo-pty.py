#!/usr/bin/env python3
"""Run a command inside a PTY with bounded timeout and prompt responses."""

import argparse
import os
import pty
import re
import select
import signal
import sys
import termios
import time


def wait_until(pid, wait_secs):
    end = time.monotonic() + wait_secs
    while time.monotonic() < end:
        wpid, status = os.waitpid(pid, os.WNOHANG)
        if wpid == pid:
            return status
        time.sleep(0.05)
    wpid, status = os.waitpid(pid, os.WNOHANG)
    return status if wpid == pid else None


def reap_with_kill(pid):
    for sig, wait_secs in ((signal.SIGTERM, 1.5), (signal.SIGKILL, 1.5)):
        try:
            os.killpg(os.getpgid(pid), sig)
        except ProcessLookupError:
            pass
        status = wait_until(pid, wait_secs)
        if status is not None:
            return status
    _, status = os.waitpid(pid, 0)
    return status


def parse_args(argv):
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--mode", choices=("normal", "eof", "sigint"), default="normal"
    )
    parser.add_argument("--inputs", default="")
    parser.add_argument("--prompt-regex", default=":")
    parser.add_argument("--timeout", type=float, default=15.0)
    parser.add_argument("cmd", nargs=argparse.REMAINDER)
    args = parser.parse_args(argv)
    cmd = args.cmd[1:] if args.cmd and args.cmd[0] == "--" else args.cmd
    if not cmd:
        raise SystemExit("missing command")
    inputs = args.inputs.split("|") if args.inputs else []
    prompt_re = re.compile(args.prompt_regex.encode("utf-8"))
    return args.mode, inputs, prompt_re, args.timeout, cmd


def handle_prompt(pid, fd, mode, inputs, state):
    if mode == "sigint" and not state["sent_sig"]:
        os.killpg(os.getpgid(pid), signal.SIGINT)
        state["sent_sig"] = True
    elif state["idx"] < len(inputs):
        os.write(fd, (inputs[state["idx"]] + "\n").encode("utf-8"))
        state["idx"] += 1
    elif mode == "eof" and not state["sent_eof"]:
        os.write(fd, b"\x04")
        state["sent_eof"] = True


def drive_pty(pid, fd, mode, inputs, prompt_re, deadline):
    out = bytearray()
    pending = bytearray()
    state = {"idx": 0, "sent_eof": False, "sent_sig": False}
    eof_hit = False
    while time.monotonic() < deadline:
        remaining = max(0.0, min(0.1, deadline - time.monotonic()))
        ready, _, _ = select.select([fd], [], [], remaining)
        if ready:
            try:
                chunk = os.read(fd, 4096)
            except OSError:
                eof_hit = True
                break
            if not chunk:
                eof_hit = True
                break
            out.extend(chunk)
            pending.extend(chunk)
            match = prompt_re.search(pending)
            if match is not None:
                del pending[: match.end()]
                handle_prompt(pid, fd, mode, inputs, state)
        wpid, status = os.waitpid(pid, os.WNOHANG)
        if wpid == pid:
            return out, status, eof_hit
    return out, None, eof_hit


def main(argv=None):
    mode, inputs, prompt_re, timeout, cmd = parse_args(argv)
    pid, fd = pty.fork()
    if pid == 0:
        os.execvp(cmd[0], cmd)  # nosec B606 # test PTY runner
    deadline = time.monotonic() + timeout
    out, exited, eof_hit = drive_pty(pid, fd, mode, inputs, prompt_re, deadline)
    if exited is None and eof_hit:
        exited = wait_until(
            pid, max(0.2, min(2.0, deadline - time.monotonic()))
        )
    if exited is None:
        reap_with_kill(pid)
        os.close(fd)
        sys.stdout.buffer.write(out)
        sys.stderr.write(f"pty timeout after {timeout}s\n")
        sys.exit(124)
    if mode == "sigint":
        try:
            echo_on = bool(termios.tcgetattr(fd)[3] & termios.ECHO)
        except OSError:
            echo_on = False
        sys.stdout.write(f"ECHO={int(echo_on)}\n")
    os.close(fd)
    sys.stdout.buffer.write(out)
    sys.exit(os.waitstatus_to_exitcode(exited))


if __name__ == "__main__":
    main()
