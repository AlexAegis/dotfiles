# shellcheck shell=sh

: "${root:?}" "${previous:?}" "${rollback:?}" "${recovered_reopen:=no}"

is_yes_no() {
	[ "$1" = yes ] || [ "$1" = no ]
}

write_legacy_switching() {
	printf '%s %s %s\n' "$socket_active" "$notifier_active" "$reopen_window" >"${stage:?}/switching" || return 1
	mv -T "$stage/switching" "$root/switching" || return 1
}

write_legacy_published() {
	printf 'published %s\n' "$reopen_window" >"${stage:?}/switching" || return 1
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
		reopen_window=no
	else
		reopen_window=${tail# }
	fi
	is_yes_no "$socket_active" && is_yes_no "$notifier_active" && is_yes_no "$reopen_window"
}

recover_legacy_or_unmarked() {
	has_switching=$1
	switching_phase=$2
	if [ -d "$rollback" ] && [ -e "$root/bin" ]; then
		printf 'Unexpected legacy recovery state: both %s and %s exist\n' \
			"$root/bin" "$rollback" >&2
		return 1
	fi
	had_bin=no
	if [ -d "$root/bin" ]; then
		had_bin=yes
	fi
	if [ "$had_bin" = no ]; then
		acquire_launch_lock || return 1
	fi
	if [ -d "$rollback" ]; then
		if [ "$has_switching" = yes ] && [ "$switching_phase" != published ]; then
			switching_phase=published
			write_legacy_published || {
				release_launch_lock
				return 1
			}
		fi
		mv -T "$rollback" "$root/bin" || {
			release_launch_lock
			return 1
		}
	elif [ -d "$previous" ] && [ ! -e "$root/bin" ]; then
		if [ "$switching_phase" = publishing ]; then
			switching_phase=pre
			write_legacy_switching || {
				release_launch_lock
				return 1
			}
		fi
		mv -T "$previous" "$root/bin" || {
			release_launch_lock
			return 1
		}
	elif [ "$switching_phase" = publishing ]; then
		if [ "$had_bin" = yes ]; then
			switching_phase=published
			write_legacy_published || {
				release_launch_lock
				return 1
			}
		else
			switching_phase=pre
			write_legacy_switching || {
				release_launch_lock
				return 1
			}
		fi
	fi
	if [ -d "$root/bin" ]; then
		if [ "$has_switching" = yes ] && [ "$switching_phase" != published ]; then
			restore_prior_units "$socket_active" "$notifier_active" || {
				release_launch_lock
				return 1
			}
		else
			start_queue_legacy || {
				release_launch_lock
				return 1
			}
		fi
	fi
	if [ -d "$previous" ]; then
		check_processes_in_dir "$previous" || {
			release_launch_lock
			return 1
		}
		mv -T "$previous" "$stage/recovered" || {
			release_launch_lock
			return 1
		}
	fi
	if [ "${reopen_window:-no}" = yes ]; then
		recovered_reopen=yes
		if [ "$switching_phase" = published ]; then
			write_legacy_published || {
				release_launch_lock
				return 1
			}
		else
			write_legacy_switching || {
				release_launch_lock
				return 1
			}
		fi
	else
		rm -f "$root/switching" || {
			release_launch_lock
			return 1
		}
	fi
	release_launch_lock
}

finish_recovered_reopen() {
	if [ "$recovered_reopen" = yes ]; then
		reopen_window=yes
		if rm -f "$root/switching"; then
			reopen_window_if_needed --desktop
		fi
	fi
}
