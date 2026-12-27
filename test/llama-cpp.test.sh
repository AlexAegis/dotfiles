#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=llama-cpp-helpers.sh
. "$(dirname -- "$0")/llama-cpp-helpers.sh"

bare="$scratch/upstream.git"
stubs="$scratch/stubs"
cuda_root="$scratch/cuda"
cmake_log="$scratch/cmake.log"
nvcc_log="$scratch/nvcc.log"
cache_home="$scratch/cache"
data_home="$scratch/data"
timelock_dir="$scratch/timelock"
mkdir -p "$cache_home" "$data_home" "$timelock_dir" || exit 1

make_upstream_repo "$bare"
create_toolchain_stubs "$stubs" "$cuda_root" "$cmake_log" "$nvcc_log"

# shellcheck disable=SC2329
run_user_step() {
	step=$1
	shift
	env PATH="$stubs:$cuda_root/bin:/usr/bin:/bin" \
		XDG_CACHE_HOME="$cache_home" \
		XDG_DATA_HOME="$data_home" \
		TIMELOCK_DIR="$timelock_dir" \
		LLAMA_CPP_REPO="file://$bare" \
		"$@" \
		sh "$llama_module/$step"
}

# shellcheck disable=SC2329
timelock_is_locked() {
	rc=0
	TIMELOCK_DIR="$timelock_dir" "$timelock_bin" llama_cpp || rc=$?
	[ "$rc" -eq 1 ]
}

# shellcheck disable=SC2329
timelock_is_unlocked() {
	TIMELOCK_DIR="$timelock_dir" "$timelock_bin" llama_cpp
}

# shellcheck disable=SC2329
run_u0_from_scratch() {
	(
		cd "$scratch" &&
			PATH="$stubs:$cuda_root/bin:/usr/bin:/bin" \
				XDG_CACHE_HOME="$cache_home" \
				XDG_DATA_HOME="$data_home" \
				TIMELOCK_DIR="$timelock_dir" \
				LLAMA_CPP_REPO="file://$bare" \
				LLAMA_CPP_FORCE_UPDATE=1 \
				sh "$llama_module/u0.user.sh"
	)
}

# shellcheck disable=SC2329
run_offline_user_step() {
	unlock_first=$1
	shift
	if [ "$unlock_first" -eq 1 ]; then
		TIMELOCK_DIR="$timelock_dir" "$timelock_bin" -u llama_cpp >/dev/null 2>&1 || true
	fi
	mv "$bare" "$bare.offline" || return 1
	status=0
	run_user_step 1.user.sh "$@" || status=$?
	mv "$bare.offline" "$bare" || return 1
	return "$status"
}

clear_logs() {
	: >"$cmake_log"
	: >"$nvcc_log"
}

clear_logs
expect_status 0 'first install resolves latest b-tag and builds llama-server' \
	run_user_step 1.user.sh
expect 'staged binary created' test -x "$data_home/llama-cpp/bin/llama-server"
expect 'configure uses LLAMA_BUILD_NUMBER=13500' \
	grep -qF -- '-DLLAMA_BUILD_NUMBER=13500' "$cmake_log"
expect 'configure sets LLAMA_BUILD_TOOLS=ON and disables prebuilt UI' \
	grep -qF -- '-DLLAMA_BUILD_TOOLS=ON -DLLAMA_BUILD_SERVER=ON' "$cmake_log"
expect 'configure disables prebuilt UI download' \
	grep -qF -- '-DLLAMA_USE_PREBUILT_UI=OFF' "$cmake_log"
expect 'configure enables GGML_CUDA_FA_ALL_QUANTS=ON' \
	grep -qF -- '-DGGML_CUDA_FA_ALL_QUANTS=ON' "$cmake_log"
expect 'configure sets trusted CUDA RPATH' \
	grep -qF -- '-DCMAKE_INSTALL_RPATH=/opt/cuda/lib64' "$cmake_log"
expect 'build runs only llama-server target' \
	grep -qF -- '--target llama-server' "$cmake_log"
