#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
res="$root/modules/github-runner/resources"
builder="$res/build-base-image.sh"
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

fix="$tmp/fixtures"
bin="$tmp/bin"
mkdir -p "$fix" "$bin" || exit 1
printf 'ubuntu-img-bytes' >"$fix/ubuntu.img"
printf 'runner-tar-bytes' >"$fix/runner.tar.gz"
printf 'rustup-bin-bytes' >"$fix/rustup-init"
printf 'ovmf-code' >"$fix/OVMF_CODE.4m.fd"
printf 'ovmf-vars' >"$fix/OVMF_VARS.4m.fd"
printf 'MemAvailable: 16777216 kB\n' >"$fix/mem-ok"

ubuntu_sha=$(sha256sum "$fix/ubuntu.img" | awk '{ print $1 }')
runner_sha=$(sha256sum "$fix/runner.tar.gz" | awk '{ print $1 }')
rustup_sha=$(sha256sum "$fix/rustup-init" | awk '{ print $1 }')
printf '%s *ubuntu-26.04-server-cloudimg-amd64.img\n' "$ubuntu_sha" >"$fix/ubuntu.SHA256SUMS"
printf '%s  rustup-init\n' "$rustup_sha" >"$fix/rustup-init.sha256"
printf '{"assets":[{"name":"actions-runner-linux-x64-2.338.2.tar.gz","browser_download_url":"https://example.invalid/runner.tar.gz","digest":"sha256:%s"}]}\n' "$runner_sha" >"$fix/runner.json"

cat <<'EOF' >"$bin/systemctl-idle"
#!/bin/sh
exit 0
EOF

cat <<'EOF' >"$bin/curl-mock"
#!/bin/sh
printf '%s\n' "$*" >>"${TEST_LOG_DIR:?}/curl-args"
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
case "$url" in
	*/SHA256SUMS) cp -- "${TEST_FIX_DIR:?}/ubuntu.SHA256SUMS" "$out" ;;
	*ubuntu-26.04-server-cloudimg-amd64.img) cp -- "${TEST_FIX_DIR:?}/ubuntu.img" "$out" ;;
	*/releases/latest) cp -- "${TEST_FIX_DIR:?}/runner.json" "$out" ;;
	*runner.tar.gz) cp -- "${TEST_FIX_DIR:?}/runner.tar.gz" "$out" ;;
	*rustup-init.sha256) cp -- "${TEST_FIX_DIR:?}/rustup-init.sha256" "$out" ;;
	*rustup-init) cp -- "${TEST_FIX_DIR:?}/rustup-init" "$out" ;;
	*) exit 22 ;;
esac
EOF

cat <<'EOF' >"$bin/qemu-img"
#!/bin/sh
printf '%s\n' "$*" >>"${TEST_LOG_DIR:?}/qemu-img-args"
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
		*) shift ;;
	esac
done
printf 'fake-iso' >"$out"
EOF

cat <<'EOF' >"$bin/passt"
#!/bin/sh
sock=
while [ "$#" -gt 0 ]; do
	case "$1" in
		--socket)
			sock="$2"
			shift 2
			;;
		*) shift ;;
	esac
done
exec perl -MIO::Socket::UNIX -e 'my $s = IO::Socket::UNIX->new(Type => SOCK_STREAM, Local => $ARGV[0], Listen => 1) or die $!; $SIG{TERM} = sub { exit 0 }; select(undef, undef, undef, 1.5);' "$sock"
EOF

cat <<'EOF' >"$bin/qemu-system-x86_64"
#!/bin/sh
case "${TEST_QEMU_MODE:?}" in
	nul-and-partial)
		printf 'ovmf\000init\r\nAEGIS_STAGE: stage alpha\r\nnoise\000mid\r\nAEGIS_STAGE: partial'
		sleep 0.4
		printf ' done\r\n'
		sleep 0.2
		printf 'AEGIS_STAGE: caf\351 \033[31mred\177\r\nAEGIS_STAGE: final flush\r\nAEGIS_PROVISION_OK\r\n'
		;;
	fail-esc)
		printf 'boot \033[2Jcleared\177\r\nno success marker\r\n'
		;;
	quiet-hb | reset-hb)
		while [ ! -e "${TEST_LOG_DIR:?}/qemu-exit" ]; do
			/usr/bin/sleep 0.02
		done
		: >"$TEST_LOG_DIR/qemu-gone"
		;;
	quick)
		printf 'AEGIS_STAGE: quick stage\r\nAEGIS_PROVISION_OK\r\n'
		;;
