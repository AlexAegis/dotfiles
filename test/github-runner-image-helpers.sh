# shellcheck shell=sh
# shellcheck disable=SC2034

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
res="$root/modules/github-runner/resources"
script="$res/build-base-image.sh"
libexec="$res"
failures=0

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

pass() {
	printf 'ok: %s\n' "$1"
}

fail() {
	printf 'FAIL: %s\n' "$1"
	failures=$((failures + 1))
}

make_stub() {
	stub_path="$1"
	stub_body="$2"
	printf '#!/bin/sh\n%s\n' "$stub_body" >"$stub_path" || exit 1
	chmod +x "$stub_path" || exit 1
}

[ -x "$script" ] || {
	printf 'FAIL: build-base-image.sh missing or not executable\n'
	exit 1
}

fix="$tmp/fixtures"
bin="$tmp/bin"
mkdir -p "$fix" "$bin" || exit 1
printf 'ubuntu-img-bytes' >"$fix/ubuntu.img"
printf 'runner-tar-bytes' >"$fix/runner.tar.gz"
printf 'rustup-bin-bytes' >"$fix/rustup-init"
printf 'ovmf-code' >"$fix/OVMF_CODE.4m.fd"
printf 'ovmf-vars' >"$fix/OVMF_VARS.4m.fd"
printf 'MemAvailable: 16777216 kB\n' >"$fix/mem-ok"
printf 'MemAvailable: 2097152 kB\n' >"$fix/mem-low"

ubuntu_sha=$(sha256sum "$fix/ubuntu.img" | awk '{ print $1 }')
runner_sha=$(sha256sum "$fix/runner.tar.gz" | awk '{ print $1 }')
rustup_sha=$(sha256sum "$fix/rustup-init" | awk '{ print $1 }')

printf '%s *ubuntu-26.04-server-cloudimg-amd64.img\n' "$ubuntu_sha" >"$fix/ubuntu.SHA256SUMS"
printf '%s  rustup-init\n' "$rustup_sha" >"$fix/rustup-init.sha256"
printf '{"assets":[{"name":"actions-runner-linux-x64-2.338.2.tar.gz","browser_download_url":"https://example.invalid/runner.tar.gz","digest":"sha256:%s"}]}\n' "$runner_sha" >"$fix/runner-ok.json"
printf '{"assets":[{"name":"actions-runner-linux-x64-2.338.2.tar.gz","browser_download_url":"http://example.invalid/runner.tar.gz","digest":"sha256:%s"}]}\n' "$runner_sha" >"$fix/runner-http.json"
printf '{"assets":[{"name":"actions-runner-linux-x64-2.338.2.tar.gz","digest":"sha256:%s"}]}\n' "$runner_sha" >"$fix/runner-null-url.json"

make_stub "$bin/systemctl-idle" 'exit 0'
make_stub "$bin/systemctl-busy" 'printf "aegis-runner-vm@0.service loaded active running\n"'
make_stub "$bin/systemctl-fail" 'exit 1'

cat <<'EOF' >"$bin/curl-sentinel"
#!/bin/sh
printf 'called\n' >"${TEST_LOG_DIR:?}/curl-called"
exit 99
EOF

cat <<'EOF' >"$bin/curl-mock"
#!/bin/sh
out=
url=
while [ "$#" -gt 0 ]; do
	case "$1" in
		-o)
			out="$2"
			shift 2
			;;
		-H | --connect-timeout | --max-time | --speed-limit | --speed-time)
			shift 2
			;;
		-*)
			shift
			;;
		*)
			url="$1"
			shift
			;;
	esac
done
printf '%s\n' "$url" >>"${TEST_LOG_DIR:?}/curl-urls"
case "$url" in
	*/SHA256SUMS) cp -- "${TEST_UBUNTU_SUMS:?}" "$out" ;;
	*ubuntu-26.04-server-cloudimg-amd64.img) cp -- "${TEST_FIX_DIR:?}/ubuntu.img" "$out" ;;
	*/releases/latest) cp -- "${TEST_RUNNER_JSON:?}" "$out" ;;
	*runner.tar.gz) cp -- "${TEST_FIX_DIR:?}/runner.tar.gz" "$out" ;;
	*rustup-init.sha256) cp -- "${TEST_FIX_DIR:?}/rustup-init.sha256" "$out" ;;
	*rustup-init) cp -- "${TEST_FIX_DIR:?}/rustup-init" "$out" ;;
	*) exit 22 ;;
