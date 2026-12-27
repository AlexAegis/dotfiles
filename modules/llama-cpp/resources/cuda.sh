#!/bin/sh

# shellcheck disable=SC2034
CMAKE_FLAGS_VERSION=1

validate_cuda_arch_list() {
	raw=$1
	case "$raw" in
		'' | ';'* | *';' | *';;'*) return 1 ;;
	esac
	had_ifs=0
	old_ifs=''
	if [ "${IFS+set}" = set ]; then
		had_ifs=1
		old_ifs=$IFS
	fi
	case $- in
		*f*) had_noglob=1 ;;
		*) had_noglob=0 ;;
	esac
	IFS=';'
	set -f
	# shellcheck disable=SC2086
	set -- $raw
	if [ "$had_noglob" -eq 0 ]; then
		set +f
	fi
	if [ "$had_ifs" -eq 1 ]; then
		IFS=$old_ifs
	else
		unset IFS
	fi
	[ "$#" -gt 0 ] || return 1
	for item in "$@"; do
		case "$item" in
			*-real) base=${item%-real} ;;
			*-virtual) base=${item%-virtual} ;;
			*) base=$item ;;
		esac
		base=${base%a}
		case "$base" in
			[0-9][0-9] | [0-9][0-9][0-9]) ;;
			*) return 1 ;;
		esac
	done
	return 0
}

map_compute_cap_to_arch() {
	case "$1" in
		12.1) printf '121a\n' ;;
		12.0) printf '120a\n' ;;
		10.0) printf '100a\n' ;;
		9.0) printf '90a\n' ;;
		*.*)
			major=${1%.*}
			minor=${1#*.}
			case "$major:$minor" in
				*[!0-9]*:* | *:*[!0-9]* | :* | *:) return 1 ;;
			esac
			[ "$major" -ge 6 ] || return 1
			[ "${#minor}" -eq 1 ] || return 1
			printf '%s%s\n' "$major" "$minor"
			;;
		*) return 1 ;;
	esac
}

query_gpu_caps() {
	command -v nvidia-smi >/dev/null 2>&1 || die "nvidia-smi not found; install NVIDIA drivers before building llama-server"
	gpu_ids=''
	if [ -n "${CUDA_VISIBLE_DEVICES:-}" ]; then
		case "$CUDA_VISIBLE_DEVICES" in
			*[!0-9,]* | ,* | *, | *,,*) ;;
			*) gpu_ids=$CUDA_VISIBLE_DEVICES ;;
		esac
	fi
	if [ -n "$gpu_ids" ]; then
		smi_out=$(nvidia-smi -i "$gpu_ids" --query-gpu=compute_cap --format=csv,noheader,nounits 2>/dev/null 9>&-) ||
			die "nvidia-smi failed to report GPU info"
	else
		smi_out=$(nvidia-smi --query-gpu=compute_cap --format=csv,noheader,nounits 2>/dev/null 9>&-) ||
			die "nvidia-smi failed to report GPU info"
	fi
	caps=$(printf '%s\n' "$smi_out" |
		awk '{ gsub(/^[ \t]+|[ \t]+$/, ""); if ($0 != "") print }' |
		LC_ALL=C sort -t . -k 1,1n -k 2,2n -u)
	[ -n "$caps" ] || die "nvidia-smi reported no GPUs"
	printf '%s\n' "$caps"
}

probe_gpu_arch() {
	if [ -n "${LLAMA_CPP_CUDA_ARCH:-}" ] && [ "$LLAMA_CPP_CUDA_ARCH" != auto ] && [ "$LLAMA_CPP_CUDA_ARCH" != native ]; then
		validate_cuda_arch_list "$LLAMA_CPP_CUDA_ARCH" || die "invalid LLAMA_CPP_CUDA_ARCH: $LLAMA_CPP_CUDA_ARCH"
		printf '%s\texplicit\n' "$LLAMA_CPP_CUDA_ARCH"
		return 0
	fi
	caps_lines=$(query_gpu_caps)
	caps_joined=$(printf '%s\n' "$caps_lines" | tr '\n' ',' | sed 's/,$//')
	if [ "${LLAMA_CPP_CUDA_ARCH:-}" = native ]; then
		printf 'native\t%s\n' "$caps_joined"
		return 0
	fi
	arches=''
	while IFS= read -r cap; do
		[ -n "$cap" ] || continue
		mapped=$(map_compute_cap_to_arch "$cap") || die "unsupported GPU compute capability: $cap"
		case ";$arches;" in
			*";$mapped;"*) ;;
			*) arches="${arches:+$arches;}$mapped" ;;
		esac
	done <<EOF
$caps_lines
EOF
	[ -n "$arches" ] || die "failed to resolve CUDA architectures"
	printf '%s\t%s\n' "$arches" "$caps_joined"
}

