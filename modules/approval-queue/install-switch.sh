#!/bin/sh

set -eu

mkdir -p "${XDG_DATA_HOME:?}/approval-queue"
root=$(realpath -e "$XDG_DATA_HOME/approval-queue")
runtime="${XDG_RUNTIME_DIR:?}/approval-queue"
socket=approval-queue.socket
notifier=approval-queue-notify.service
previous=$root/bin.previous
rollback=$root/bin.rollback
programs='aegis_command_center approval-queue-notify approval-queue-serve'

queue_busy() {
	printf 'Queue busy or unavailable: %s\n' "$1" >&2
	return 1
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
		--state=active,activating,reloading,deactivating 'approval-queue@*.service') || return 1
	jobs=$(systemctl --user list-jobs --no-legend --no-pager 'approval-queue@*.service') || return 1
	[ -z "$units$jobs" ] || queue_busy "$units$jobs"
}

check_processes() {
	[ -d /proc/self ] || return 1
	uid=$(id -u) || return 1
	pids=$(ps -u "$uid" -o pid=) || return 1
	for pid in $pids; do
		proc=/proc/$pid
		if exe=$(readlink "$proc/exe" 2>/dev/null); then
			exe=${exe%' (deleted)'}
			case "$exe" in
				"$root/bin/"* | "$previous/"* | "$rollback/"*)
					for name in $programs; do
						if [ "${exe##*/}" = "$name" ]; then
							queue_busy "$exe ($proc)"
							return 1
						fi
					done
					;;
			esac
			continue
		fi
		[ ! -d "$proc" ] && continue
		[ -r "$proc/cmdline" ] || {
			[ ! -d "$proc" ] && continue
			return 1
		}
		cmdline=$(tr '\0' '\n' <"$proc/cmdline" 2>/dev/null) || {
			[ ! -d "$proc" ] && continue
			return 1
		}
		arg0=$(printf '%s\n' "$cmdline" | sed -n '1p')
		if [ -z "$arg0" ]; then
			case "$(sed 's/.*) //' "$proc/stat" 2>/dev/null)" in
				Z*) continue ;;
			esac
			[ ! -d "$proc" ] && continue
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

unit_active() {
	if systemctl --user is-active --quiet "$1"; then
		printf 'yes\n'
	else
		[ "$?" = 3 ] || return 1
		printf 'no\n'
	fi
}

start_queue() {
	systemctl --user start "$socket" || return 1
	graphical=$(unit_active graphical-session.target) || return 1
	if [ "$graphical" = yes ]; then
		systemctl --user start "$notifier" || return 1
	fi
}

resume_units() {
	if [ "$socket_active" = yes ]; then systemctl --user start "$socket" || return 1; fi
	if [ "$notifier_active" = yes ]; then systemctl --user start "$notifier" || return 1; fi
}

resume_queue() {
	resume_units || return 1
	rm -f "$root/switching"
}

recover_queue() {
	if [ -d "$rollback" ]; then
		[ ! -e "$root/bin" ] || return 1
		mv -T "$rollback" "$root/bin" || return 1
	elif [ -d "$previous" ] && [ ! -e "$root/bin" ]; then
		mv -T "$previous" "$root/bin" || return 1
	elif [ ! -e "$root/switching" ] && [ ! -d "$previous" ]; then
		return 0
	fi
	if [ -d "$root/bin" ]; then
		if [ -s "$root/switching" ]; then
			read -r socket_active notifier_active <"$root/switching" || return 1
			case "$socket_active:$notifier_active" in
				yes:yes | yes:no | no:yes | no:no) resume_units || return 1 ;;
				*) return 1 ;;
			esac
		else
			start_queue || return 1
		fi
	fi
	if [ -d "$previous" ]; then
		mv -T "$previous" "$stage/recovered" || return 1
	fi
	rm -f "$root/switching" || return 1
}

rollback_queue() {
	if [ -d "$root/bin" ]; then
		check_idle || return 1
		systemctl --user stop "$notifier" "$socket" || return 1
		mv -T "$root/bin" "$rollback" || return 1
		if ! check_idle || ! check_processes; then
			mv -T "$rollback" "$root/bin" || return 1
			start_queue || return 1
			return 1
		fi
		mv -T "$rollback" "$stage/rejected" || return 1
	fi
	if [ -d "$previous" ]; then mv -T "$previous" "$root/bin" || return 1; fi
	resume_queue
}

switch_queue() {
	socket_active=$(unit_active "$socket") || return 1
	notifier_active=$(unit_active "$notifier") || return 1
	check_idle || return 1
	printf '%s %s\n' "$socket_active" "$notifier_active" >"$stage/switching" || return 1
	mv -T "$stage/switching" "$root/switching" || return 1
	if ! systemctl --user stop "$notifier" "$socket"; then
		resume_queue
		return 1
	fi
	if [ -d "$root/bin" ] && ! mv -T "$root/bin" "$previous"; then
		resume_queue
		return 1
	fi
	if ! check_idle || ! check_processes || ! mv -T "$stage/bin" "$root/bin" || ! start_queue; then
		rollback_queue
		return 1
	fi
	rm -f "$root/switching" || return 1
	if [ -d "$previous" ]; then mv -T "$previous" "$stage/old" || return 1; fi
}

install_queue() {
	stage=$(mktemp -d "$root/.install.XXXXXXXX")
	trap 'trap "" HUP INT TERM; rm -rf -- "${stage:?}"' EXIT
	trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM
	systemctl --user daemon-reload
	recover_queue
	PATH="$stage/bin:$PATH" cargo install --locked --path ./approval-queue \
		--target-dir "${XDG_CACHE_HOME:?}/approval-queue/target" --root "$stage"
	for name in $programs; do
		[ -f "$stage/bin/$name" ] && [ -x "$stage/bin/$name" ] || return 1
	done
	systemctl --user reset-failed "$socket" 2>/dev/null || :
	systemctl --user enable "$socket" "$notifier"
	switch_queue
}

exec 9>"$root/install.lock"
flock -n 9 || {
	printf '%s\n' 'Another queue installation is running' >&2
	exit 1
}
install_queue