esac
EOF

cat <<'EOF' >"$bin/qemu-img"
#!/bin/sh
printf '%s\n' "$*" >>"${TEST_LOG_DIR:?}/qemu-img-calls"
case "$1" in
	resize) exit 0 ;;
	convert)
		last=
		for a in "$@"; do last="$a"; done
		printf 'compacted-base-image' >"$last"
		;;
	*) exit 1 ;;
esac
EOF

cat <<'EOF' >"$bin/xorriso"
#!/bin/sh
out=
while [ "$#" -gt 0 ]; do
	case "$1" in
		-output)
			out="$2"
			shift 2
			;;
		*)
			shift
			;;
	esac
done
printf 'fake-iso' >"$out"
EOF

cat <<'EOF' >"$bin/passt"
#!/bin/sh
if [ -e "/proc/$$/fd/9" ]; then
	printf 'leaked\n' >"${TEST_LOG_DIR:?}/passt-fd9"
fi
sock=
while [ "$#" -gt 0 ]; do
	case "$1" in
		--socket)
			sock="$2"
			shift 2
			;;
		*)
			shift
			;;
	esac
done
printf '%s\n' "$$" >"${TEST_LOG_DIR:?}/passt-pid"
exec perl -MIO::Socket::UNIX -e 'my $s = IO::Socket::UNIX->new(Type => SOCK_STREAM, Local => $ARGV[0], Listen => 1) or die $!; $s->accept();' "$sock"
EOF

cat <<'EOF' >"$bin/qemu-system-x86_64"
#!/bin/sh
if [ -e "/proc/$$/fd/9" ]; then
	printf 'leaked\n' >"${TEST_LOG_DIR:?}/qemu-fd9"
fi
printf '%s\n' "$*" >"${TEST_LOG_DIR:?}/qemu-args"
case "${TEST_QEMU_MODE:-ok}" in
	ok)
		printf 'booting...\r\nAEGIS_PROVISION_OK\r\n'
		exit 0
		;;
	no-sentinel)
		printf 'booting...\r\nfailed\r\n'
		exit 0
		;;
	early-fail)
		printf 'qemu startup error\n'
		exit 1
		;;
	ignore-term)
		trap '' TERM
		printf '%s\n' "$$" >"${TEST_LOG_DIR:?}/qemu-inner-pid"
		exec sleep 60
		;;
esac
EOF

chmod +x "$bin/curl-sentinel" "$bin/curl-mock" "$bin/qemu-img" "$bin/xorriso" "$bin/passt" "$bin/qemu-system-x86_64"
export TEST_FIX_DIR="$fix"

run_builder() {
	rb_e2e="$1"
	rb_json="$2"
	rb_mode="$3"
	rb_extra_path="${4:-}"
	rb_path="$bin:$PATH"
	[ -z "$rb_extra_path" ] || rb_path="$rb_extra_path:$rb_path"
	timeout 15 env PATH="$rb_path" TEST_LOG_DIR="$rb_e2e/logs" \
		TEST_UBUNTU_SUMS="$fix/ubuntu.SHA256SUMS" \
		TEST_RUNNER_JSON="$rb_json" \
		TEST_QEMU_MODE="$rb_mode" \
		AEGIS_RUNNER_BASE_IMAGE="$rb_e2e/images/base.qcow2" \
		AEGIS_RUNNER_STATE_DIR="$rb_e2e" \
		AEGIS_RUNNER_LIBEXEC_DIR="$libexec" \
		AEGIS_RUNNER_MIN_DISK_KIB=1 \
		AEGIS_RUNNER_SYSTEMCTL="${rb_systemctl:-$bin/systemctl-idle}" \
		AEGIS_RUNNER_MEMINFO="$fix/mem-ok" \
		AEGIS_RUNNER_CURL="$bin/curl-mock" \
		AEGIS_RUNNER_OVMF_CODE="$fix/OVMF_CODE.4m.fd" \
		AEGIS_RUNNER_OVMF_VARS="$fix/OVMF_VARS.4m.fd" \
		"$libexec/build-base-image.sh"
}