esac
EOF

chmod +x "$bin/systemctl-idle" "$bin/curl-mock" "$bin/qemu-img" "$bin/xorriso" "$bin/passt" "$bin/qemu-system-x86_64"
export TEST_FIX_DIR="$fix"

run_case() {
	rc_dir="$1"
	rc_mode="$2"
	rc_extra="${3:-}"
	mkdir -p "$rc_dir/logs" || exit 1
	rc_path="$bin:$PATH"
	[ -z "$rc_extra" ] || rc_path="$rc_extra:$rc_path"
	timeout 15 env PATH="$rc_path" LC_ALL=C.UTF-8 TEST_LOG_DIR="$rc_dir/logs" \
		TEST_QEMU_MODE="$rc_mode" \
		TEST_CLOCK_FILE="${TEST_CLOCK_FILE:-}" \
		TEST_TICK_FILE="${TEST_TICK_FILE:-}" \
		AEGIS_RUNNER_BASE_IMAGE="$rc_dir/images/base.qcow2" \
		AEGIS_RUNNER_STATE_DIR="$rc_dir" \
		AEGIS_RUNNER_LIBEXEC_DIR="$res" \
		AEGIS_RUNNER_MIN_DISK_KIB=1 \
		AEGIS_RUNNER_SYSTEMCTL="$bin/systemctl-idle" \
		AEGIS_RUNNER_MEMINFO="$fix/mem-ok" \
		AEGIS_RUNNER_CURL="$bin/curl-mock" \
		AEGIS_RUNNER_OVMF_CODE="$fix/OVMF_CODE.4m.fd" \
		AEGIS_RUNNER_OVMF_VARS="$fix/OVMF_VARS.4m.fd" \
		"$builder"
}

payload_flags_are() {
	pf_lines=$(grep -F -- '--speed-limit' "$1") || return 1
	[ "$(printf '%s\n' "$pf_lines" | wc -l)" -eq 3 ] || return 1
	! printf '%s\n' "$pf_lines" | grep -vq "^$2 "
}

strip_time() {
	sed 's/^\[[0-9][0-9]:[0-9][0-9]:[0-9][0-9]\] //' "$1"
}

fast_bin="$tmp/fast-bin"
mkdir -p "$fast_bin" || exit 1
cat <<'EOF' >"$fast_bin/sleep"
#!/bin/sh
if [ "$1" = "2" ]; then
	exec /usr/bin/sleep 0.1
fi
exec /usr/bin/sleep "$@"
EOF
chmod +x "$fast_bin/sleep"

c1="$tmp/case-stages"
mkdir -p "$c1/logs" || exit 1
if run_case "$c1" nul-and-partial "$fast_bin" >"$c1/out" 2>"$c1/err"; then
	strip_time "$c1/out" >"$c1/plain"
	stages_ok=1
	for n in 1 2 3 4 5 6 7; do
		grep -Eq "^\[[0-9]{2}:[0-9]{2}:[0-9]{2}\] build-base-image: \[$n/7\] " "$c1/out" || stages_ok=0
	done
	invalid_line=$(printf 'build-base-image:   guest: caf\351 [31mred')
	if [ "$stages_ok" -eq 1 ] &&
		[ "$(grep -Fxc 'build-base-image:   guest: stage alpha' "$c1/plain")" -eq 1 ] &&
		[ "$(grep -Fxc 'build-base-image:   guest: partial done' "$c1/plain")" -eq 1 ] &&
		! grep -Fxq 'build-base-image:   guest: partial' "$c1/plain" &&
		grep -Fxq 'build-base-image:   guest: final flush' "$c1/plain" &&
		grep -aFxq "$invalid_line" "$c1/plain" &&
		! grep -Fq 'binary file matches' "$c1/err"; then
		pass "build-base-image streams [1/7]..[7/7] and each whole AEGIS_STAGE line once across NUL, CR, ESC, DEL and invalid bytes"
	else
		fail "build-base-image dropped or garbled stage lines"
	fi
	if payload_flags_are "$c1/logs/curl-args" '-fsSL' &&
		! grep -Fq -- '--progress-bar' "$c1/logs/curl-args" &&
		! grep -Eq '^convert .*-p ' "$c1/logs/qemu-img-args"; then
		pass "build-base-image keeps curl -fsSL for each payload and omits qemu-img -p when non-TTY"
	else
		fail "build-base-image enabled TTY progress flags in non-TTY mode"
	fi
