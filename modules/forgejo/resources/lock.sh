# shellcheck shell=sh

: "${aegis_forgejo_lock_file:?}" "${aegis_forgejo_lock_wait_seconds:?}"

aegis_forgejo_passed_lock_fd() {
	[ "${LISTEN_PID:-}" = "$$" ] || return 1
	case ${LISTEN_FDS:-} in
		'' | 0 | *[!0-9]*) return 1 ;;
	esac
	if [ -z "${LISTEN_FDNAMES:-}" ]; then
		[ "$LISTEN_FDS" -eq 1 ] || return 1
		printf '3\n'
		return 0
	fi
	fd_index=0
	fd_names=$LISTEN_FDNAMES:
	while [ -n "$fd_names" ] && [ "$fd_index" -lt "$LISTEN_FDS" ]; do
		fd_name=${fd_names%%:*}
		fd_names=${fd_names#*:}
		case $fd_name in
			aegis-forgejo-lock | aegis-forgejo.lock)
				printf '%s\n' "$((3 + fd_index))"
				return 0
				;;
		esac
		fd_index=$((fd_index + 1))
	done
	return 1
}

aegis_forgejo_open_lock_fd() {
	if aegis_forgejo_lock_fd=$(aegis_forgejo_passed_lock_fd); then
		return 0
	fi
	if [ ! -e "$aegis_forgejo_lock_file" ]; then
		(umask 077 && : >>"$aegis_forgejo_lock_file") 2>/dev/null || {
			aegis_forgejo_error "cannot create lock $aegis_forgejo_lock_file"
			return 1
		}
	fi
	[ -r "$aegis_forgejo_lock_file" ] || {
		aegis_forgejo_error "cannot open lock $aegis_forgejo_lock_file"
		return 1
	}
	exec 9<"$aegis_forgejo_lock_file"
	aegis_forgejo_lock_fd=9
}

aegis_forgejo_acquire_lock() {
	lock_wait=$1
	lock_timeout=$2
	aegis_forgejo_open_lock_fd || return 1
	flock_status=0
	if [ "$lock_wait" -eq 1 ]; then
		flock -E 75 -w "$lock_timeout" "$aegis_forgejo_lock_fd" ||
			flock_status=$?
		case $flock_status in
			0) return 0 ;;
			75)
				aegis_forgejo_error \
					"lock wait timed out after ${lock_timeout}s: $aegis_forgejo_lock_file"
				return 1
				;;
		esac
	else
		flock -E 75 -n "$aegis_forgejo_lock_fd" || flock_status=$?
		case $flock_status in
			0) return 0 ;;
			75)
				aegis_forgejo_error "lock busy: $aegis_forgejo_lock_file"
				return 1
				;;
		esac
	fi
	aegis_forgejo_error \
		"cannot lock $aegis_forgejo_lock_file (flock exit $flock_status)"
	return 1
}

aegis_forgejo_take_lock() {
	aegis_forgejo_acquire_lock 0 0
}

aegis_forgejo_wait_lock() {
	aegis_forgejo_acquire_lock 1 "$aegis_forgejo_lock_wait_seconds"
}
