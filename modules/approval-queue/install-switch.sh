#!/bin/sh
# shellcheck source-path=SCRIPTDIR

set -eu

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
case "${XDG_DATA_HOME:-}" in
	/*) data_home=$XDG_DATA_HOME ;;
	*)
		case "${HOME:-}" in
			/*) data_home=$HOME/.local/share ;;
			*)
				printf '%s\n' 'XDG_DATA_HOME and HOME are not absolute paths' >&2
				exit 1
				;;
		esac
		;;
esac
case "${XDG_RUNTIME_DIR:-}" in
	/*) runtime=$XDG_RUNTIME_DIR/approval-queue ;;
	*)
		printf '%s\n' 'XDG_RUNTIME_DIR must be an absolute path' >&2
		exit 1
		;;
esac
case "${XDG_CACHE_HOME:-}" in
	/*) cache_home=$XDG_CACHE_HOME ;;
	*)
		case "${HOME:-}" in
			/*) cache_home=$HOME/.cache ;;
			*)
				printf '%s\n' 'XDG_CACHE_HOME and HOME are not absolute paths' >&2
				exit 1
				;;
		esac
		;;
esac
mkdir -p "$data_home/approval-queue"
root=$(realpath -e "$data_home/approval-queue")
case "${XDG_BIN_HOME:-}" in
	/*) launcher=$XDG_BIN_HOME/aegis_command_center ;;
	*)
		case "${HOME:-}" in
			/*) launcher=$HOME/.local/bin/aegis_command_center ;;
			*) launcher='' ;;
		esac
		;;
esac
socket=approval-queue.socket
notifier=approval-queue-notify.service
service_glob='approval-queue@*.service'
previous=$root/bin.previous
rollback=$root/bin.rollback
programs='aegis_command_center approval-queue-notify approval-queue-serve'
window_program=aegis_command_center
recovered_reopen=no
reopen_window=no
switching_marker_prefix=v2
launch_lock_held=no

# shellcheck source=install-switch-proc.sh
. "$script_dir/install-switch-proc.sh"
# shellcheck source=install-switch-units.sh
. "$script_dir/install-switch-units.sh"
# shellcheck source=install-switch-legacy.sh
. "$script_dir/install-switch-legacy.sh"
# shellcheck source=install-switch-recovery.sh
. "$script_dir/install-switch-recovery.sh"

abort_before_launch_lock() {
	if restore_prior_units "$socket_active" "$notifier_active"; then
		if rm -f "$root/switching"; then
			reopen_window_if_needed --desktop
		fi
	fi
	return 1
}

switch_queue() {
	if [ ! -d "$root/bin" ] && { [ -e "$root/bin" ] || [ -L "$root/bin" ]; }; then
		printf 'Unexpected non-directory queue bin path: %s\n' "$root/bin" >&2
		finish_recovered_reopen
		return 1
	fi
	if ! socket_active=$(unit_active "$socket") ||
		! notifier_active=$(unit_active "$notifier"); then
		finish_recovered_reopen
		return 1
	fi
	if [ -d "$root/bin" ]; then
		switching_marker_prefix=v2
	else
		switching_marker_prefix=v2-first
	fi
	reopen_window=$recovered_reopen
	if ! write_v2_switching; then
		finish_recovered_reopen
		return 1
	fi
	if ! systemctl --user stop "$notifier" "$socket" || ! stop_prompt_services; then
		abort_before_launch_lock
		return 1
	fi
	if ! window_pids=$(find_verified_windows); then
		abort_before_launch_lock
		return 1
	fi
	if [ -n "$window_pids" ]; then
		reopen_window=yes
		if ! write_v2_switching; then
			reopen_window=$recovered_reopen
			abort_before_launch_lock
			return 1
		fi
		stop_windows "$window_pids"
	fi
	if ! acquire_launch_lock; then
		abort_before_launch_lock
		return 1
	fi
	if [ -d "$root/bin" ] && ! mv -T "$root/bin" "$previous"; then
		complete_v2_restored
		return 1
	fi
	if ! wait_idle; then
		if [ -d "$previous" ]; then
			mv -T "$previous" "$root/bin" || {
				release_launch_lock
				return 1
			}
		fi
		complete_v2_restored
		return 1
	fi
	if ! mv -T "$stage/bin" "$root/bin"; then
		if [ -d "$previous" ]; then
			mv -T "$previous" "$root/bin" || {
				release_launch_lock
				return 1
			}
		fi
		complete_v2_restored
		return 1
	fi
	if ! start_and_verify_published; then
		if [ -d "$previous" ]; then
			rollback_v2_row3_locked
		else
			rollback_first_install_published
		fi
		return 1
	fi
	if ! rm -f "$root/switching"; then
		release_launch_lock
		return 1
	fi
	backup_status=0
	if [ -d "$previous" ]; then
		if ! check_processes_in_dir "$previous" || ! mv -T "$previous" "$stage/old"; then
			backup_status=1
		fi
	fi
	release_launch_lock
	reopen_window_if_needed --native
	return "$backup_status"
}

stage_native_set() {
	for name in $programs; do
		if [ ! -f "$stage/bin/$name" ] || [ ! -x "$stage/bin/$name" ]; then
			return 1
		fi
	done
	mkdir -p "$stage/bin/native" || return 1
	mv -T "$stage/bin/$window_program" "$stage/bin/native/$window_program" || return 1
	[ -f "$stage/bin/native/$window_program" ] && [ -x "$stage/bin/native/$window_program" ] || return 1
	[ ! -e "$stage/bin/$window_program" ] && [ ! -L "$stage/bin/$window_program" ]
}

install_queue() {
	stage=$(mktemp -d "$root/.install.XXXXXXXX")
	trap 'trap "" HUP INT TERM; release_launch_lock; rm -rf -- "${stage:?}"' EXIT
	trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM
	systemctl --user daemon-reload
	recover_queue
	if ! PATH="$stage/bin:$PATH" cargo install --locked --path ./approval-queue \
		--target-dir "$cache_home/approval-queue/target" --root "$stage"; then
		finish_recovered_reopen
		return 1
	fi
	if ! stage_native_set; then
		finish_recovered_reopen
		return 1
	fi
	if ! systemctl --user enable "$socket" "$notifier"; then
		finish_recovered_reopen
		return 1
	fi
	switch_queue
}

exec 9>"$root/install.lock"
flock -n 9 || {
	printf '%s\n' 'Another queue installation is running' >&2
	exit 1
}
install_queue
