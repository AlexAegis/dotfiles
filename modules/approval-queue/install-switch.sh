#!/bin/sh
# shellcheck source-path=SCRIPTDIR

set -eu

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
mkdir -p "${XDG_DATA_HOME:?}/approval-queue"
root=$(realpath -e "$XDG_DATA_HOME/approval-queue")
runtime="${XDG_RUNTIME_DIR:?}/approval-queue"
socket=approval-queue.socket
notifier=approval-queue-notify.service
service_glob='approval-queue@*.service'
previous=$root/bin.previous
rollback=$root/bin.rollback
programs='aegis_command_center approval-queue-notify approval-queue-serve'
window_program=aegis_command_center
recovered_reopen_tui=no
reopen_tui=no

# shellcheck source=install-switch-proc.sh
. "$script_dir/install-switch-proc.sh"

reset_unit_failed() {
	systemctl --user reset-failed "$1" 2>/dev/null || :
}

start_queue() {
	reset_unit_failed "$socket"
	systemctl --user start "$socket" || return 1
	graphical=$(unit_active graphical-session.target) || return 1
	if [ "$graphical" = yes ]; then
		reset_unit_failed "$notifier"
		systemctl --user start "$notifier" || return 1
	fi
}

resume_units() {
	if [ "$socket_active" = yes ]; then
		reset_unit_failed "$socket"
		systemctl --user start "$socket" || return 1
	fi
	if [ "$notifier_active" = yes ]; then
		if [ "$socket_active" = no ]; then
			reset_unit_failed "$socket"
		fi
		reset_unit_failed "$notifier"
		systemctl --user start "$notifier" || return 1
		if [ "$socket_active" = no ]; then
			systemctl --user stop "$socket" || return 1
		fi
	fi
}

is_yes_no() {
	[ "$1" = yes ] || [ "$1" = no ]
}

write_switching() {
	printf '%s %s %s\n' "$socket_active" "$notifier_active" "$reopen_tui" >"$stage/switching" || return 1
	mv -T "$stage/switching" "$root/switching" || return 1
}

write_publishing_switching() {
	printf 'publishing %s %s %s\n' "$socket_active" "$notifier_active" "$reopen_tui" >"$stage/switching" || return 1
	mv -T "$stage/switching" "$root/switching" || return 1
}

write_published_switching() {
	printf 'published %s\n' "$reopen_tui" >"$stage/switching" || return 1
	mv -T "$stage/switching" "$root/switching" || return 1
}