expect 'version stderr is suppressed on stdout/stderr' output_lacks 'version: 1.2.0-dev'
expect 'stamp records tag b13500' \
	grep -qxF 'tag=b13500' "$cache_home/llama-cpp/build.stamp"
expect 'timelock set after default build' timelock_is_locked

clear_logs
expect_status 0 'second run skips under active timelock despite timelock -p exit 1' \
	run_user_step 1.user.sh
expect 'timelock skip prints status' output_has 'timelocked until'
expect 'timelock skip avoids cmake' test ! -s "$cmake_log"

clear_logs
expect_status 0 'LLAMA_CPP_FORCE_UPDATE=0 still respects timelock' \
	run_user_step 1.user.sh LLAMA_CPP_FORCE_UPDATE=0
expect 'FORCE_UPDATE=0 avoids cmake' test ! -s "$cmake_log"

clear_logs
expect_status 0 'LLAMA_CPP_FORCE_UPDATE=1 checks upstream and skips rebuild when commit matches' \
	run_user_step 1.user.sh LLAMA_CPP_FORCE_UPDATE=1
expect 'matching tag and commit avoids cmake' test ! -s "$cmake_log"

add_upstream_commit "$bare" b13501
clear_logs
expect_status 0 'u0.user.sh builds new upstream tag when forced from outside module dir' \
	run_u0_from_scratch
expect 'incremental build keeps build dir across tag update' \
	test -f "$cache_home/llama-cpp/build/kept-between-builds"
expect 'new tag passes LLAMA_BUILD_NUMBER=13501' \
	grep -qF -- '-DLLAMA_BUILD_NUMBER=13501' "$cmake_log"

clear_logs
rm -f "$cache_home/llama-cpp/build/kept-between-builds"
printf 'stale\n' >"$cache_home/llama-cpp/build/stale-object"
expect_status 0 'in-place compiler version bump wipes build dir even under active timelock' \
	run_user_step 1.user.sh STUB_CXX_VER=16.3.0
expect 'stale build dir wiped on toolchain upgrade' \
	test ! -e "$cache_home/llama-cpp/build/stale-object"
expect 'rebuild ran on toolchain upgrade' test -s "$cmake_log"

clear_logs
expect_status 0 'offline ls-remote failure warns and keeps installed binary' \
	run_offline_user_step 1 STUB_CXX_VER=16.3.0
expect 'offline warning printed' output_has 'keeping installed llama-server'

expect_status 1 'offline failure fails on matching repo when LLAMA_CPP_FORCE_UPDATE=1' \
	run_offline_user_step 0 STUB_CXX_VER=16.3.0 LLAMA_CPP_FORCE_UPDATE=1

add_upstream_commit "$bare" b13502 1
clear_logs
expect_status 0 'annotated b-tag peels to commit SHA and builds cleanly' \
	run_user_step 1.user.sh STUB_CXX_VER=16.3.0 LLAMA_CPP_FORCE_UPDATE=1
expect 'annotated tag configure used LLAMA_BUILD_NUMBER=13502' \
	grep -qF -- '-DLLAMA_BUILD_NUMBER=13502' "$cmake_log"

clear_logs
expect_status 0 'annotated b-tag fast-path skips rebuild when peeled commit matches stamp' \
	run_user_step 1.user.sh STUB_CXX_VER=16.3.0 LLAMA_CPP_FORCE_UPDATE=1
expect 'annotated tag fast-path avoided cmake' test ! -s "$cmake_log"

add_upstream_commit "$bare" ''
clear_logs
expect_status 0 'custom LLAMA_CPP_REF=main bypasses timelock and undefines build number' \
	run_user_step 1.user.sh STUB_CXX_VER=16.3.0 LLAMA_CPP_REF=main
expect 'custom ref passes -ULLAMA_BUILD_NUMBER' \
	grep -qF -- '-ULLAMA_BUILD_NUMBER' "$cmake_log"
expect 'custom ref writes ref_mode=custom' \
	grep -qxF 'ref_mode=custom' "$cache_home/llama-cpp/build.stamp"

clear_logs
expect_status 0 'repeat custom ref with unchanged commit skips cmake' \
	run_user_step 1.user.sh STUB_CXX_VER=16.3.0 LLAMA_CPP_REF=main
