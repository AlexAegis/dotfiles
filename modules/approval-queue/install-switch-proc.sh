# shellcheck shell=sh

: "${root:?}" "${runtime:?}" "${previous:?}" "${rollback:?}" \
	"${programs:?}" "${window_program:?}" "${service_glob:?}" "${reopen_tui:?}"

unit_active() {
	if systemctl --user is-active --quiet "$1"; then
		printf 'yes\n'
	else
		case "$?" in
			3 | 4) printf 'no\n' ;;
			*) return 1 ;;
		esac
	fi
}

queue_busy() {
	[ "${quiet_busy:-no}" = yes ] || printf 'Queue busy or unavailable: %s\n' "$1" >&2
	return 1
}

stat_line_dead() {
	case "$1" in
		*') '*) state_tail=${1##*') '} ;;
		*) return 2 ;;
	esac
	case "$state_tail" in
		Z* | X* | x*) return 0 ;;
		'') return 2 ;;
		*) return 1 ;;
	esac
}

pid_stat_state() {
	proc=/proc/$1
	[ -d "$proc" ] || return 1
	stat_raw=$(tr '\n' ' ' <"$proc/stat" 2>/dev/null) || {
		[ -d "$proc" ] || return 1
		return 2
	}
	if [ -z "$stat_raw" ]; then
		[ -d "$proc" ] || return 1
		return 2
	fi
	stat_rc=0
	stat_line_dead "$stat_raw" || stat_rc=$?
	case "$stat_rc" in
		0) return 1 ;;
		1) return 0 ;;
		*) return 2 ;;
	esac
}

exe_matches_window_target() {
	exe=${1%' (deleted)'}
	case "$exe" in
		"$root/bin/$window_program" | "$previous/$window_program" | "$rollback/$window_program")
			return 0
			;;
		"$root/.install."*)
			rest=${exe#"$root/.install."}
			case "$rest" in
				*/*/*/*) return 1 ;;
				*/old/"$window_program" | */rejected/"$window_program" | */recovered/"$window_program")
					return 0
					;;
			esac
			;;
	esac
	return 1
}

exe_matches_managed_tree() {
	exe=${1%' (deleted)'}
	case "$exe" in
		"$root/bin/"* | "$previous/"* | "$rollback/"* | "$root/.install."*)
			for name in $programs; do
				if [ "${exe##*/}" = "$name" ]; then
					return 0
				fi
			done
			;;
	esac
	return 1
}

pid_matches_window() {
	[ "$1" != "$$" ] || return 1
	exe=$(readlink "/proc/$1/exe" 2>/dev/null) || return 1
	exe_matches_window_target "$exe" || return 1
	pid_stat_state "$1" || return 1
	kill -0 "$1" 2>/dev/null
}

find_verified_windows() {
	[ -d /proc/self ] || return 1
	uid=$(id -u) || return 1
	pids=$(ps -u "$uid" -o pid=) || return 1
	for pid in $pids; do
		if pid_matches_window "$pid"; then
			printf '%s\n' "$pid"
		fi
	done
}

signal_and_wait_windows() {
	signal=$1
	max_attempts=$2
	target_pids=$3
	for pid in $target_pids; do
		if pid_matches_window "$pid"; then
			kill "-$signal" "$pid" 2>/dev/null || :
		fi
	done
	attempt=0
	while [ "$attempt" -lt "$max_attempts" ]; do
		still_running=no
		for pid in $target_pids; do
			if pid_matches_window "$pid"; then
				still_running=yes
				break
			fi
		done
		[ "$still_running" = no ] && return 0
		sleep 0.1
		attempt=$((attempt + 1))
	done
	return 1
}

stop_windows() {
	[ -n "$1" ] || return 0
	signal_and_wait_windows TERM 30 "$1" || signal_and_wait_windows KILL 20 "$1" || :
}