else
	fail "build-base-image failed in nul-and-partial progress case"
fi

c6="$tmp/case-failure-tail"
mkdir -p "$c6/logs" || exit 1
if run_case "$c6" fail-esc "$fast_bin" >"$c6/out" 2>"$c6/err"; then
	fail "build-base-image succeeded without AEGIS_PROVISION_OK"
elif grep -Fq 'cleared' "$c6/err" && ! grep -q "$(printf '[\033\177]')" "$c6/err"; then
	pass "build-base-image prints the failure tail of the serial log without control bytes"
else
	fail "build-base-image printed control bytes or no serial tail on failure"
fi

hb_bin="$tmp/hb-bin"
mkdir -p "$hb_bin" || exit 1
cat <<'EOF' >"$hb_bin/date"
#!/bin/sh
if [ "$1" = "+%s" ]; then
	t=$(cat "${TEST_CLOCK_FILE:?}")
	printf '%s\n' "$((t + 10))" >"$TEST_CLOCK_FILE"
	printf '%s\n' "$t"
	exit 0
fi
exec /usr/bin/date "$@"
EOF
cat <<'EOF' >"$hb_bin/sleep"
#!/bin/sh
[ "$1" = "2" ] || exec /usr/bin/sleep "$@"
tick=$(($(cat "${TEST_TICK_FILE:?}" 2>/dev/null || printf '0') + 1))
printf '%s\n' "$tick" >"$TEST_TICK_FILE"
for serial_log in "${AEGIS_RUNNER_STATE_DIR:?}"/.build-stage.*/serial.log; do :; done
case "${TEST_QEMU_MODE:?}:$tick" in
	reset-hb:2) printf 'AEGIS_STAGE: reset stage\r\n' >>"$serial_log" ;;
	reset-hb:3 | quiet-hb:5)
		[ "$TEST_QEMU_MODE" = reset-hb ] || printf 'AEGIS_STAGE: late stage\r\n' >>"$serial_log"
		printf 'AEGIS_PROVISION_OK\r\n' >>"$serial_log"
		: >"${TEST_LOG_DIR:?}/qemu-exit"
		while [ ! -e "$TEST_LOG_DIR/qemu-gone" ]; do
			/usr/bin/sleep 0.02
		done
		/usr/bin/sleep 0.2
		;;
esac
exec /usr/bin/sleep 0.05
EOF
chmod +x "$hb_bin/date" "$hb_bin/sleep"

c2="$tmp/case-heartbeat"
mkdir -p "$c2/logs" || exit 1
printf '1000\n' >"$c2/clock"
if TEST_CLOCK_FILE="$c2/clock" TEST_TICK_FILE="$c2/tick" run_case "$c2" quiet-hb "$hb_bin" >"$c2/out" 2>"$c2/err"; then
	hb_count=$(grep -c 'guest: still provisioning (' "$c2/out" || true)
	if [ "$hb_count" -ge 1 ] && grep -Fq 'guest: late stage' "$c2/out"; then
		pass "build-base-image emits 30s heartbeat while quiet and flushes late milestones"
	else
		fail "build-base-image missed heartbeat or late milestone (count=$hb_count)"
	fi