find_nvcc_bin() {
	if [ -n "${CMAKE_CUDA_COMPILER:-}" ]; then
		[ -f "$CMAKE_CUDA_COMPILER" ] && [ -x "$CMAKE_CUDA_COMPILER" ] ||
			die "invalid CMAKE_CUDA_COMPILER: $CMAKE_CUDA_COMPILER"
		readlink -f -- "$CMAKE_CUDA_COMPILER" 2>/dev/null || printf '%s\n' "$CMAKE_CUDA_COMPILER"
		return 0
	fi
	if cand=$(command -v nvcc 2>/dev/null) && [ -f "$cand" ] && [ -x "$cand" ]; then
		readlink -f -- "$cand" 2>/dev/null || printf '%s\n' "$cand"
		return 0
	fi
	for cand in /opt/cuda/bin/nvcc /usr/local/cuda/bin/nvcc; do
		if [ -f "$cand" ] && [ -x "$cand" ]; then
			readlink -f -- "$cand" 2>/dev/null || printf '%s\n' "$cand"
			return 0
		fi
	done
	die "nvcc not found; install cuda or set CMAKE_CUDA_COMPILER"
}

find_cuda_lib() {
	cuda_root=$1
	nl=$(printf '\nX')
	nl=${nl%X}
	for cand in "$cuda_root/lib64" "$cuda_root/targets/x86_64-linux/lib" "$cuda_root/lib"; do
		if [ -d "$cand" ]; then
			resolved=$(readlink -f -- "$cand" 2>/dev/null) || continue
			case "$resolved" in
				*"$nl"* | *:* | *';'* | */../* | */.. | '') continue ;;
			esac
			if printf '%s\n' "$resolved" | LC_ALL=C grep -q '[[:cntrl:]]'; then
				continue
			fi
			case "$resolved" in
				/usr/* | /lib/* | /lib64/* | /opt/*)
					printf '%s\n' "$resolved"
					return 0
					;;
			esac
		fi
	done
	die "trusted CUDA library directory not found under $cuda_root"
}

derive_c_compiler() {
	base=$(basename -- "$1")
	dir=$(dirname -- "$1")
	case "$base" in
		g++*) c_base="gcc${base#g++}" ;;
		clang++*) c_base="clang${base#clang++}" ;;
		*) c_base=cc ;;
	esac
	if [ -f "$dir/$c_base" ] && [ -x "$dir/$c_base" ]; then
		printf '%s/%s\n' "$dir" "$c_base"
	elif found=$(command -v "$c_base" 2>/dev/null) && [ -f "$found" ] && [ -x "$found" ]; then
		printf '%s\n' "$found"
	elif found=$(command -v cc 2>/dev/null) && [ -f "$found" ] && [ -x "$found" ]; then
		printf '%s\n' "$found"
	else
		die "no C compiler found matching $1"
	fi
}

probe_cuda_host_compilers() {
	nvcc_real=$1
	probe_root=$2
	cuda_arch=$3
	(
		probe_dir=''
		trap 'trap "" HUP INT TERM; [ -z "$probe_dir" ] || rm -rf -- "$probe_dir"' EXIT
		trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM
		probe_dir=$(mktemp -d "$probe_root/.nvcc-probe.XXXXXX")
		printf '__global__ void probe_k(int *x) { *x = 1; }\n' >"$probe_dir/probe.cu"
		last_err=''
		try_cxx() {
			cxx_cand=$1
			cxx_path=$(command -v "$cxx_cand" 2>/dev/null || true)
			[ -n "$cxx_path" ] && [ -f "$cxx_path" ] && [ -x "$cxx_path" ] || return 1
			if [ "$cuda_arch" = native ]; then
				set -- -arch=native
			else
				set --
				remaining=$cuda_arch
				while [ -n "$remaining" ]; do
					item=${remaining%%;*}
					if [ "$item" = "$remaining" ]; then
						remaining=''
					else
						remaining=${remaining#*;}
					fi
					case "$item" in
						*-virtual)
							arch_id=${item%-virtual}
							set -- "$@" "-gencode=arch=compute_${arch_id},code=compute_${arch_id}"
							;;
						*-real)
							arch_id=${item%-real}
							set -- "$@" "-gencode=arch=compute_${arch_id},code=sm_${arch_id}"
							;;
						*)
							set -- "$@" "-gencode=arch=compute_${item},code=sm_${item}"
							;;
					esac
				done
			fi
			if "$nvcc_real" -ccbin "$cxx_path" -std=c++17 "$@" \
				-c "$probe_dir/probe.cu" -o "$probe_dir/probe.o" >"$probe_dir/err" 2>&1 9>&-; then
				found_cxx=$cxx_path
				return 0
			fi
			last_err=$(cat "$probe_dir/err" 2>/dev/null || true)
			return 1
		}
		found_cxx=''
		if [ -n "${CUDAHOSTCXX:-}" ]; then
			try_cxx "$CUDAHOSTCXX" || {
				[ -z "$last_err" ] || printf '%s\n' "$last_err" >&2
				die "CUDAHOSTCXX '$CUDAHOSTCXX' rejected by $nvcc_real (check CUDAHOSTCXX or LLAMA_CPP_CUDA_ARCH)"
			}
		elif [ -n "${CXX:-}" ]; then
			try_cxx "$CXX" || {
				[ -z "$last_err" ] || printf '%s\n' "$last_err" >&2
				die "CXX '$CXX' rejected by $nvcc_real (check CUDAHOSTCXX or LLAMA_CPP_CUDA_ARCH)"
			}
		else
			for cand in c++ g++ g++-16 g++-15 g++-14 g++-13 g++-12; do
				if try_cxx "$cand"; then
					break
				fi
			done
		fi
		if [ -z "$found_cxx" ]; then
			[ -z "$last_err" ] || printf '%s\n' "$last_err" >&2
			die "no C++17 host compiler accepted by $nvcc_real (set CUDAHOSTCXX or LLAMA_CPP_CUDA_ARCH)"
		fi
		found_c=$(derive_c_compiler "$found_cxx")
		printf '%s\t%s\n' "$found_c" "$found_cxx"
	)
}

compute_build_jobs() {
	cpus=$(nproc 2>/dev/null || printf '2\n')
	case "$cpus" in
		'' | *[!0-9]*) cpus=2 ;;
	esac
	jobs=$cpus
	if [ "$jobs" -gt 6 ]; then
		jobs=6
	fi
	if [ -r /proc/meminfo ]; then
		avail_kib=$(awk '$1 == "MemAvailable:" { print $2; exit }' /proc/meminfo 2>/dev/null || true)
		case "$avail_kib" in
			'' | *[!0-9]*) ;;
			*)
				mem_jobs=$((avail_kib / 2097152))
				[ "$mem_jobs" -ge 1 ] || mem_jobs=1
				[ "$mem_jobs" -ge "$jobs" ] || jobs=$mem_jobs
				;;
		esac
	fi
	[ "$jobs" -ge 1 ] || jobs=1
	printf '%s\n' "$jobs"
}

cmake_cache_value() {
	awk -F '=' -v key="$2" 'index($1, key ":") == 1 { print substr($0, index($0, "=") + 1); exit }' "$1"
}

build_llama_server() {
	src_dir=$1
	build_dir=$2
	cuda_arch=$3
	nvcc_real=$4
	cuda_root=$5
	cuda_lib=$6
	c_compiler=$7
	cxx_compiler=$8
	short_commit=$9
	shift 9
	build_number=$1
	toolchain_stamp=$2

	require_dir_or_absent "build dir" "$build_dir"
	if [ -f "$build_dir/CMakeCache.txt" ]; then
		c_home=$(cmake_cache_value "$build_dir/CMakeCache.txt" CMAKE_HOME_DIRECTORY)
		c_stamp=$(cat "$build_dir/.toolchain-stamp" 2>/dev/null || true)
		if [ "$c_home" != "$src_dir" ] || [ "$c_stamp" != "$toolchain_stamp" ]; then
			rm -rf -- "$build_dir"
		fi
	fi

	if [ -n "$build_number" ]; then
		build_number_arg="-DLLAMA_BUILD_NUMBER=$build_number"
	else
		build_number_arg="-ULLAMA_BUILD_NUMBER"
	fi

	cmake -S "$src_dir" -B "$build_dir" -G Ninja \
		-DCMAKE_BUILD_TYPE=Release \
		-DBUILD_SHARED_LIBS=OFF \
		-DGGML_BACKEND_DL=OFF \
		-DGGML_CUDA=ON \
		-DGGML_CUDA_FA_ALL_QUANTS=ON \
		-DGGML_NATIVE=ON \
		-DLLAMA_BUILD_TOOLS=ON \
		-DLLAMA_BUILD_SERVER=ON \
		-DLLAMA_BUILD_TESTS=OFF \
		-DLLAMA_BUILD_EXAMPLES=OFF \
		-DLLAMA_BUILD_APP=OFF \
		-DLLAMA_BUILD_UI=OFF \
		-DLLAMA_USE_PREBUILT_UI=OFF \
		-DLLAMA_OPENSSL=ON \
		-DCMAKE_BUILD_WITH_INSTALL_RPATH=ON \
		-DCMAKE_INSTALL_RPATH="$cuda_lib" \
		-DCMAKE_CUDA_COMPILER="$nvcc_real" \
		-DCUDAToolkit_ROOT="$cuda_root" \
		-DCMAKE_C_COMPILER="$c_compiler" \
		-DCMAKE_CXX_COMPILER="$cxx_compiler" \
		-DCMAKE_CUDA_HOST_COMPILER="$cxx_compiler" \
		-DCMAKE_CUDA_ARCHITECTURES="$cuda_arch" \
		-DLLAMA_BUILD_COMMIT="$short_commit" \
		"$build_number_arg" 9>&-

	printf '%s\n' "$toolchain_stamp" >"$build_dir/.toolchain-stamp"
	jobs=$(compute_build_jobs)
	cmake --build "$build_dir" --target llama-server -j "$jobs" 9>&-
}
