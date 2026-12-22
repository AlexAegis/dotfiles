# shellcheck shell=sh

: "${socket:?}" "${notifier:?}" "${service_glob:?}"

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

unit_single_property() {
	unit=$1
	prop=$2
	out=$(systemctl --user show --property="$prop" "$unit") || return 1
	case "$out" in
		"$prop="*) printf '%s\n' "${out#"$prop"=}" ;;
		*) return 1 ;;
	esac
}

clear_unit_counters() {
	unit=$1
	listed=$(systemctl --user list-units --all --plain --no-legend --no-pager "$unit") || return 1
	[ -n "$listed" ] || return 0
	if systemctl --user reset-failed "$unit"; then
		return 0
	fi
	listed=$(systemctl --user list-units --all --plain --no-legend --no-pager "$unit") || return 1
	[ -z "$listed" ]
}

start_stopped_unit() {
	unit=$1
	active=$(unit_active "$unit") || return 1
	if [ "$active" = yes ]; then
		return 0
	fi
	state=$(unit_single_property "$unit" ActiveState) || return 1
	case "$state" in
		activating | deactivating)
			systemctl --user stop "$unit" || return 1
			;;
	esac
	clear_unit_counters "$unit" || return 1
	systemctl --user start "$unit"
}

read_unit_props() {
	unit=$1
	props=$2
	prop_active=''
	prop_sub=''
	prop_restarts=''
	prop_invocation=''
	show_out=$(systemctl --user show --property="$props" "$unit") || return 1
	[ -n "$show_out" ] || return 1
	while IFS= read -r line; do
		case "$line" in
			ActiveState=*) prop_active=${line#ActiveState=} ;;
			SubState=*) prop_sub=${line#SubState=} ;;
			NRestarts=*) prop_restarts=${line#NRestarts=} ;;
			InvocationID=*) prop_invocation=${line#InvocationID=} ;;
		esac
	done <<EOF
$show_out
EOF
}

verify_published_once() {
	graphical=$1
	read_unit_props "$socket" ActiveState,SubState || return 1
	[ "$prop_active" = active ] && [ "$prop_sub" = listening ] || return 1
	if [ "$graphical" = yes ]; then
		read_unit_props "$notifier" ActiveState,SubState,NRestarts,InvocationID || return 1
		[ "$prop_active" = active ] || return 1
		[ "$prop_sub" = running ] || return 1
		[ "$prop_restarts" = 0 ] || return 1
		[ -n "$prop_invocation" ] || return 1
	fi
}

start_and_verify_published() {
	start_stopped_unit "$socket" || return 1
	graphical=$(unit_active graphical-session.target) || return 1
	if [ "$graphical" = yes ]; then
		start_stopped_unit "$notifier" || return 1
	fi
	verify_published_once "$graphical" || return 1
	first_invocation=$prop_invocation
	sleep 1 || return 1
	verify_published_once "$graphical" || return 1
	if [ "$graphical" = yes ]; then
		[ "$prop_invocation" = "$first_invocation" ] || return 1
	fi
}

start_queue_legacy() {
	start_stopped_unit "$socket" || return 1
	graphical=$(unit_active graphical-session.target) || return 1
	if [ "$graphical" = yes ]; then
		start_stopped_unit "$notifier" || return 1
	fi
}

restore_prior_units() {
	want_socket=$1
	want_notifier=$2
	if [ "$want_notifier" = no ]; then
		systemctl --user stop "$notifier" || return 1
	fi
	if [ "$want_socket" = yes ]; then
		start_stopped_unit "$socket" || return 1
	fi
	if [ "$want_notifier" = yes ]; then
		notifier_now=$(unit_active "$notifier") || return 1
		if [ "$notifier_now" != yes ]; then
			if [ "$want_socket" = no ]; then
				socket_now=$(unit_active "$socket") || return 1
				if [ "$socket_now" != yes ]; then
					clear_unit_counters "$socket" || return 1
				fi
			fi
			start_stopped_unit "$notifier" || return 1
		fi
	fi
	if [ "$want_socket" = no ]; then
		systemctl --user stop "$socket" || return 1
	fi
	final_socket=$(unit_active "$socket") || return 1
	final_notifier=$(unit_active "$notifier") || return 1
	[ "$final_socket" = "$want_socket" ] && [ "$final_notifier" = "$want_notifier" ]
}

resume_published_units() {
	if ! start_stopped_unit "$socket"; then
		printf 'Failed to resume %s\n' "$socket" >&2
	fi
	if graphical=$(unit_active graphical-session.target); then
		if [ "$graphical" = yes ]; then
			socket_now=$(unit_active "$socket" 2>/dev/null || printf 'no\n')
			if [ "$socket_now" != yes ]; then
				clear_unit_counters "$socket" ||
					printf 'Failed to reset %s before resuming %s\n' "$socket" "$notifier" >&2
			fi
			if ! start_stopped_unit "$notifier"; then
				printf 'Failed to resume %s\n' "$notifier" >&2
			fi
		fi
	else
		printf 'Failed to check graphical-session.target while resuming units\n' >&2
	fi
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
