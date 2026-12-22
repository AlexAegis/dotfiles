# shellcheck shell=sh

: "${root:?}" "${previous:?}" "${rollback:?}" "${socket:?}" "${notifier:?}" \
	"${switching_marker_prefix:=v2}"

write_v2_switching() {
	printf '%s socket=%s notifier=%s reopen=%s\n' \
		"$switching_marker_prefix" "$socket_active" "$notifier_active" "$reopen_window" \
		>"${stage:?}/switching" || return 1
	mv -T "$stage/switching" "$root/switching" || return 1
}

parse_v2_switching() {
	rest=$1
	socket_token=${rest%% *}
	rest=${rest#"$socket_token"}
	[ -n "$rest" ] || return 1
	rest=${rest# }
	notifier_token=${rest%% *}
	rest=${rest#"$notifier_token"}
	[ -n "$rest" ] || return 1
	reopen_token=${rest# }
	case "$socket_token" in
		socket=*) socket_active=${socket_token#socket=} ;;
		*) return 1 ;;
	esac
	case "$notifier_token" in
		notifier=*) notifier_active=${notifier_token#notifier=} ;;
		*) return 1 ;;
	esac
	case "$reopen_token" in
		reopen=*) reopen_window=${reopen_token#reopen=} ;;
		*) return 1 ;;
	esac
	is_yes_no "$socket_active" && is_yes_no "$notifier_active" && is_yes_no "$reopen_window"
}

read_switching() {
	switching_line=''
	{
		IFS= read -r switching_line || return 1
		if IFS= read -r switching_extra || [ -n "$switching_extra" ]; then
			return 1
		fi
	} <"$root/switching" || return 1
	switching_version=legacy
	switching_phase=pre
	switching_marker_prefix=v2
	case "$switching_line" in
		' '* | *' ' | *'  '* | *'	'*) return 1 ;;
		'v2 '*)
			switching_version=v2
			switching_marker_prefix=v2
			parse_v2_switching "${switching_line#v2 }"
			return $?
			;;
		'v2-first '*)
			switching_version=v2-first
			switching_marker_prefix=v2-first
			parse_v2_switching "${switching_line#v2-first }"
			return $?
			;;
		'published yes' | 'published no')
			switching_phase=published
			reopen_window=${switching_line#published }
			return 0
			;;
		'publishing '*)
			switching_phase=publishing
			parse_three_flags "${switching_line#publishing }" exact
			return $?
			;;
	esac
	parse_three_flags "$switching_line" allow-two
}

recover_published_busy() {
	resume_published_units
	if reopen_target_needed; then
		reopen_window=no
		if write_v2_switching; then
			release_launch_lock
			launch_reopen_window --desktop
			return 1
		fi
	fi
	release_launch_lock
	return 1
}

complete_v2_restored() {
	if ! restore_prior_units "$socket_active" "$notifier_active"; then
		release_launch_lock
		return 1
	fi
	if ! rm -f "$root/switching"; then
		release_launch_lock
		return 1
	fi
	release_launch_lock
	if [ -d "$root/bin" ]; then
		reopen_window_if_needed --desktop
	fi
	printf '%s\n' 'Restored prior approval-queue state after interrupted or failed switch' >&2
	return 1
}

rollback_v2_row5() {
	if ! check_processes_in_dir "$rollback"; then
		release_launch_lock
		return 1
	fi
	if ! mv -T "$rollback" "$stage/rejected"; then
		release_launch_lock
		return 1
	fi
	complete_v2_restored
}

rollback_v2_row4() {
	if ! check_idle || ! check_processes; then
		if ! mv -T "$rollback" "$root/bin"; then
			printf 'Failed to restore %s from %s\n' "$root/bin" "$rollback" >&2
			release_launch_lock
			return 1
		fi
		recover_published_busy
		return 1
	fi
	if ! mv -T "$previous" "$root/bin"; then
		release_launch_lock
		return 1
	fi
	rollback_v2_row5
}

rollback_v2_row3_locked() {
	if ! check_idle; then
		recover_published_busy
		return 1
	fi
	if ! systemctl --user stop "$notifier" "$socket"; then
		recover_published_busy
		return 1
	fi
	if ! mv -T "$root/bin" "$rollback"; then
		recover_published_busy
		return 1
	fi
	rollback_v2_row4
}

rollback_first_install_post_move() {
	if ! check_idle || ! check_processes; then
		if ! mv -T "$rollback" "$root/bin"; then
			printf 'Failed to restore %s from %s\n' "$root/bin" "$rollback" >&2
			release_launch_lock
			return 1
		fi
		recover_published_busy
		return 1
	fi
	rollback_v2_row5
}

