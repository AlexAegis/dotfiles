# shellcheck shell=sh

aegis_forgejo_pending_file=

aegis_forgejo_discard_pending_file() {
	[ -z "$aegis_forgejo_pending_file" ] ||
		rm -f -- "$aegis_forgejo_pending_file"
	aegis_forgejo_pending_file=
}

trap 'trap "" HUP INT TERM; aegis_forgejo_discard_pending_file' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

aegis_forgejo_begin_file() {
	aegis_forgejo_discard_pending_file
	aegis_forgejo_pending_name=$(dirname -- "$1")/.$(basename -- "$1").XXXXXX
	if ! aegis_forgejo_pending_file=$(mktemp "$aegis_forgejo_pending_name"); then
		aegis_forgejo_pending_file=
		aegis_forgejo_error "cannot create temporary file for $1"
		return 1
	fi
}

aegis_forgejo_commit_file() {
	if chown "$3" "$aegis_forgejo_pending_file" &&
		chmod "$2" "$aegis_forgejo_pending_file" &&
		mv -fT -- "$aegis_forgejo_pending_file" "$1"; then
		aegis_forgejo_pending_file=
		return 0
	fi
	aegis_forgejo_discard_pending_file
	aegis_forgejo_error "cannot write $1"
	return 1
}

aegis_forgejo_write_file() {
	aegis_forgejo_begin_file "$1" || return 1
	cat >"$aegis_forgejo_pending_file" || {
		aegis_forgejo_discard_pending_file
		return 1
	}
	aegis_forgejo_commit_file "$1" "$2" "$3"
}