parse_three_flags() {
	socket_active=${1%% *}
	rest=${1#"$socket_active"}
	[ -n "$rest" ] || return 1
	rest=${rest# }
	notifier_active=${rest%% *}
	tail=${rest#"$notifier_active"}
	if [ -z "$tail" ]; then
		[ "$2" = allow-two ] || return 1
		reopen_tui=no
	else
		reopen_tui=${tail# }
	fi
	is_yes_no "$socket_active" && is_yes_no "$notifier_active" && is_yes_no "$reopen_tui"
}

read_switching() {
	{
		IFS= read -r switching_line || return 1
		if IFS= read -r switching_extra || [ -n "$switching_extra" ]; then
			return 1
		fi
	} <"$root/switching"
	switching_phase=pre
	case "$switching_line" in
		'published yes' | 'published no')
			switching_phase=published
			reopen_tui=${switching_line#published }
			return 0
			;;
		' '* | *' ' | *'  '* | *'	'*) return 1 ;;
		'publishing '*)
			switching_phase=publishing
			parse_three_flags "${switching_line#publishing }" exact
			return $?
			;;
	esac
	parse_three_flags "$switching_line" allow-two
}

resume_queue() {
	resume_units || return 1
	reopen_windows
	rm -f "$root/switching"
}

keep_published_and_reopen() {
	write_published_switching || :
	reopen_windows
	reopen_tui=no
	write_published_switching || :
	return 1
}

finish_recovered_reopen() {
	if [ "$recovered_reopen_tui" = yes ]; then
		reopen_tui=yes
		reopen_windows
		rm -f "$root/switching" || :
	fi
}

recover_queue() {
	if [ ! -d "$rollback" ] && [ ! -d "$previous" ] && [ ! -e "$root/switching" ]; then
		return 0
	fi
	if [ -d "$rollback" ] && [ -e "$root/bin" ]; then
		return 1
	fi
	had_bin=no
	if [ -d "$root/bin" ]; then
		had_bin=yes
	fi
	reopen_tui=no
	switching_phase=pre
	has_switching=no
	if [ -s "$root/switching" ]; then
		read_switching || return 1
		has_switching=yes
	fi
	if [ -d "$rollback" ]; then
		if [ "$has_switching" = yes ] && [ "$switching_phase" != published ]; then
			switching_phase=published
			write_published_switching || return 1
		fi
		mv -T "$rollback" "$root/bin" || return 1
	elif [ -d "$previous" ] && [ ! -e "$root/bin" ]; then
		if [ "$switching_phase" = publishing ]; then
			switching_phase=pre
			write_switching || return 1
		fi
		mv -T "$previous" "$root/bin" || return 1
	elif [ "$switching_phase" = publishing ]; then
		if [ "$had_bin" = yes ]; then
			switching_phase=published
			write_published_switching || return 1
		else
			switching_phase=pre
			write_switching || return 1
		fi
	fi
	if [ -d "$root/bin" ]; then
		if [ "$has_switching" = yes ] && [ "$switching_phase" != published ]; then
			resume_units || return 1
		else
			start_queue || return 1
		fi
	fi
	if [ -d "$previous" ]; then
		mv -T "$previous" "$stage/recovered" || return 1
	fi
	if [ "$reopen_tui" = yes ]; then
		recovered_reopen_tui=yes
		if [ "$switching_phase" = published ]; then
			write_published_switching || return 1
		else
			write_switching || return 1
		fi
	else
		rm -f "$root/switching" || return 1
	fi
}

rollback_queue() {
	if [ -d "$root/bin" ]; then
		if ! check_idle; then
			keep_published_and_reopen
			return 1
		fi
		if ! systemctl --user stop "$notifier" "$socket"; then
			start_queue || :
			keep_published_and_reopen
			return 1
		fi
		if ! mv -T "$root/bin" "$rollback"; then
			start_queue || :
			keep_published_and_reopen
			return 1
		fi
		if ! check_idle || ! check_processes; then
			mv -T "$rollback" "$root/bin" || return 1
			start_queue || :
			keep_published_and_reopen
			return 1
		fi
		mv -T "$rollback" "$stage/rejected" || return 1
	fi
	write_switching || return 1
	if [ -d "$previous" ]; then mv -T "$previous" "$root/bin" || return 1; fi
	resume_queue
}

count_prompt_services() {
	{
		printf '%s\n' "$active_units" | while read -r unit _rest; do
			[ -n "$unit" ] && printf '%s\n' "$unit"
		done
		printf '%s\n' "$queued_jobs" | while read -r _job unit _rest; do
			[ -n "$unit" ] && printf '%s\n' "$unit"
		done
	} | sort -u | grep -c '[^[:space:]]' || :
}

stop_prompt_services() {
	active_units=$(systemctl --user list-units --plain --no-legend --no-pager \
		--state=active,activating,reloading,deactivating "$service_glob") || return 1
	queued_jobs=$(systemctl --user list-jobs --no-legend --no-pager "$service_glob") || return 1
	if [ -n "$active_units$queued_jobs" ]; then
		count=$(count_prompt_services)
		if [ "$count" -gt 0 ]; then
			printf 'Stopping %s active approval-queue prompt service(s) for upgrade (waiting prompts fall back to their harness terminals)\n' "$count" >&2
		fi
	fi
	systemctl --user stop "$service_glob" || return 1
}

switch_queue() {
	socket_active=$(unit_active "$socket") || return 1
	notifier_active=$(unit_active "$notifier") || return 1
	reopen_tui=$recovered_reopen_tui
	write_switching || return 1
	if ! systemctl --user stop "$notifier" "$socket"; then
		resume_queue
		return 1
	fi
	if ! stop_prompt_services; then
		resume_queue
		return 1
	fi
	if [ -d "$root/bin" ] && ! mv -T "$root/bin" "$previous"; then
		resume_queue
		return 1
	fi
	if ! window_pids=$(find_verified_windows); then
		rollback_queue
		return 1
	fi
	if [ -n "$window_pids" ]; then
		reopen_tui=yes
		if ! write_switching; then
			rollback_queue
			return 1
		fi
		stop_windows "$window_pids"
	fi
	if ! wait_idle; then
		rollback_queue
		return 1
	fi
	if ! write_publishing_switching; then
		rollback_queue
		return 1
	fi
	if ! mv -T "$stage/bin" "$root/bin" || ! start_queue; then
		rollback_queue
		return 1
	fi
	reopen_windows
	rm -f "$root/switching" || return 1
	if [ -d "$previous" ]; then mv -T "$previous" "$stage/old" || return 1; fi
}

install_queue() {
	stage=$(mktemp -d "$root/.install.XXXXXXXX")
	trap 'trap "" HUP INT TERM; rm -rf -- "${stage:?}"' EXIT
	trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM
	systemctl --user daemon-reload
	recover_queue
	if ! PATH="$stage/bin:$PATH" cargo install --locked --path ./approval-queue \
		--target-dir "${XDG_CACHE_HOME:?}/approval-queue/target" --root "$stage"; then
		finish_recovered_reopen
		return 1
	fi
	for name in $programs; do
		if [ ! -f "$stage/bin/$name" ] || [ ! -x "$stage/bin/$name" ]; then
			finish_recovered_reopen
			return 1
		fi
	done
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
