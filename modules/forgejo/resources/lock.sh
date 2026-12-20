# shellcheck shell=sh

: "${aegis_forgejo_lock_file:?}"

aegis_forgejo_take_lock() {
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
	flock -n 9 || {
		aegis_forgejo_error \
			"another command holds lock $aegis_forgejo_lock_file"
		return 1
	}
}