rollback_first_install_published() {
	if ! check_idle; then
		recover_published_busy
		return 1
	fi
	if ! systemctl --user stop "$notifier" "$socket"; then
		recover_published_busy
		return 1
	fi
	if ! mv -T "$root/bin" "$rollback"; then
		recover_published_busy
		return 1
	fi
	rollback_first_install_post_move
}

recover_published_before_lock() {
	if ! check_active_requests; then
		recover_published_busy
		return 1
	fi
	if ! window_pids=$(find_verified_windows); then
		recover_published_busy
		return 1
	fi
	if [ -n "$window_pids" ]; then
		reopen_window=yes
		if ! write_v2_switching; then
			recover_published_busy
			return 1
		fi
		stop_windows "$window_pids"
	fi
	if ! acquire_launch_lock; then
		recover_published_busy
		return 1
	fi
}

inspect_recovery_dirs() {
	for path in "$root/bin" "$previous" "$rollback"; do
		if { [ -e "$path" ] || [ -L "$path" ]; } && [ ! -d "$path" ]; then
			printf 'Unexpected non-directory recovery entry: %s\n' "$path" >&2
			return 1
		fi
	done
	has_bin=no
	has_prev=no
	has_rb=no
	[ -d "$root/bin" ] && has_bin=yes
	[ -d "$previous" ] && has_prev=yes
	[ -d "$rollback" ] && has_rb=yes
	return 0
}

recover_v2() {
	inspect_recovery_dirs || return 1
	case "$has_bin:$has_prev:$has_rb" in
		yes:no:no)
			complete_v2_restored
			;;
		no:yes:no)
			acquire_launch_lock || return 1
			if ! mv -T "$previous" "$root/bin"; then
				release_launch_lock
				return 1
			fi
			complete_v2_restored
			;;
		yes:yes:no)
			recover_published_before_lock || return 1
			rollback_v2_row3_locked
			;;
		no:yes:yes)
			acquire_launch_lock || return 1
			rollback_v2_row4
			;;
		yes:no:yes)
			rollback_v2_row5
			;;
		*)
			printf 'Unexpected recovery directory state (bin=%s previous=%s rollback=%s)\n' \
				"$has_bin" "$has_prev" "$has_rb" >&2
			return 1
			;;
	esac
}

recover_v2_first() {
	inspect_recovery_dirs || return 1
	case "$has_bin:$has_prev:$has_rb" in
		no:no:no)
			complete_v2_restored
			;;
		yes:no:no)
			recover_published_before_lock || return 1
			rollback_first_install_published
			;;
		no:no:yes)
			acquire_launch_lock || return 1
			rollback_first_install_post_move
			;;
		*)
			printf 'Unexpected first-install recovery directory state (bin=%s previous=%s rollback=%s)\n' \
				"$has_bin" "$has_prev" "$has_rb" >&2
			return 1
			;;
	esac
}

dispose_leftover_backups() {
	for backup in "$previous" "$rollback"; do
		if [ -d "$backup" ]; then
			check_processes_in_dir "$backup" || return 1
			mv -T "$backup" "$stage/recovered-${backup##*.}" || return 1
		fi
	done
}

recover_queue() {
	if [ ! -d "$rollback" ] && [ ! -d "$previous" ] &&
		[ ! -e "$root/switching" ] && [ ! -L "$root/switching" ]; then
		return 0
	fi
	if [ ! -e "$root/switching" ] && [ ! -L "$root/switching" ] && [ -d "$root/bin" ]; then
		dispose_leftover_backups
		return $?
	fi
	reopen_window=no
	switching_version=legacy
	switching_phase=pre
	switching_marker_prefix=v2
	has_switching=no
	if [ -e "$root/switching" ] || [ -L "$root/switching" ]; then
		if [ ! -f "$root/switching" ] || [ ! -r "$root/switching" ]; then
			printf 'Approval queue switching marker is unreadable or not a regular file: %s\n' \
				"$root/switching" >&2
			return 1
		fi
		if [ -s "$root/switching" ]; then
			if ! read_switching; then
				printf 'Approval queue switching marker is invalid: %s\n' "$root/switching" >&2
				return 1
			fi
			has_switching=yes
		fi
	fi
	case "$switching_version" in
		v2)
			recover_v2
			return $?
			;;
		v2-first)
			recover_v2_first
			return $?
			;;
	esac
	recover_legacy_or_unmarked "$has_switching" "$switching_phase"
}