expect 'unchanged custom commit avoids cmake' test ! -s "$cmake_log"

git --git-dir="$bare" tag b13503 main || exit 1
clear_logs
expect_status 0 'switching from untagged main to b-tag on same commit rebuilds with build number' \
	run_user_step 1.user.sh STUB_CXX_VER=16.3.0
expect 'same-commit b-tag switch passes LLAMA_BUILD_NUMBER=13503' \
	grep -qF -- '-DLLAMA_BUILD_NUMBER=13503' "$cmake_log"
expect 'stamp returns to ref_mode=latest' \
	grep -qxF 'ref_mode=latest' "$cache_home/llama-cpp/build.stamp"

prev_commit=$(awk -F '=' '$1 == "commit" { print $2 }' "$cache_home/llama-cpp/build.stamp")
add_upstream_commit "$bare" ''
clear_logs
expect_status 0 'custom ref after latest rebuilds on newer commit' \
	run_user_step 1.user.sh STUB_CXX_VER=16.3.0 LLAMA_CPP_REF=main
expect 'newer commit triggered cmake rebuild' test -s "$cmake_log"
new_commit=$(awk -F '=' '$1 == "commit" { print $2 }' "$cache_home/llama-cpp/build.stamp")
expect 'stamp recorded new commit SHA' test "$new_commit" != "$prev_commit"
expect_status 1 'failing fetch on newly requested custom ref fails instead of keeping old binary' \
	run_user_step 1.user.sh STUB_CXX_VER=16.3.0 LLAMA_CPP_REF=nonexistent-ref

clear_logs
expect_status 0 'returning to default latest after custom ref does not take stale timelock fast-path' \
	run_user_step 1.user.sh STUB_CXX_VER=16.3.0
expect 'returning to latest after diverged custom ref ran cmake' test -s "$cmake_log"
expect 'stamp returns to ref_mode=latest again' \
	grep -qxF 'ref_mode=latest' "$cache_home/llama-cpp/build.stamp"

clear_logs
expect_status 0 'LLAMA_CPP_CUDA_ARCH=native probes nvcc with -arch=native' \
	run_user_step 1.user.sh STUB_CXX_VER=16.3.0 LLAMA_CPP_CUDA_ARCH=native
expect 'nvcc probe used -arch=native' grep -qF -- '-arch=native' "$nvcc_log"
expect 'cmake used CMAKE_CUDA_ARCHITECTURES=native' \
	grep -qF -- '-DCMAKE_CUDA_ARCHITECTURES=native' "$cmake_log"

clear_logs
expect_status 0 'explicit multi-arch list skips nvidia-smi and probes all arches' \
	run_user_step 1.user.sh STUB_CXX_VER=16.3.0 STUB_NVIDIA_FAIL=1 \
	LLAMA_CPP_CUDA_ARCH='89-real;120a-virtual'
expect 'nvcc probe tested 89-real as sm_89' \
	grep -qF -- '-gencode=arch=compute_89,code=sm_89' "$nvcc_log"
expect 'nvcc probe tested 120a-virtual as compute_120a' \
	grep -qF -- '-gencode=arch=compute_120a,code=compute_120a' "$nvcc_log"
expect 'cmake received full explicit arch list' \
	grep -qF -- '-DCMAKE_CUDA_ARCHITECTURES=89-real;120a-virtual' "$cmake_log"

expect_status 1 'chained invalid arch suffix 120-virtual-real is rejected' \
	run_user_step 1.user.sh STUB_CXX_VER=16.3.0 LLAMA_CPP_CUDA_ARCH='120-virtual-real'

clear_logs
expect_status 0 'multi-GPU nvidia-smi caps sort numerically to ascending arch list' \
	run_user_step 1.user.sh STUB_CXX_VER=16.3.0 \
	STUB_NVIDIA_CAPS="$(printf '12.0\n8.9\n12.0')"
expect 'multi-GPU cmake arch list is sorted 89;120a' \
	grep -qF -- '-DCMAKE_CUDA_ARCHITECTURES=89;120a' "$cmake_log"
