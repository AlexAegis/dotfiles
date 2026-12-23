#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu
umask 077

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

restore_tmp_dir=
verify_dir=
work_extract_tmp=
config_extract_tmp=
instance_extract_tmp=
work_stage_cleanup=
config_stage_cleanup=
instance_stage_cleanup=

remove_dir_tree() {
	[ -n "$1" ] || return 0
	[ -e "$1" ] || [ -L "$1" ] || return 0
	chmod -R u+rwx -- "$1" 2>/dev/null || true
	rm -rf -- "$1"
}

cleanup_restore() {
	aegis_forgejo_discard_pending_file
	for cleanup_path in "$restore_tmp_dir" "$verify_dir" \
		"$work_extract_tmp" "$config_extract_tmp" "$instance_extract_tmp" \
		"$work_stage_cleanup" "$config_stage_cleanup" "$instance_stage_cleanup"; do
		remove_dir_tree "$cleanup_path"
	done
}

trap 'trap "" HUP INT TERM; cleanup_restore' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

validate_archive() {
	archive_file=$1
	[ -f "$archive_file" ] && [ -r "$archive_file" ] ||
		aegis_forgejo_fail "cannot read archive: $archive_file"
	zstd -t -q -- "$archive_file" ||
		aegis_forgejo_fail "archive failed zstd check: $archive_file"

	restore_tmp_dir=$(mktemp -d) ||
		aegis_forgejo_fail 'cannot create temporary validation directory'
	LC_ALL=C tar --force-local -I zstd -tf "$archive_file" \
		>"$restore_tmp_dir/members" ||
		aegis_forgejo_fail "cannot list archive: $archive_file"
	LC_ALL=C tar --force-local --numeric-owner -I zstd -tvf "$archive_file" \
		>"$restore_tmp_dir/verbose" ||
		aegis_forgejo_fail "cannot inspect archive: $archive_file"

	validation_error=$(awk '
function bad_rel(p) {
	if (p == "" || substr(p, 1, 1) == "/") return 1
	if (p == ".." || substr(p, 1, 3) == "../") return 1
	if (index(p, "/../") > 0) return 1
	if (length(p) >= 3 && substr(p, length(p) - 2) == "/..") return 1
	return 0
}
function subtree(p) {
	if (p == "var/lib/forgejo" || substr(p, 1, 16) == "var/lib/forgejo/") return "work"
	if (p == "etc/forgejo" || substr(p, 1, 12) == "etc/forgejo/") return "config"
	if (p == "etc/aegis-forgejo" || substr(p, 1, 18) == "etc/aegis-forgejo/") return "instance"
	return ""
}
function is_root(p) {
	return (p == "var/lib/forgejo" || p == "etc/forgejo" || p == "etc/aegis-forgejo")
}
function fail(msg) {
	print msg
	failed = 1
	exit 1
}
NR == FNR {
	nm++
	m[nm] = $0
	next
}
{
	nv++
	if (nv > nm) fail("archive listing mismatch")
	member = m[nv]
	type = substr($0, 1, 1)
	if (type != "-" && type != "d" && type != "l" && type != "h") {
		fail("disallowed archive entry type: " $0)
	}
	rest = $0
	if (!sub(/^[dlh-][^ ]+ +[0-9]+\/[0-9]+ +[0-9]+ +[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9] +[0-9][0-9]:[0-9][0-9] /, "", rest)) {
		fail("malformed archive listing line: " $0)
	}
	clean = member
	sub(/\/+$/, "", clean)
	if (bad_rel(clean)) fail("disallowed archive member: " member)
	tree = subtree(clean)
	if (tree == "") fail("disallowed archive member: " member)
	if (is_root(clean)) {
		if (type != "d") fail("archive root must be a directory: " member)
		seen[tree] = 1
	}
	if (type == "-" || type == "d") {
		if (rest != member) fail("archive member mismatch: " member)
	} else if (type == "l") {
		prefix = member " -> "
		if (substr(rest, 1, length(prefix)) != prefix) {
			fail("malformed symlink entry: " member)
		}
		target = substr(rest, length(prefix) + 1)
		if (bad_rel(target)) fail("unsafe symlink target in archive: " target)
	} else if (type == "h") {
		prefix = member " link to "
		if (substr(rest, 1, length(prefix)) != prefix) {
			fail("malformed hardlink entry: " member)
		}
		target = substr(rest, length(prefix) + 1)
		tclean = target
		sub(/\/+$/, "", tclean)
		if (bad_rel(tclean) || subtree(tclean) != tree) {
			fail("unsafe hardlink target in archive: " target)
		}
	}
}
END {
	if (failed) exit 1
	if (nm == 0) fail("empty archive")
	if (nv != nm) fail("archive listing count mismatch")
	if (!seen["work"] || !seen["config"] || !seen["instance"]) {
		fail("archive missing required directories")
	}
}
' "$restore_tmp_dir/members" "$restore_tmp_dir/verbose") ||
		aegis_forgejo_fail "${validation_error:-invalid archive: $archive_file}"
}

verify_archive() {
	archive_file=$1
	validate_archive "$archive_file"
	aegis_forgejo_load_instance || exit 1
	backup_dir=$(aegis_forgejo_require_instance_value BACKUP_DIR) || exit 1
	backup_dir=$(aegis_forgejo_resolved_dir "$backup_dir") ||
		aegis_forgejo_fail "invalid backup directory: $backup_dir"

	verify_dir=$(mktemp -d "$backup_dir/.aegis-forgejo-verify.XXXXXX") ||
		aegis_forgejo_fail "cannot create verification directory in $backup_dir"
	tar --force-local -I zstd -xf "$archive_file" -C "$verify_dir" ||
		aegis_forgejo_fail "cannot extract archive: $archive_file"

	db_file=$verify_dir/var/lib/forgejo/data/forgejo.db
	[ -s "$db_file" ] ||
		aegis_forgejo_fail 'archive missing database var/lib/forgejo/data/forgejo.db'
	db_check=$(sqlite3 "$db_file" 'PRAGMA integrity_check;' 2>&1) ||
		aegis_forgejo_fail "sqlite integrity check failed: $db_check"
	[ "$db_check" = ok ] ||
		aegis_forgejo_fail "database integrity check failed: $db_check"

	packages_dir=$verify_dir/var/lib/forgejo/data/packages
	if [ -d "$packages_dir" ]; then
		pkg_symlinks=$(cd -- "$packages_dir" &&
			find . -path './tmp' -prune -o -type l -print) ||
			aegis_forgejo_fail 'cannot inspect var/lib/forgejo/data/packages'
		if [ -n "$pkg_symlinks" ]; then
			aegis_forgejo_fail 'unexpected symlink under var/lib/forgejo/data/packages'
		fi
		(cd -- "$packages_dir" &&
			find . -path './tmp' -prune -o -type f -print) >"$restore_tmp_dir/packages"
		while IFS= read -r pkg_rel; do
			[ -n "$pkg_rel" ] || continue
			pkg_file=$packages_dir/${pkg_rel#./}
			expected_hash=$(basename -- "$pkg_file")
			aegis_forgejo_matches "$expected_hash" '[0-9a-f]{64}' ||
				aegis_forgejo_fail "invalid package blob name: $pkg_file"
			hash_line=$(sha256sum <"$pkg_file") ||
				aegis_forgejo_fail "cannot hash package blob: $pkg_file"
			actual_hash=${hash_line%% *}
			[ "$actual_hash" = "$expected_hash" ] ||
				aegis_forgejo_fail "package checksum mismatch: $expected_hash"
		done <"$restore_tmp_dir/packages"
	fi

	repos_dir=$verify_dir/var/lib/forgejo/data/forgejo-repositories
	if [ -d "$repos_dir" ]; then
		find "$repos_dir" -type d -name '*.git' -prune -print \
			>"$restore_tmp_dir/repos"
		while IFS= read -r repo_dir; do
			[ -n "$repo_dir" ] || continue
			git -c safe.directory='*' --git-dir="$repo_dir" fsck --full \
				>/dev/null 2>&1 ||
				aegis_forgejo_fail "git fsck failed: $repo_dir"
		done <"$restore_tmp_dir/repos"
	fi

	remove_dir_tree "$verify_dir"
	verify_dir=
	printf 'Verified backup: %s\n' "$archive_file"
}

extract_subtree() {
	archive_file=$1
	member_root=$2
	stage_path=$3
	tmp_var=$4
	cleanup_var=$5
	parent_dir=$(dirname -- "$stage_path")
	extract_tmp=$(mktemp -d "$parent_dir/.aegis-forgejo-extract-$stamp.XXXXXX") ||
		aegis_forgejo_fail "cannot create staging directory in $parent_dir"
	eval "$tmp_var=\$extract_tmp"
	tar --force-local -I zstd -xpf "$archive_file" -C "$extract_tmp" \
		"$member_root" ||
		aegis_forgejo_fail "cannot extract $member_root from $archive_file"
	[ -d "$extract_tmp/$member_root" ] && [ ! -L "$extract_tmp/$member_root" ] ||
		aegis_forgejo_fail "extracted archive missing directory $member_root"
	mv -- "$extract_tmp/$member_root" "$stage_path" ||
		aegis_forgejo_fail "cannot move $member_root to $stage_path"
	eval "$cleanup_var=\$stage_path"
	remove_dir_tree "$extract_tmp"
	eval "$tmp_var="
}

swap_target_dir() {
	target_dir=$1
	stage_dir=$2
	before_dir=$3
	cleanup_var=$4
	if [ -e "$target_dir" ] || [ -L "$target_dir" ]; then
		mv -- "$target_dir" "$before_dir" ||
			aegis_forgejo_fail "cannot move $target_dir to $before_dir"
		printf 'Preserved previous directory: %s\n' "$before_dir"
	fi
	mv -- "$stage_dir" "$target_dir" ||
		aegis_forgejo_fail "cannot move $stage_dir to $target_dir"
	eval "$cleanup_var="
}

restore_paths_available() {
	for check_path in "$work_stage" "$work_before" \
		"$config_stage" "$config_before" \
		"$instance_stage" "$instance_before"; do
		[ ! -e "$check_path" ] && [ ! -L "$check_path" ] || return 1
	done
	return 0
}

set_restore_paths() {
	stamp=$(date -u +%Y%m%dT%H%M%SZ)
	work_stage=$aegis_forgejo_work_dir.restore-$stamp
	work_before=$aegis_forgejo_work_dir.before-restore-$stamp
	config_stage=$aegis_forgejo_config_dir.restore-$stamp
	config_before=$aegis_forgejo_config_dir.before-restore-$stamp
	instance_stage=$aegis_forgejo_instance_dir.restore-$stamp
	instance_before=$aegis_forgejo_instance_dir.before-restore-$stamp
}

apply_restore() {
	archive_file=$1
	validate_archive "$archive_file"

	archive_real=$(readlink -f -- "$archive_file") ||
		aegis_forgejo_fail "cannot resolve archive path: $archive_file"
	for target_dir in "$aegis_forgejo_work_dir" "$aegis_forgejo_config_dir" \
		"$aegis_forgejo_instance_dir"; do
		target_resolved=$(readlink -m -- "$target_dir") ||
			aegis_forgejo_fail "cannot resolve target directory: $target_dir"
		case "$archive_real" in
			"$target_resolved" | "$target_resolved"/*)
				aegis_forgejo_fail \
					"archive must not be inside restored directory: $target_resolved"
				;;
		esac
		if [ -e "$target_dir" ] && mountpoint -q -- "$target_dir"; then
			aegis_forgejo_fail "refusing to restore over mount point: $target_dir"
		fi
		parent_dir=$(dirname -- "$target_dir")
		[ -d "$parent_dir" ] ||
			aegis_forgejo_fail "missing parent directory: $parent_dir"
	done

	set_restore_paths
	if ! restore_paths_available; then
		sleep 1
		set_restore_paths
	fi
	for check_path in "$work_stage" "$work_before" \
		"$config_stage" "$config_before" \
		"$instance_stage" "$instance_before"; do
		[ ! -e "$check_path" ] && [ ! -L "$check_path" ] ||
			aegis_forgejo_fail "restore path already exists: $check_path"
	done

	extract_subtree "$archive_file" var/lib/forgejo "$work_stage" \
		work_extract_tmp work_stage_cleanup
	extract_subtree "$archive_file" etc/forgejo "$config_stage" \
		config_extract_tmp config_stage_cleanup
	extract_subtree "$archive_file" etc/aegis-forgejo "$instance_stage" \
		instance_extract_tmp instance_stage_cleanup

	systemctl disable --now "$aegis_forgejo_service_unit" ||
		aegis_forgejo_fail "cannot stop and disable $aegis_forgejo_service_unit"

	swap_target_dir "$aegis_forgejo_work_dir" "$work_stage" "$work_before" \
		work_stage_cleanup
	swap_target_dir "$aegis_forgejo_config_dir" "$config_stage" "$config_before" \
		config_stage_cleanup
	swap_target_dir "$aegis_forgejo_instance_dir" "$instance_stage" \
		"$instance_before" instance_stage_cleanup

	"$aegis_forgejo_library_dir/configure.sh" --restore || exit 1
	"$aegis_forgejo_library_dir/service.sh" || exit 1

	printf '%s\n' 'Continue with:' '  sudo aegis-forgejo configure' \
		'  sudo aegis-forgejo setup'
}

case $# in
	1)
		case $1 in
			'' | -*)
				printf 'Usage: restore.sh [--verify] <archive>\n' >&2
				exit 2
				;;
		esac
		apply_restore "$1"
		;;
	2)
		case $1 in
			--verify | --check-archive) ;;
			*)
				printf 'Usage: restore.sh [--verify] <archive>\n' >&2
				exit 2
				;;
		esac
		case $2 in
			'' | -*)
				printf 'Usage: restore.sh [--verify] <archive>\n' >&2
				exit 2
				;;
		esac
		if [ "$1" = --check-archive ]; then
			validate_archive "$2"
		else
			verify_archive "$2"
		fi
		;;
	*)
		printf 'Usage: restore.sh [--verify] <archive>\n' >&2
		exit 2
		;;
esac
