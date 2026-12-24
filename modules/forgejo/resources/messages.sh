# shellcheck shell=sh

aegis_forgejo_error() {
	printf 'aegis-forgejo: %s\n' "$1" >&2
}

aegis_forgejo_fail() {
	aegis_forgejo_error "$1"
	exit 1
}

aegis_forgejo_print_kept_token_files() {
	for token_kind in publish read; do
		kept_token_file=$1/aegis-forgejo/$token_kind-token
		[ -e "$kept_token_file" ] || [ -L "$kept_token_file" ] || continue
		printf '  %s token in %s (delete the token in Forgejo under Settings, Applications, then this file)\n' \
			"$token_kind" "$kept_token_file"
	done
}
