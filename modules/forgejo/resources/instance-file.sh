#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

check_only=0
case $# in
	0) ;;
	1)
		if [ "$1" = --check ]; then
			check_only=1
		else
			printf 'Usage: instance-file.sh [--check]\n' >&2
			exit 2
		fi
		;;
	*)
		printf 'Usage: instance-file.sh [--check]\n' >&2
		exit 2
		;;
esac

[ -f "$aegis_forgejo_example_file" ] && [ ! -L "$aegis_forgejo_example_file" ] &&
	[ -r "$aegis_forgejo_example_file" ] ||
	aegis_forgejo_fail "missing $aegis_forgejo_example_file"

instance_file_matches() {
	[ -f "$aegis_forgejo_instance_file" ] &&
		[ ! -L "$aegis_forgejo_instance_file" ] || return 1
	cmp -s -- "$aegis_forgejo_example_file" "$aegis_forgejo_instance_file" ||
		return 1
	actual_meta=$(stat -c '%a %U:%G' -- "$aegis_forgejo_instance_file" \
		2>/dev/null) || return 1
	[ "$actual_meta" = "644 $aegis_forgejo_admin_owner" ]
}

if [ "$check_only" -eq 1 ]; then
	instance_file_matches ||
		aegis_forgejo_fail \
			"missing or outdated $aegis_forgejo_instance_file"
	exit 0
fi

if instance_file_matches; then
	exit 0
fi

if [ -L "$aegis_forgejo_instance_file" ]; then
	aegis_forgejo_fail "refusing symlink config file: $aegis_forgejo_instance_file"
fi
if [ -e "$aegis_forgejo_instance_file" ] &&
	[ ! -f "$aegis_forgejo_instance_file" ]; then
	aegis_forgejo_fail "refusing non-regular file: $aegis_forgejo_instance_file"
fi

had_instance_file=0
if [ -e "$aegis_forgejo_instance_file" ]; then
	had_instance_file=1
fi

install -d -m 755 -o "$aegis_forgejo_admin_user" \
	-g "$aegis_forgejo_admin_group" -- "$aegis_forgejo_instance_dir"
aegis_forgejo_write_file "$aegis_forgejo_instance_file" 644 \
	"$aegis_forgejo_admin_owner" <"$aegis_forgejo_example_file" || exit 1
if [ "$had_instance_file" -eq 0 ]; then
	printf 'Created %s\n' "$aegis_forgejo_instance_file"
else
	printf 'Updated %s\n' "$aegis_forgejo_instance_file"
fi
