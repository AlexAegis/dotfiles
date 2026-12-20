#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu
umask 022
LC_ALL=C
export LC_ALL

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

module_manifest=$aegis_forgejo_library_dir/manifest
installed_manifest=$aegis_forgejo_installed_manifest

is_manifest_entry() {
	[ -z "$4" ] || return 1
	case $1 in
		[0-7][0-7][0-7]) ;;
		*) return 1 ;;
	esac
	case $2 in
		'' | /* | *[!A-Za-z0-9._/-]* | *..*) return 1 ;;
	esac
	case $3 in
		*[!A-Za-z0-9._/-]* | *..* | */) return 1 ;;
		/*) ;;
		*) return 1 ;;
	esac
}

each_entry() {
	entry_line_number=0
	while read -r entry_mode entry_source entry_target entry_rest; do
		entry_line_number=$((entry_line_number + 1))
		[ -n "$entry_mode" ] || continue
		if ! is_manifest_entry "$entry_mode" "$entry_source" "$entry_target" \
			"$entry_rest"; then
			aegis_forgejo_error \
				"$1 line $entry_line_number: not \"mode source target\""
			return 2
		fi
		"$2" "$entry_mode" "$entry_source" "$entry_target" || return 1
	done <"$1"
}

print_target() {
	printf '%s\n' "$3"
}

print_checksum() {
	sha256sum -- "$aegis_forgejo_root_dir$3"
}

require_manifest() {
	each_entry "$1" print_target >/dev/null || exit "$?"
}

is_installed() {
	cmp -s -- "$aegis_forgejo_library_dir/$2" "$aegis_forgejo_root_dir$3" &&
		[ "$(stat -c '%U:%G %a' -- "$aegis_forgejo_root_dir$3")" = \
			"$aegis_forgejo_admin_owner $1" ]
}

install_entry() {
	install -D -m "$1" -o "$aegis_forgejo_admin_user" \
		-g "$aegis_forgejo_admin_group" -- "$aegis_forgejo_library_dir/$2" \
		"$aegis_forgejo_root_dir$3"
}

remove_target() {
	rm -f -- "$aegis_forgejo_root_dir$3"
}

remove_departed_target() {
	printf '%s\n' "$module_targets" | grep -qxF -- "$3" ||
		remove_target "$@"
}

write_checksums() {
	aegis_forgejo_begin_file "$aegis_forgejo_checksums_file" || return 1
	if each_entry "$module_manifest" print_checksum \
		>"$aegis_forgejo_pending_file" &&
		sha256sum -- "$installed_manifest" >>"$aegis_forgejo_pending_file"; then
		aegis_forgejo_commit_file "$aegis_forgejo_checksums_file" 644 \
			"$aegis_forgejo_admin_owner"
		return
	fi
	aegis_forgejo_discard_pending_file
	return 1
}

check_installed() {
	require_manifest "$module_manifest"
	each_entry "$module_manifest" is_installed || return 1
	cmp -s -- "$module_manifest" "$installed_manifest" || return 1
	sha256sum --check --quiet --strict "$aegis_forgejo_checksums_file" \
		>/dev/null 2>&1
}

install_entries() {
	module_targets=$(each_entry "$module_manifest" print_target) || exit "$?"
	if [ -e "$installed_manifest" ]; then
		require_manifest "$installed_manifest"
		each_entry "$installed_manifest" remove_departed_target || exit "$?"
	fi
	each_entry "$module_manifest" install_entry || exit "$?"
	aegis_forgejo_write_file "$installed_manifest" 644 \
		"$aegis_forgejo_admin_owner" <"$module_manifest" || exit 1
	write_checksums ||
		aegis_forgejo_fail "cannot write $aegis_forgejo_checksums_file"
}

remove_entries() {
	if [ ! -e "$installed_manifest" ]; then
		printf 'No installed manifest: %s\n' "$installed_manifest"
		return 0
	fi
	require_manifest "$installed_manifest"
	each_entry "$installed_manifest" remove_target || exit "$?"
	rm -f -- "$installed_manifest" "$aegis_forgejo_checksums_file"
	for emptied_dir in "$aegis_forgejo_libexec_dir" "$aegis_forgejo_share_dir"; do
		[ ! -d "$emptied_dir" ] ||
			rmdir --ignore-fail-on-non-empty -- "$emptied_dir"
	done
}

case ${1:-} in
	check) check_installed ;;
	install) install_entries ;;
	remove) remove_entries ;;
	*)
		printf 'Usage: manifest.sh check|install|remove\n' >&2
		exit 2
		;;
esac
