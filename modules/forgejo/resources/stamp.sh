# shellcheck shell=sh

: "${aegis_forgejo_state_dir:?}" "${aegis_forgejo_stamp_max_age_seconds:?}"
: "${aegis_forgejo_admin_owner:?}"

aegis_forgejo_stamp_file() {
	printf '%s/%s.ok\n' "$aegis_forgejo_state_dir" "$1"
}

aegis_forgejo_stamp_fault() {
	stamp_path=$(aegis_forgejo_stamp_file "$1")
	if [ ! -f "$stamp_path" ] || [ -L "$stamp_path" ]; then
		printf 'missing (%s)\n' "$stamp_path"
		return 1
	fi
	stamp_meta=$(stat -c '%a %U:%G %Y' -- "$stamp_path" 2>/dev/null) || {
		printf 'unreadable (%s)\n' "$stamp_path"
		return 1
	}
	stamp_mode=${stamp_meta%% *}
	stamp_rest=${stamp_meta#* }
	stamp_owner=${stamp_rest%% *}
	stamp_mtime=${stamp_rest#* }
	if [ "$stamp_mode" != 644 ] ||
		[ "$stamp_owner" != "$aegis_forgejo_admin_owner" ]; then
		printf 'wrong mode or owner (%s %s, expected 644 %s: %s)\n' \
			"$stamp_mode" "$stamp_owner" "$aegis_forgejo_admin_owner" "$stamp_path"
		return 1
	fi
	now_epoch=$(date +%s) || return 1
	case $stamp_mtime in
		'' | *[!0-9]*)
			printf 'invalid timestamp (%s)\n' "$stamp_path"
			return 1
			;;
	esac
	case $now_epoch in
		'' | *[!0-9]*)
			printf 'invalid clock (%s)\n' "$stamp_path"
			return 1
			;;
	esac
	stamp_age=$((now_epoch - stamp_mtime))
	if [ "$stamp_age" -lt -60 ]; then
		printf 'future timestamp (%ss: %s)\n' "$stamp_age" "$stamp_path"
		return 1
	fi
	if [ "$stamp_age" -ge "$aegis_forgejo_stamp_max_age_seconds" ]; then
		printf 'stale (%ss old, limit <%ss: %s)\n' "$stamp_age" \
			"$aegis_forgejo_stamp_max_age_seconds" "$stamp_path"
		return 1
	fi
	return 0
}

aegis_forgejo_stamp_is_fresh() {
	stamp_fault=$(aegis_forgejo_stamp_fault "$1") || {
		aegis_forgejo_error "stamp $1 $stamp_fault"
		return 1
	}
	return 0
}
