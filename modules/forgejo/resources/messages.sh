# shellcheck shell=sh

aegis_forgejo_error() {
	printf 'aegis-forgejo: %s\n' "$1" >&2
}

aegis_forgejo_fail() {
	aegis_forgejo_error "$1"
	exit 1
}
