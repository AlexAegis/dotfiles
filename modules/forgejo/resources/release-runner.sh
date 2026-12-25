# shellcheck shell=sh

: "${aegis_forgejo_library_dir:?}" "${publish_token_file:?}"
: "${aegis_forgejo_release_network_seconds:?}" "${publish_token:=}"

release_step='read the settings'
release_dir=
release_step_runs=0
release_failure_printed=0

print_release_failure() {
	release_failure_printed=1
	client_error "release stopped at the step \"$release_step\": $1"
	printf 'Repeat with: aegis-forgejo-client release (in %s)\n' "$PWD" >&2
}

release_fail() {
	print_release_failure "$1"
	exit 1
}

finish_release() {
	release_status=$?
	trap '' HUP INT TERM
	[ "$release_status" -eq 0 ] || [ "$release_failure_printed" -eq 1 ] ||
		print_release_failure "status $release_status"
	if [ -n "$release_dir" ]; then
		cd / || true
		rm -rf -- "${release_dir:?}" 2>/dev/null || {
			chmod -R u+rwX -- "$release_dir" 2>/dev/null || true
			rm -rf -- "${release_dir:?}" || client_error "folder left: $release_dir"
		}
	fi
	cleanup_client
}

stop_release() {
	trap '' HUP INT TERM
	if [ "$release_step_runs" -eq 1 ]; then
		kill -TERM -- "-$!" 2>/dev/null ||
			kill -KILL "$!" "-$!" 2>/dev/null || true
		wait "$!" 2>/dev/null || true
	fi
	release_fail 'ended by a signal'
}

wait_for_release_step() {
	step_status=0
	wait "$!" || step_status=$?
	release_step_runs=0
	return "$step_status"
}

run_shown() {
	step_seconds=$1
	shift
	release_step_runs=1
	setsid timeout -k 30 "$step_seconds" "$@" 9>&- &
	wait_for_release_step
}

run_captured() {
	step_seconds=$1
	shift
	release_step_runs=1
	{
		setsid timeout -k 30 "$step_seconds" "$@" <&6 6<&- \
			>"$release_dir/output" 2>"$release_dir/errors" 9>&- &
	} 6<&0
	wait_for_release_step
}

program_of() {
	while :; do
		case $1 in
			env | -i | *=*) shift ;;
			-C) shift 2 ;;
			*) break ;;
		esac
	done
	printf '%s\n' "$1"
}

run_quiet() {
	run_captured "$@" && return 0
	step_seconds=$1
	shift
	if printf '%s\n' "$publish_token" |
		grep -qF -f - "$release_dir/output" "$release_dir/errors"; then
		client_error 'output withheld: it contains the token'
	else
		sed 's/^/    /' "$release_dir/output" "$release_dir/errors" >&2
	fi
	failed_program=$(program_of "$@")
	case $step_status in
		124 | 137)
			release_fail "no result after ${step_seconds}s: $failed_program"
			;;
		*) release_fail "status $step_status: $failed_program" ;;
	esac
}

run_release_files() {
	run_captured "$aegis_forgejo_release_network_seconds" \
		python3 -I "$aegis_forgejo_library_dir/release-files.py" "$@" && return 0
	release_fail_reason=$(cat "$release_dir/errors")
	release_fail "${release_fail_reason:-status $step_status: $1}"
}
