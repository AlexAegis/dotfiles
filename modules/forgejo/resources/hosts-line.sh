#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

hosts_tag='# aegis-forgejo'
hosts_file=$aegis_forgejo_hosts_file
[ ! -L "$hosts_file" ] || hosts_file=$(readlink -f -- "$hosts_file")

print_hosts_lines() {
	[ -e "$hosts_file" ] || return 0
	AEGIS_FORGEJO_HOSTS_TAG=$hosts_tag awk -v selection="$1" '
		BEGIN { tag = ENVIRON["AEGIS_FORGEJO_HOSTS_TAG"] }
		{
			line = $0
			sub(/[ \t]+$/, "", line)
			tagged = length(line) >= length(tag) &&
				substr(line, length(line) - length(tag) + 1) == tag
			if (tagged == (selection == "tagged")) {
				print
			}
		}' "$hosts_file"
}

case ${1:-} in
	--remove) wanted_line= ;;
	'' | --check)
		aegis_forgejo_load_instance || exit 1
		host_name=$(aegis_forgejo_instance_value HOST_NAME)
		if [ "$host_name" = localhost ]; then
			wanted_line=
		else
			wanted_line="127.0.0.1 $host_name $hosts_tag"
		fi
		;;
	*)
		printf 'Usage: hosts-line.sh [--check|--remove]\n' >&2
		exit 2
		;;
esac

tagged_lines=$(print_hosts_lines tagged)
[ "$tagged_lines" != "$wanted_line" ] || exit 0
if [ "${1:-}" = --check ] && [ -n "$wanted_line" ]; then
	aegis_forgejo_fail \
		"$hosts_file does not contain exactly the line: $wanted_line"
elif [ "${1:-}" = --check ]; then
	aegis_forgejo_fail "$hosts_file contains a line with $hosts_tag"
fi

hosts_mode=644
hosts_owner=$aegis_forgejo_admin_owner
if [ -e "$hosts_file" ]; then
	hosts_mode=$(stat -c %a -- "$hosts_file")
	hosts_owner=$(stat -c %u:%g -- "$hosts_file")
fi
aegis_forgejo_begin_file "$hosts_file" || exit 1
{
	print_hosts_lines untagged
	[ -z "$wanted_line" ] || printf '%s\n' "$wanted_line"
} >"$aegis_forgejo_pending_file"
aegis_forgejo_commit_file "$hosts_file" "$hosts_mode" "$hosts_owner" || exit 1
