#!/bin/sh

warn() {
	printf 'llama-cpp: %s\n' "$1" >&2
}

die() {
	warn "$1"
	exit 1
}

normalize_abs_dir() {
	nl=$(printf '\nX')
	nl=${nl%X}
	dir=$1
	case "$dir" in
		*"$nl"* | '' | [!/]* | *//*) return 1 ;;
	esac
	if printf '%s\n' "$dir" | LC_ALL=C grep -q '[[:cntrl:]]'; then
		return 1
	fi
	while [ "$dir" != / ]; do
		case "$dir" in
			*/) dir=${dir%/} ;;
			*) break ;;
		esac
	done
	case "$dir" in
		'' | / | */. | */./* | */.. | */../*) return 1 ;;
	esac
	printf '%s\n' "$dir"
}

resolve_xdg_dir() {
	env_val=$1
	env_name=$2
	home_val=$3
	fallback_rel=$4
	if [ -n "$env_val" ]; then
		normalize_abs_dir "$env_val" || die "invalid $env_name: $env_val"
	else
		home_dir=$(normalize_abs_dir "$home_val") || die "invalid HOME: $home_val"
		printf '%s/%s\n' "$home_dir" "$fallback_rel"
	fi
}

require_not_symlink() {
	if [ -L "$2" ]; then
		die "refusing symlink $1: $2"
	fi
}

require_regular_or_absent() {
	require_not_symlink "$1" "$2"
	if [ -e "$2" ] && [ ! -f "$2" ]; then
		die "refusing non-regular $1: $2"
	fi
}

require_dir_or_absent() {
	require_not_symlink "$1" "$2"
	if [ -e "$2" ] && [ ! -d "$2" ]; then
		die "expected directory for $1: $2"
	fi
}

try_ensure_private_dir() {
	dir=$1
	require_not_symlink "directory" "$dir"
	if [ -e "$dir" ]; then
		if [ ! -d "$dir" ]; then
			[ ! -e "$dir" ] && [ ! -L "$dir" ] && return 1
			die "expected directory: $dir"
		fi
		if ! owner=$(stat -c '%u' -- "$dir" 2>&1); then
			[ ! -e "$dir" ] && return 1
			[ -n "$owner" ] && printf '%s\n' "$owner" >&2
			die "failed to stat directory: $dir"
		fi
		me=$(id -u)
		[ "$owner" = "$me" ] || die "refusing directory owned by uid $owner: $dir"
		if ! err=$(chmod 0700 -- "$dir" 2>&1); then
			[ ! -e "$dir" ] && return 1
			[ -n "$err" ] && printf '%s\n' "$err" >&2
			die "failed to chmod directory: $dir"
		fi
	else
		(
			umask 077
			mkdir -p -- "$dir"
		) || die "failed to create directory: $dir"
		require_not_symlink "directory" "$dir"
		[ -e "$dir" ] || return 1
		if [ ! -d "$dir" ]; then
			[ ! -e "$dir" ] && [ ! -L "$dir" ] && return 1
			die "expected directory: $dir"
		fi
		if ! err=$(chmod 0700 -- "$dir" 2>&1); then
			[ ! -e "$dir" ] && return 1
			[ -n "$err" ] && printf '%s\n' "$err" >&2
			die "failed to chmod directory: $dir"
		fi
	fi
}

ensure_private_dir() {
	try_ensure_private_dir "$1" || die "failed to prepare private directory: $1"
}

cleanup_llama_cpp() {
	if [ -n "${llama_stage_tmp:-}" ]; then
		rm -rf -- "$llama_stage_tmp" || true
	fi
}

acquire_build_lock() {
	cache_root=$1
	command -v flock >/dev/null 2>&1 || die "required command not found: flock"
	lock_file="$cache_root/build.lock"
	attempt=1
	while [ "$attempt" -le 5 ]; do
		if ! try_ensure_private_dir "$cache_root"; then
			attempt=$((attempt + 1))
			continue
		fi
		require_regular_or_absent "lock file" "$lock_file"
		old_umask=$(umask)
		umask 077
		if ! command exec 9>>"$lock_file"; then
			umask "$old_umask"
			require_dir_or_absent "cache dir" "$cache_root"
			require_regular_or_absent "lock file" "$lock_file"
			attempt=$((attempt + 1))
			continue
		fi
		umask "$old_umask"
		if ! flock -n 9; then
			exec 9>&-
			die "another llama-cpp build or removal is active: $lock_file"
		fi
		fd_id=$(stat -Lc '%d:%i' /proc/self/fd/9 2>/dev/null || true)
		path_id=$(stat -c '%d:%i' -- "$lock_file" 2>/dev/null || true)
		if [ -n "$fd_id" ] && [ "$fd_id" = "$path_id" ]; then
			return 0
		fi
		exec 9>&-
		attempt=$((attempt + 1))
	done
	die "failed to acquire stable lock: $lock_file"
}

run_isolated_git() {
	ceiling=$1
	shift
	env -u GIT_DIR -u GIT_WORK_TREE -u GIT_INDEX_FILE -u GIT_OBJECT_DIRECTORY \
		-u GIT_COMMON_DIR -u GIT_PREFIX \
		GIT_CEILING_DIRECTORIES="$ceiling" \
		GIT_HTTP_LOW_SPEED_LIMIT=1000 \
		GIT_HTTP_LOW_SPEED_TIME=30 \
		git "$@" 9>&-
}

resolve_latest_b_tag() {
	r_cache=$1
	r_url=$2
	if ! ls_out=$(run_isolated_git "$r_cache" ls-remote --tags -- "$r_url" 'refs/tags/b*'); then
		return 1
	fi
	picked=$(printf '%s\n' "$ls_out" | awk '
		$2 ~ /^refs\/tags\/b[0-9]+(\^\{\})?$/ {
			ref = $2
			peeled = sub(/\^\{\}$/, "", ref)
			tag = substr(ref, 11)
			n = substr(tag, 2) + 0
			if (length($1) == 40 && $1 ~ /^[0-9a-f]+$/) {
				if (peeled || !(tag in commits)) {
					commits[tag] = $1
				}
				if (!found || n > max) {
					found = 1
					max = n
					best_tag = tag
				}
			}
		}
		END {
			if (found && (best_tag in commits)) {
				printf "%s\t%s\n", commits[best_tag], best_tag
			}
		}
	')
	[ -n "$picked" ] || return 2
	printf '%s\n' "$picked"
}

sync_git_checkout() {
	s_cache=$1
	s_src=$2
	s_url=$3
	s_ref=$4
	if [ ! -d "$s_src/.git" ]; then
		mkdir -p -- "$s_src" || return 1
		run_isolated_git "$s_cache" init -q -- "$s_src" || return 1
	fi
	run_isolated_git "$s_cache" --git-dir="$s_src/.git" --work-tree="$s_src" \
		fetch --depth 1 --prune -- "$s_url" "$s_ref" || return 1
	run_isolated_git "$s_cache" --git-dir="$s_src/.git" --work-tree="$s_src" \
		checkout --force --detach FETCH_HEAD || return 1
	run_isolated_git "$s_cache" --git-dir="$s_src/.git" --work-tree="$s_src" \
		clean -ffdx || return 1
}

fetch_llama_cpp_source() {
	f_cache=$1
	f_src=$2
	f_url=$3
	f_ref=$4
	require_dir_or_absent "source dir" "$f_src"
	require_not_symlink "git dir" "$f_src/.git"
	reused_src=0
	if [ -d "$f_src/.git" ]; then
		if run_isolated_git "$f_cache" --git-dir="$f_src/.git" rev-parse --is-bare-repository >/dev/null 2>&1; then
			find "$f_src/.git" -type f -name '*.lock' -exec rm -f -- {} + || return 1
			reused_src=1
		else
			rm -rf -- "$f_src" || return 1
		fi
	else
		rm -rf -- "$f_src" || return 1
	fi
	if ! sync_git_checkout "$f_cache" "$f_src" "$f_url" "$f_ref"; then
		if [ "$reused_src" -eq 1 ]; then
			llama_stage_tmp=$(mktemp -d "$f_cache/.llama-src.XXXXXX") || return 1
			if sync_git_checkout "$f_cache" "$llama_stage_tmp" "$f_url" "$f_ref"; then
				if ! rm -rf -- "$f_src" || ! mv -T -- "$llama_stage_tmp" "$f_src"; then
					rm -rf -- "$llama_stage_tmp" || true
					llama_stage_tmp=''
					return 1
				fi
				llama_stage_tmp=''
			else
				rm -rf -- "$llama_stage_tmp" || true
				llama_stage_tmp=''
				return 1
			fi
		else
			return 1
		fi
	fi
}

source_full_commit() {
	run_isolated_git "$1" --git-dir="$2/.git" rev-parse --verify HEAD ||
		die "no commit in source: $2"
}

extract_build_number() {
	case "$1" in
		b[0-9]*)
			candidate=${1#b}
			case "$candidate" in
				'' | *[!0-9]*) ;;
				*) printf '%s\n' "$candidate" ;;
			esac
			;;
	esac
}

read_stamp_field() {
	stamp_file=$1
	field=$2
	[ -f "$stamp_file" ] || return 0
	awk -F '=' -v key="$field" '$1 == key { print substr($0, length(key) + 2); exit }' "$stamp_file"
}

write_build_stamp() {
	stamp_file=$1
	w_repo=$2
	w_mode=$3
	w_tag=$4
	w_commit=$5
	w_toolchain=$6
	require_regular_or_absent "build stamp" "$stamp_file"
	llama_stage_tmp=$(mktemp "$(dirname -- "$stamp_file")/.build.stamp.XXXXXX")
	{
		printf 'repo_url=%s\n' "$w_repo"
		printf 'ref_mode=%s\n' "$w_mode"
		printf 'tag=%s\n' "$w_tag"
		printf 'commit=%s\n' "$w_commit"
		printf 'toolchain_stamp=%s\n' "$w_toolchain"
	} >"$llama_stage_tmp"
	mv -fT -- "$llama_stage_tmp" "$stamp_file"
	llama_stage_tmp=''
}

verify_built_binary() {
	built_bin=$1
	[ ! -L "$built_bin" ] && [ -f "$built_bin" ] && [ -x "$built_bin" ] || return 1
	env -i PATH=/usr/bin:/bin "$built_bin" --version >/dev/null 2>&1 9>&- || return 1
	help_out=$(env -i PATH=/usr/bin:/bin "$built_bin" --help 2>&1 9>&-) || return 1
	printf '%s\n' "$help_out" | awk '
		/(^|[[:space:],])--no-webui([[:space:],]|$)/ { found = 1 }
		END { exit !found }
	' || return 1
	ldd_out=$(env -u LD_LIBRARY_PATH -u LD_PRELOAD ldd -- "$built_bin" 2>/dev/null 9>&-) || return 1
	bad_so=$(printf '%s\n' "$ldd_out" | awk '
		function bad_path(p) {
			if (p == "") return 1
			if (p ~ /\/\.\.\// || p ~ /\/\.\.$/) return 1
			if (p !~ /^\/(usr|lib|lib64|opt)\//) return 1
			return 0
		}
		/not found/ { print; next }
		/=>/ {
			rest = $0
			sub(/^.*=>[ \t]*/, "", rest)
			sub(/[ \t]*\(0x[0-9a-fA-F]+\)[ \t]*$/, "", rest)
			if (rest != "" && bad_path(rest)) print
			next
		}
		/^[ \t]*$/ { next }
		{
			rest = $0
			sub(/^[ \t]*/, "", rest)
			sub(/[ \t]*\(0x[0-9a-fA-F]+\)[ \t]*$/, "", rest)
			if (rest !~ /^linux-(vdso(32|64)?|gate)\.so(\.[0-9]+)*$/ && bad_path(rest)) print
		}
	') || return 1
	if [ -n "$bad_so" ]; then
		printf '%s\n' "$bad_so" >&2
		return 1
	fi
}

atomic_stage_bin() {
	built_bin=$1
	data_dir=$2
	ensure_private_dir "$data_dir"
	require_dir_or_absent "data bin dir" "$data_dir/bin"
	mkdir -p -- "$data_dir/bin"
	target_bin="$data_dir/bin/llama-server"
	require_regular_or_absent "staged binary" "$target_bin"
	if [ -f "$target_bin" ] && cmp -s -- "$built_bin" "$target_bin"; then
		chmod 0755 -- "$target_bin"
		return 0
	fi
	llama_stage_tmp=$(mktemp "$data_dir/bin/.llama-server.XXXXXX")
	cp -- "$built_bin" "$llama_stage_tmp"
	chmod 0755 -- "$llama_stage_tmp"
	mv -fT -- "$llama_stage_tmp" "$target_bin"
	llama_stage_tmp=''
}
