# shellcheck shell=sh
# shellcheck disable=SC2034

repo_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd) || exit 1
llama_module="$repo_root/modules/llama-cpp"
timelock_bin="$repo_root/modules/sys/XDG_BIN_HOME.sys/timelock"
failures=0

scratch=$(mktemp -d) && scratch=$(cd -P -- "$scratch" && pwd -P) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${scratch:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

command_output="$scratch/command-output"
mkdir -p "$scratch/home" || exit 1

env | sed -n 's/^\(GIT_[A-Za-z0-9_]*\)=.*/\1/p' >"$scratch/git-vars" || exit 1
while IFS= read -r git_var; do
	unset "$git_var"
done <"$scratch/git-vars"
unset CDPATH LLAMA_CPP_REPO LLAMA_CPP_REF LLAMA_CPP_CUDA_ARCH \
	LLAMA_CPP_FORCE_UPDATE LLAMA_CPP_TIMELOCK_CADENCE \
	CMAKE_CUDA_COMPILER CUDAHOSTCXX CXX CUDA_VISIBLE_DEVICES

HOME="$scratch/home"
XDG_CONFIG_HOME="$scratch/home/.config"
GIT_CONFIG_GLOBAL="$HOME/.gitconfig"
GIT_CONFIG_NOSYSTEM=1
export HOME XDG_CONFIG_HOME GIT_CONFIG_GLOBAL GIT_CONFIG_NOSYSTEM

cat >"$HOME/.gitconfig" <<'EOF' || exit 1
[user]
	name = test
	email = test@example.invalid
[init]
	defaultBranch = main
[commit]
	gpgsign = false
[tag]
	gpgsign = false
[protocol "file"]
	allow = always
EOF

pass() {
	printf 'ok: %s\n' "$1"
}

fail() {
	printf 'FAIL: %s\n' "$1"
	failures=$((failures + 1))
}

expect() {
	expectation=$1
	shift
	if "$@"; then
		pass "$expectation"
	else
		fail "$expectation"
	fi
}

expect_status() {
	wanted_status=$1
	expectation=$2
	shift 2
	actual_status=0
	"$@" >"$command_output" 2>&1 || actual_status=$?
	if [ "$actual_status" -eq "$wanted_status" ]; then
		pass "$expectation"
	else
		fail "$expectation (status $actual_status, expected $wanted_status)"
		sed 's/^/    /' "$command_output"
	fi
}

expect_text() {
	if [ "$2" = "$3" ]; then
		pass "$1"
	else
		fail "$1"
		printf '    expected: %s\n    got: %s\n' "$2" "$3"
	fi
}

output_has() {
	grep -qF -- "$1" "$command_output"
}

output_lacks() {
	! grep -qF -- "$1" "$command_output"
}

make_upstream_repo() {
	bare=$1
	work="$scratch/upstream-work"
	upstream_commit_seq=0
	rm -rf -- "$bare" "$work"
	git init -q --bare "$bare" || exit 1
	git init -q "$work" || exit 1
	printf 'v1\n' >"$work/CMakeLists.txt"
	git -C "$work" add CMakeLists.txt || exit 1
	git -C "$work" commit -q -m 'init' || exit 1
	git -C "$work" tag b13400 || exit 1
	printf 'v2\n' >"$work/CMakeLists.txt"
	git -C "$work" add CMakeLists.txt || exit 1
	git -C "$work" commit -q -m 'second' || exit 1
	git -C "$work" tag b13500 || exit 1
	git -C "$work" tag v1.2.0 || exit 1
	git -C "$work" push -q "$bare" main --tags || exit 1
}

add_upstream_commit() {
	bare=$1
	tag_name=$2
	annotated=${3:-0}
	work="$scratch/upstream-work"
	upstream_commit_seq=$((upstream_commit_seq + 1))
	printf '%s:%s\n' "$upstream_commit_seq" "$tag_name" >"$work/CMakeLists.txt"
	git -C "$work" add CMakeLists.txt || exit 1
	git -C "$work" commit -q -m "release ${tag_name:-commit-$upstream_commit_seq}" || exit 1
	if [ -n "$tag_name" ]; then
		if [ "$annotated" -eq 1 ]; then
			git -C "$work" tag -a -m "annotated $tag_name" "$tag_name" || exit 1
		else
			git -C "$work" tag "$tag_name" || exit 1
		fi
		git -C "$work" push -q "$bare" main "refs/tags/$tag_name" || exit 1
	else
		git -C "$work" push -q "$bare" main || exit 1
	fi
}

create_toolchain_stubs() {
	stubs=$1
	cuda_root=$2
	cmake_log=$3
	nvcc_log=$4
	mkdir -p "$stubs" "$cuda_root/bin" "$cuda_root/lib64" || exit 1

	cat >"$stubs/nvidia-smi" <<'EOF' || exit 1
#!/bin/sh
if [ "${STUB_NVIDIA_FAIL:-0}" = 1 ]; then
	exit 1
fi
printf '%s\n' "${STUB_NVIDIA_CAPS:-12.0}"
EOF

	cat >"$cuda_root/bin/nvcc" <<EOF || exit 1
#!/bin/sh
printf '%s\n' "\$*" >>"$nvcc_log"
if [ "\${1:-}" = --version ]; then
	printf 'Cuda compilation tools, release %s\n' "\${STUB_NVCC_VER:-13.5}"
	exit 0
fi
if [ "\${STUB_NVCC_FAIL:-0}" = 1 ]; then
	printf 'nvcc fatal: unsupported arch or compiler\n' >&2
	exit 1
fi
out=''
while [ "\$#" -gt 0 ]; do
	if [ "\$1" = -o ]; then
		shift
		out=\$1
	fi
	shift
done
[ -z "\$out" ] || : >"\$out"
EOF

	cat >"$stubs/g++" <<'EOF' || exit 1
#!/bin/sh
printf 'g++ (GCC) %s\n' "${STUB_CXX_VER:-16.2.1}"
EOF
	cat >"$stubs/gcc" <<'EOF' || exit 1
#!/bin/sh
printf 'gcc (GCC) %s\n' "${STUB_CXX_VER:-16.2.1}"
EOF
	ln -sf "$stubs/g++" "$stubs/c++"
	ln -sf "$stubs/gcc" "$stubs/cc"

	cat >"$stubs/readlink" <<EOF || exit 1
#!/bin/sh
for arg in "\$@"; do
	if [ "\$arg" = "$cuda_root/lib64" ]; then
		printf '%s\n' "\${STUB_CUDA_LIB_RESOLVED:-/opt/cuda/lib64}"
		exit 0
	fi
done
exec /usr/bin/readlink "\$@"
EOF

	cat >"$stubs/ninja" <<'EOF' || exit 1
#!/bin/sh
exit 0
EOF

	cat >"$stubs/ldd" <<'EOF' || exit 1
#!/bin/sh
if [ -n "${STUB_LDD_OUT:-}" ]; then
	printf '%s\n' "$STUB_LDD_OUT"
	exit 0
fi
cat <<'LDD'
	linux-vdso.so.1 (0x00007fff00000000)
	libcudart.so.13 => /opt/cuda/lib64/libcudart.so.13 (0x00007f0000000000)
	libssl.so.4 => /usr/lib/libssl.so.4 (0x00007f0000100000)
	libc.so.6 => /usr/lib/libc.so.6 (0x00007f0000200000)
	/lib64/ld-linux-x86-64.so.2 (0x00007f0000300000)
LDD
EOF

	cat >"$stubs/cmake" <<EOF || exit 1
#!/bin/sh
printf '%s\n' "\$*" >>"$cmake_log"
if [ "\${1:-}" = --build ]; then
	build_dir=\$2
	mkdir -p "\$build_dir/bin"
	cat >"\$build_dir/bin/llama-server" <<'BIN'
#!/bin/sh
if [ "\${1:-}" = --version ]; then
	printf 'version: 1.2.0-dev (build STUB_BN, commit STUB_CM)\n' >&2
	exit 0
fi
if [ "\${1:-}" = --help ]; then
	if [ "STUB_HF" = 1 ]; then
		exit 2
	fi
	printf '  --no-webui-mcp-proxy  disable proxy\n'
	if [ "STUB_ONW" != 1 ]; then
		printf '  --no-webui  disable webui\n'
	fi
	exit 0
fi
BIN
	sed -i -e "s/STUB_BN/\${STUB_BUILT_NUM:-0}/g" \
		-e "s/STUB_CM/\${STUB_BUILT_COMMIT:-stub}/g" \
		-e "s/STUB_HF/\${STUB_HELP_FAIL:-0}/g" \
		-e "s/STUB_ONW/\${STUB_OMIT_NO_WEBUI:-0}/g" \
		"\$build_dir/bin/llama-server"
	chmod 0755 "\$build_dir/bin/llama-server"
	exit 0
fi
src_dir=''
build_dir=''
while [ "\$#" -gt 0 ]; do
	case "\$1" in
		-S) shift; src_dir=\$1 ;;
		-B) shift; build_dir=\$1 ;;
	esac
	shift
done
mkdir -p "\$build_dir"
printf 'CMAKE_HOME_DIRECTORY:INTERNAL=%s\n' "\$src_dir" >"\$build_dir/CMakeCache.txt"
printf 'marker\n' >"\$build_dir/kept-between-builds"
EOF

	ln -sf "$timelock_bin" "$stubs/timelock"
	chmod +x "$stubs/nvidia-smi" "$cuda_root/bin/nvcc" "$stubs/g++" "$stubs/gcc" \
		"$stubs/readlink" "$stubs/ninja" "$stubs/ldd" "$stubs/cmake"
}

finish_tests() {
	[ "$failures" -eq 0 ] || {
		printf '%s test(s) failed\n' "$failures"
		exit 1
	}
	exit 0
}
