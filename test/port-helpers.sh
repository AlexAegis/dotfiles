# shellcheck shell=sh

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