check_idle() {
	for dir in "$runtime/lists" "$runtime/entries"; do
		[ -d "$dir" ] || continue
		[ -r "$dir" ] && [ -x "$dir" ] || return 1
		for file in "$dir"/*; do
			[ -f "$file" ] || continue
			flock -n -s 8 8<"$file" || {
				queue_busy "$file"
				return 1
			}
		done
	done
	units=$(systemctl --user list-units --plain --no-legend --no-pager \
		--state=active,activating,reloading,deactivating "$service_glob") || return 1
	jobs=$(systemctl --user list-jobs --no-legend --no-pager "$service_glob") || return 1
	[ -z "$units$jobs" ] || queue_busy "$units$jobs"
}

check_processes() {
	[ -d /proc/self ] || return 1
	uid=$(id -u) || return 1
	pids=$(ps -u "$uid" -o pid=) || return 1
	nl='
'
	for pid in $pids; do
		[ "$pid" = "$$" ] && continue
		proc=/proc/$pid
		if exe=$(readlink "$proc/exe" 2>/dev/null); then
			if exe_matches_managed_tree "$exe"; then
				state_rc=0
				pid_stat_state "$pid" || state_rc=$?
				[ "$state_rc" = 1 ] && continue
				queue_busy "$exe ($proc)"
				return 1
			fi
			continue
		fi
		state_rc=0
		pid_stat_state "$pid" || state_rc=$?
		if [ "$state_rc" = 1 ]; then
			continue
		elif [ "$state_rc" -ne 0 ]; then
			queue_busy "$proc"
			return 1
		fi
		[ -d "$proc" ] || continue
		[ -r "$proc/cmdline" ] || {
			[ -d "$proc" ] || continue
			queue_busy "$proc"
			return 1
		}
		cmdline=$(tr '\0' '\n' <"$proc/cmdline" 2>/dev/null) || {
			[ -d "$proc" ] || continue
			queue_busy "$proc"
			return 1
		}
		arg0=${cmdline%%"$nl"*}
		if [ -z "$arg0" ]; then
			state_rc=0
			pid_stat_state "$pid" || state_rc=$?
			[ "$state_rc" = 1 ] && continue
			queue_busy "$proc"
			return 1
		fi
		for name in $programs; do
			if [ "${arg0##*/}" = "$name" ]; then
				queue_busy "$arg0 ($proc)"
				return 1
			fi
		done
	done
}

wait_idle() {
	attempt=0
	while [ "$attempt" -lt 20 ]; do
		if quiet_busy=yes check_idle && quiet_busy=yes check_processes; then
			return 0
		fi
		sleep 0.1
		attempt=$((attempt + 1))
	done
	check_idle && check_processes
}

reopen_windows() {
	[ "$reopen_tui" = yes ] || return 0
	[ -x "$root/bin/$window_program" ] || {
		printf 'Warning: cannot reopen %s: binary missing\n' "$window_program" >&2
		return 0
	}
	if ! graphical=$(unit_active graphical-session.target); then
		printf 'Warning: cannot reopen %s: graphical session status unavailable\n' "$window_program" >&2
		return 0
	fi
	if [ "$graphical" != yes ]; then
		printf 'Warning: cannot reopen %s: no active graphical session; start it manually\n' "$window_program" >&2
		return 0
	fi
	if existing=$(find_verified_windows); then
		[ -z "$existing" ] || return 0
	else
		printf 'Warning: cannot reopen %s: failed to inspect running windows\n' "$window_program" >&2
		return 0
	fi
	if ! command -v systemd-run >/dev/null 2>&1 || ! command -v ghostty >/dev/null 2>&1; then
		printf 'Warning: cannot reopen %s: systemd-run or ghostty not found\n' "$window_program" >&2
		return 0
	fi
	if ! systemd-run --user --collect --quiet --property=Type=exec \
		--description='Command center of the coding agent sessions' \
		ghostty --class=io.github.alexaegis.aegis_command_center \
		--title=aegis_command_center -e "$root/bin/$window_program" 9>&-; then
		printf 'Warning: failed to reopen %s; start it manually\n' "$window_program" >&2
	fi
	return 0
}