expect 'multi-GPU nvcc probe tested both 89 and 120a' \
	grep -qF -- '-gencode=arch=compute_89,code=sm_89 -gencode=arch=compute_120a,code=sm_120a' "$nvcc_log"

expect_status 1 'nvcc probe failure names CUDAHOSTCXX and LLAMA_CPP_CUDA_ARCH' \
	run_user_step 1.user.sh STUB_NVCC_FAIL=1
expect 'probe error names CUDAHOSTCXX' output_has 'CUDAHOSTCXX'
expect 'probe error names LLAMA_CPP_CUDA_ARCH' output_has 'LLAMA_CPP_CUDA_ARCH'

expect_status 1 'untrusted cuda_lib RPATH is rejected' \
	run_user_step 1.user.sh STUB_CUDA_LIB_RESOLVED='/tmp/untrusted/lib64'

expect_status 1 'bad ldd library path outside OS/opt fails verification' \
	run_user_step 1.user.sh STUB_CXX_VER=16.4.0 \
	STUB_LDD_OUT='	libbad.so => /tmp/evil/libbad.so (0x1)'

expect_status 1 'relative ldd library path fails verification' \
	run_user_step 1.user.sh STUB_CXX_VER=16.4.1 \
	STUB_LDD_OUT='	librel.so => ./librel.so (0x1)'

expect_status 1 'direct relative ldd entry without => fails verification' \
	run_user_step 1.user.sh STUB_CXX_VER=16.4.2 \
	STUB_LDD_OUT='	./librel.so (0x1)'

expect_status 1 'spoofed linux-vdso prefix path fails verification' \
	run_user_step 1.user.sh STUB_CXX_VER=16.4.3 \
	STUB_LDD_OUT='	linux-vdso.so.1/../../tmp/evil.so (0x1)'

expect_status 1 'binary listing only --no-webui-mcp-proxy fails --no-webui check' \
	run_user_step 1.user.sh STUB_CXX_VER=16.5.0 STUB_OMIT_NO_WEBUI=1

expect_status 1 'binary with non-zero --help fails verification' \
	run_user_step 1.user.sh STUB_CXX_VER=16.6.0 STUB_HELP_FAIL=1

expect_status 1 'flock contention blocks 1.user.sh' \
	flock "$cache_home/llama-cpp/build.lock" \
	env PATH="$stubs:$cuda_root/bin:/usr/bin:/bin" \
	XDG_CACHE_HOME="$cache_home" XDG_DATA_HOME="$data_home" \
	TIMELOCK_DIR="$timelock_dir" LLAMA_CPP_REPO="file://$bare" \
	sh "$llama_module/1.user.sh"

expect_status 1 'flock contention blocks r1.user.sh' \
	flock "$cache_home/llama-cpp/build.lock" \
	env PATH="$stubs:$cuda_root/bin:/usr/bin:/bin" \
	XDG_CACHE_HOME="$cache_home" XDG_DATA_HOME="$data_home" \
	TIMELOCK_DIR="$timelock_dir" \
	sh "$llama_module/r1.user.sh"

mkdir -p "$data_home/neighbour" "$cache_home/neighbour" || exit 1
expect_status 0 'r1.user.sh cleans module data, cache and timelock' \
	run_user_step r1.user.sh
expect 'module data dir removed' test ! -e "$data_home/llama-cpp"
expect 'module cache dir removed' test ! -e "$cache_home/llama-cpp"
expect 'neighbour data kept' test -d "$data_home/neighbour"
expect 'neighbour cache kept' test -d "$cache_home/neighbour"
expect 'timelock unlocked by r1.user.sh' timelock_is_unlocked

ln -s "$data_home/neighbour" "$data_home/llama-cpp"
expect_status 1 '1.user.sh refuses symlinked data dir' run_user_step 1.user.sh
expect_status 1 'r1.user.sh refuses symlinked data dir' run_user_step r1.user.sh
expect 'symlink target neighbour untouched' test -d "$data_home/neighbour"
rm -f "$data_home/llama-cpp"

finish_tests