else
	fail "build-base-image failed in quiet heartbeat case"
fi

c2r="$tmp/case-heartbeat-reset"
mkdir -p "$c2r/logs" || exit 1
printf '1000\n' >"$c2r/clock"
if TEST_CLOCK_FILE="$c2r/clock" TEST_TICK_FILE="$c2r/tick" run_case "$c2r" reset-hb "$hb_bin" >"$c2r/out" 2>"$c2r/err"; then
	hb_count=$(grep -c 'guest: still provisioning (' "$c2r/out" || true)
	if [ "$hb_count" -eq 0 ] && grep -Fq 'guest: reset stage' "$c2r/out"; then
		pass "build-base-image resets heartbeat timer when guest milestones arrive"
	else
		fail "build-base-image emitted spurious heartbeat after milestone (count=$hb_count)"
	fi
else
	fail "build-base-image failed in heartbeat reset case"
fi

pty_case() {
	pc_dir="$1"
	pc_redirect="$2"
	mkdir -p "$pc_dir/logs" || exit 1
	pc_cmd=$(printf 'PATH=%s TEST_LOG_DIR=%s TEST_QEMU_MODE=quick AEGIS_RUNNER_BASE_IMAGE=%s AEGIS_RUNNER_STATE_DIR=%s AEGIS_RUNNER_LIBEXEC_DIR=%s AEGIS_RUNNER_MIN_DISK_KIB=1 AEGIS_RUNNER_SYSTEMCTL=%s AEGIS_RUNNER_MEMINFO=%s AEGIS_RUNNER_CURL=%s AEGIS_RUNNER_OVMF_CODE=%s AEGIS_RUNNER_OVMF_VARS=%s %s %s' \
		"$fast_bin:$bin:$PATH" "$pc_dir/logs" "$pc_dir/images/base.qcow2" "$pc_dir" "$res" \
		"$bin/systemctl-idle" "$fix/mem-ok" "$bin/curl-mock" "$fix/OVMF_CODE.4m.fd" "$fix/OVMF_VARS.4m.fd" "$builder" "$pc_redirect")
	timeout 15 script -qec "$pc_cmd" /dev/null </dev/null >"$pc_dir/out" 2>"$pc_dir/err"
}

if ! command -v script >/dev/null 2>&1; then
	printf 'skip: no script command for the terminal cases\n'
else
	c3="$tmp/case-pty"
	if pty_case "$c3" ''; then
		if payload_flags_are "$c3/logs/curl-args" '-fL --progress-bar' &&
			grep -Eq '^convert -p ' "$c3/logs/qemu-img-args"; then
			pass "build-base-image enables curl --progress-bar and qemu-img -p on a TTY"
		else
			fail "build-base-image missed TTY progress flags on PTY"
		fi
	else
		fail "build-base-image failed on PTY"
	fi
	c4="$tmp/case-pty-stdout-file"
	if pty_case "$c4" ">$tmp/case-pty-stdout-file.log"; then
		if payload_flags_are "$c4/logs/curl-args" '-fL --progress-bar' &&
			! grep -Eq '^convert .*-p ' "$c4/logs/qemu-img-args"; then
			pass "build-base-image enables curl progress on a stderr TTY only"
		else
			fail "build-base-image tied a progress flag to the wrong stream"
		fi
	else
		fail "build-base-image failed on PTY with stdout in a file"
	fi
	c5="$tmp/case-pty-stderr-file"
	if pty_case "$c5" "2>$tmp/case-pty-stderr-file.log"; then
		if payload_flags_are "$c5/logs/curl-args" '-fsSL' &&
			grep -Eq '^convert -p ' "$c5/logs/qemu-img-args"; then
			pass "build-base-image enables qemu-img -p on a stdout TTY only"
		else
			fail "build-base-image tied a progress flag to the wrong stream with stderr in a file"
		fi
	else
		fail "build-base-image failed on PTY with stderr in a file"
	fi
fi

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
