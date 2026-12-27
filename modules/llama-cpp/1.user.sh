#!/bin/sh
set -eu

script_dir=$(dirname -- "$0")
case "$script_dir" in
	/*) module_dir=$(CDPATH='' cd -- "$script_dir" && pwd) ;;
	*) module_dir=$(CDPATH='' cd -- "./$script_dir" && pwd) ;;
esac

# shellcheck source=modules/llama-cpp/resources/lib.sh
. "$module_dir/resources/lib.sh"
# shellcheck source=modules/llama-cpp/resources/cuda.sh
. "$module_dir/resources/cuda.sh"

llama_stage_tmp=''
trap 'trap "" HUP INT TERM; cleanup_llama_cpp' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

cache_home=$(resolve_xdg_dir "${XDG_CACHE_HOME:-}" XDG_CACHE_HOME "${HOME:-}" .cache)
data_home=$(resolve_xdg_dir "${XDG_DATA_HOME:-}" XDG_DATA_HOME "${HOME:-}" .local/share)
require_not_symlink "XDG_CACHE_HOME" "$cache_home"
require_not_symlink "XDG_DATA_HOME" "$data_home"

cache_root="$cache_home/llama-cpp"
data_dir="$data_home/llama-cpp"
require_dir_or_absent "cache dir" "$cache_root"
require_dir_or_absent "data dir" "$data_dir"
require_dir_or_absent "data bin dir" "$data_dir/bin"

for req in git cmake ninja ldd cmp sha256sum awk; do
	command -v "$req" >/dev/null 2>&1 || die "required command not found: $req"
done

acquire_build_lock "$cache_root"

gpu_probe=$(probe_gpu_arch)
cuda_arch=$(printf '%s\n' "$gpu_probe" | cut -f 1)
gpu_caps=$(printf '%s\n' "$gpu_probe" | cut -f 2)

nvcc_real=$(find_nvcc_bin)
cuda_root=$(dirname -- "$(dirname -- "$nvcc_real")")
cuda_lib=$(find_cuda_lib "$cuda_root")
nvcc_version=$("$nvcc_real" --version 2>&1 9>&- | tr '\n' ' ')

compilers=$(probe_cuda_host_compilers "$nvcc_real" "$cache_root" "$cuda_arch")
c_compiler=$(printf '%s\n' "$compilers" | cut -f 1)
cxx_compiler=$(printf '%s\n' "$compilers" | cut -f 2)
c_version=$("$c_compiler" --version 2>&1 9>&- | sed -n '1p')
cxx_version=$("$cxx_compiler" --version 2>&1 9>&- | sed -n '1p')

toolchain_stamp=$(printf '%s\n%s\n%s\n%s\n%s\n%s\n%s\n%s\n%s\n%s\n' \
	"$nvcc_real" "$nvcc_version" "$c_compiler" "$c_version" \
	"$cxx_compiler" "$cxx_version" "$cuda_arch" "$gpu_caps" \
	"$cuda_lib" "$CMAKE_FLAGS_VERSION" |
	sha256sum | awk '{ print $1 }')

staged_bin="$data_dir/bin/llama-server"
require_regular_or_absent "staged binary" "$staged_bin"
staged_ok=0
if [ -f "$staged_bin" ] && verify_built_binary "$staged_bin"; then
	staged_ok=1
fi

stamp_file="$cache_root/build.stamp"
require_regular_or_absent "build stamp" "$stamp_file"
stamp_repo=$(read_stamp_field "$stamp_file" repo_url)
stamp_mode=$(read_stamp_field "$stamp_file" ref_mode)
stamp_tag=$(read_stamp_field "$stamp_file" tag)
stamp_commit=$(read_stamp_field "$stamp_file" commit)
stamp_toolchain=$(read_stamp_field "$stamp_file" toolchain_stamp)

repo_url=${LLAMA_CPP_REPO:-https://github.com/ggml-org/llama.cpp.git}
force_update=${LLAMA_CPP_FORCE_UPDATE:-0}
cadence=${LLAMA_CPP_TIMELOCK_CADENCE:-day}
has_timelock=0
if command -v timelock >/dev/null 2>&1; then
	has_timelock=1
fi

if [ -z "${LLAMA_CPP_REF:-}" ]; then
	ref_mode=latest
	if [ "$staged_ok" -eq 1 ] && [ "$stamp_toolchain" = "$toolchain_stamp" ] &&
		[ "$stamp_repo" = "$repo_url" ] && [ "$stamp_mode" = latest ] &&
		[ "$force_update" != 1 ] && [ "$has_timelock" -eq 1 ] &&
		! timelock llama_cpp 9>&-; then
		unlock_at=$(timelock -p llama_cpp 9>&- || true)
		warn "up to date (timelocked until ${unlock_at:-later})"
		exit 0
	fi
	ls_status=0
	latest=$(resolve_latest_b_tag "$cache_root" "$repo_url") || ls_status=$?
	if [ "$ls_status" -ne 0 ]; then
		if [ "$ls_status" -eq 1 ] && [ "$staged_ok" -eq 1 ] &&
			[ "$stamp_toolchain" = "$toolchain_stamp" ] &&
			[ "$stamp_repo" = "$repo_url" ] && [ "$stamp_mode" = latest ] &&
			[ "$force_update" != 1 ]; then
			warn "failed to query upstream tags; keeping installed llama-server"
			exit 0
		fi
		if [ "$ls_status" -eq 2 ]; then
			die "no b<number> release tags found in $repo_url (set LLAMA_CPP_REF)"
		fi
		die "failed to query upstream tags from $repo_url"
	fi
	remote_commit=$(printf '%s\n' "$latest" | cut -f 1)
	target_ref=$(printf '%s\n' "$latest" | cut -f 2)
	if [ "$staged_ok" -eq 1 ] && [ "$stamp_toolchain" = "$toolchain_stamp" ] &&
		[ "$stamp_repo" = "$repo_url" ] && [ "$stamp_mode" = latest ] &&
		[ "$stamp_tag" = "$target_ref" ] && [ "$stamp_commit" = "$remote_commit" ]; then
		if [ "$has_timelock" -eq 1 ]; then
			timelock -f llama_cpp "$cadence" 9>&-
		fi
		exit 0
	fi
	fetch_ref="refs/tags/$target_ref"
else
	ref_mode=custom
	target_ref=$LLAMA_CPP_REF
	fetch_ref=$LLAMA_CPP_REF
fi

src_dir="$cache_root/src"
if ! fetch_llama_cpp_source "$cache_root" "$src_dir" "$repo_url" "$fetch_ref"; then
	can_keep=0
	if [ "$staged_ok" -eq 1 ] && [ "$stamp_toolchain" = "$toolchain_stamp" ] &&
		[ "$stamp_repo" = "$repo_url" ] && [ "$force_update" != 1 ]; then
		if [ "$ref_mode" = latest ] && [ "$stamp_mode" = latest ]; then
			can_keep=1
		elif [ "$ref_mode" = custom ] &&
			{ [ "$target_ref" = "$stamp_tag" ] || [ "$target_ref" = "$stamp_commit" ]; }; then
			can_keep=1
		fi
	fi
	if [ "$can_keep" -eq 1 ]; then
		warn "failed to fetch $target_ref from $repo_url; keeping installed llama-server"
		exit 0
	fi
	die "failed to fetch $target_ref from $repo_url"
fi

full_commit=$(source_full_commit "$cache_root" "$src_dir")
short_commit=$(printf '%s\n' "$full_commit" | cut -c1-10)
build_number=$(extract_build_number "$target_ref")
stamp_build_number=$(extract_build_number "$stamp_tag")

if [ "$staged_ok" -eq 1 ] && [ "$stamp_toolchain" = "$toolchain_stamp" ] &&
	[ "$stamp_repo" = "$repo_url" ] && [ "$stamp_commit" = "$full_commit" ] &&
	[ -n "$stamp_tag" ] && [ "$stamp_build_number" = "$build_number" ]; then
	write_build_stamp "$stamp_file" "$repo_url" "$ref_mode" "$target_ref" "$full_commit" "$toolchain_stamp"
	if [ "$ref_mode" = latest ] && [ "$has_timelock" -eq 1 ]; then
		timelock -f llama_cpp "$cadence" 9>&-
	fi
	exit 0
fi

build_dir="$cache_root/build"
build_llama_server "$src_dir" "$build_dir" "$cuda_arch" "$nvcc_real" "$cuda_root" \
	"$cuda_lib" "$c_compiler" "$cxx_compiler" "$short_commit" "$build_number" \
	"$toolchain_stamp"

built_bin="$build_dir/bin/llama-server"
verify_built_binary "$built_bin" || die "built llama-server failed verification: $built_bin"
atomic_stage_bin "$built_bin" "$data_dir"
write_build_stamp "$stamp_file" "$repo_url" "$ref_mode" "$target_ref" "$full_commit" "$toolchain_stamp"

if [ "$ref_mode" = latest ] && [ "$has_timelock" -eq 1 ]; then
	timelock -f llama_cpp "$cadence" 9>&-
fi
