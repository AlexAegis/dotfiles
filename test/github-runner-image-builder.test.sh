#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
res="$root/modules/github-runner/resources"
script="$res/build-base-image.sh"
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
		AEGIS_RUNNER_LIBEXEC_DIR="$res" \
		AEGIS_RUNNER_MIN_DISK_KIB=1 \
		AEGIS_RUNNER_SYSTEMCTL="$bin/systemctl-idle" \
		AEGIS_RUNNER_MEMINFO="$fix/mem-ok" \
		AEGIS_RUNNER_CURL="$bin/curl-mock" \
		AEGIS_RUNNER_OVMF_CODE="$fix/OVMF_CODE.4m.fd" \
		AEGIS_RUNNER_OVMF_VARS="$fix/OVMF_VARS.4m.fd" \
		"$script"
}

run_precheck() {
	rp_base="$1"
	rp_state="$2"
	rp_sys="$3"
	rp_mem="$4"
	rp_disk="$5"
	shift 5
	rm -f "$pc/logs/curl-called"
	TEST_LOG_DIR="$pc/logs" \
		AEGIS_RUNNER_BASE_IMAGE="$rp_base" \
		AEGIS_RUNNER_STATE_DIR="$rp_state" \
		AEGIS_RUNNER_MIN_DISK_KIB="$rp_disk" \
		AEGIS_RUNNER_SYSTEMCTL="$rp_sys" \
		AEGIS_RUNNER_MEMINFO="$rp_mem" \
		AEGIS_RUNNER_CURL="$bin/curl-sentinel" \
		"$script" "$@"
}

run_precheck_tests() {
	pc="$tmp/precheck"
	mkdir -p "$pc/images" "$pc/logs" || exit 1
	printf 'fresh' >"$pc/images/base.qcow2"

	if run_precheck "$pc/images/base.qcow2" "$pc" "$bin/systemctl-idle" "$fix/mem-ok" 1 --unknown-flag 2>/dev/null; then
		fail "accepted unknown flag"
	else
		pass "rejects unknown flag"
	fi

	if run_precheck "$pc/images/base.qcow2" "$pc" "$bin/systemctl-fail" "$fix/mem-low" 1 >/dev/null &&
		[ ! -e "$pc/logs/curl-called" ]; then
		pass "skips fresh base image under 25 days old"
	else
		fail "did not skip fresh base image"
	fi

	if run_precheck "$pc/images/base.qcow2" "$pc" "$bin/systemctl-busy" "$fix/mem-ok" 1 --force >/dev/null &&
		[ ! -e "$pc/logs/curl-called" ]; then
		pass "--force defers when VM slot is active"
	else
		fail "--force did not defer on active VM slot"
	fi

	if run_precheck "$pc/images/missing.qcow2" "$pc" "$bin/systemctl-fail" "$fix/mem-ok" 1 >/dev/null 2>&1; then
		fail "ignored systemctl failure"
	else
		pass "aborts non-zero on systemctl failure"
	fi

	if run_precheck "$pc/images/missing.qcow2" "$pc" "$bin/systemctl-idle" "$fix/mem-low" 1 >/dev/null 2>&1; then
		fail "allowed build below 6 GiB MemAvailable"
	else
		pass "refuses build below 6 GiB MemAvailable"
	fi

	if run_precheck "$pc/images/missing.qcow2" "$pc" "$bin/systemctl-idle" "$fix/mem-ok" 999999999999 >/dev/null 2>&1; then
		fail "allowed build below free-disk floor"
	else
		pass "refuses build below free-disk floor"
	fi

	rc=0
	run_precheck "$pc/newstate/images/base.qcow2" "$pc/newstate" "$bin/systemctl-idle" "$fix/mem-ok" 1 >/dev/null 2>&1 || rc=$?
	if [ "$rc" -ne 0 ] && [ -e "$pc/logs/curl-called" ]; then
		pass "creates missing state_dir before flock and df checks"
	else
		fail "failed on nonexistent state_dir (rc=$rc)"
	fi

	(
		flock -x 8
		sleep 2
	) 8>"$pc/.build.lock" &
	holder_pid=$!
	sleep 0.1
	if run_precheck "$pc/images/missing.qcow2" "$pc" "$bin/systemctl-idle" "$fix/mem-ok" 1 >/dev/null 2>&1; then
		fail "ran concurrently despite active flock"
	else
		pass "rejects concurrent run when .build.lock is held"
	fi
	wait "$holder_pid" 2>/dev/null || true
}

run_validation_and_e2e_tests() {
	e2e="$tmp/e2e"
	mkdir -p "$e2e/images" "$e2e/logs" "$e2e/.build-stage.orphan" "$e2e/root-id-bin" || exit 1
	printf 'stale' >"$e2e/.build-stage.orphan/junk"
	printf 'old-base' >"$e2e/images/base.qcow2"
	touch -d '30 days ago' "$e2e/images/base.qcow2"

	for bad_json in "$fix/runner-http.json" "$fix/runner-null-url.json"; do
		rm -f "$e2e/logs/curl-urls"
		if run_builder "$e2e" "$bad_json" ok >/dev/null 2>&1; then
			fail "accepted invalid runner URL from $bad_json"
		else
			if ! grep -Fq 'runner.tar.gz' "$e2e/logs/curl-urls"; then
				pass "rejects invalid runner URL ($bad_json) before downloading tarball"
			else
				fail "downloaded runner tarball despite invalid URL ($bad_json)"
			fi
		fi
	done

	if [ ! -e "$e2e/.build-stage.orphan" ]; then
		pass "swept orphaned .build-stage.* folder under flock"
	else
		fail "did not sweep orphaned .build-stage.* folder"
	fi

	cat <<'EOF' >"$e2e/root-id-bin/id"
#!/bin/sh
if [ "$#" -eq 1 ] && [ "$1" = "-u" ]; then
	printf '0\n'
	exit 0
fi
exit 1
EOF
	chmod +x "$e2e/root-id-bin/id"
	rm -f "$e2e/logs/passt-pid"
	if run_builder "$e2e" "$fix/runner-ok.json" ok "$e2e/root-id-bin" >/dev/null 2>&1; then
		fail "root run succeeded without aegis-runner-vm user"
	else
		if [ ! -e "$e2e/logs/passt-pid" ]; then
			pass "root run fails closed without launching passt when aegis-runner-vm is missing"
		else
			fail "root run launched passt despite missing aegis-runner-vm"
		fi
	fi

	rm -f "$e2e/logs/qemu-args" "$e2e/logs/passt-fd9" "$e2e/logs/qemu-fd9" "$e2e/logs/passt-pid"
	rc=0
	run_builder "$e2e" "$fix/runner-ok.json" early-fail >/dev/null 2>&1 || rc=$?
	passt_pid=$(cat "$e2e/logs/passt-pid" 2>/dev/null || true)
	if [ "$rc" -ne 0 ] && [ "$rc" -ne 124 ] &&
		[ "$(cat "$e2e/images/base.qcow2")" = "old-base" ] &&
		{ [ -z "$passt_pid" ] || ! kill -0 "$passt_pid" 2>/dev/null; }; then
		pass "early QEMU failure stops passt promptly and preserves base.qcow2"
	else
		fail "early QEMU failure hung, leaked passt or altered base.qcow2 (rc=$rc)"
	fi

	rm -f "$e2e/logs/qemu-inner-pid" "$e2e/logs/passt-pid"
	env PATH="$bin:$PATH" TEST_LOG_DIR="$e2e/logs" \
		TEST_UBUNTU_SUMS="$fix/ubuntu.SHA256SUMS" \
		TEST_RUNNER_JSON="$fix/runner-ok.json" \
		TEST_QEMU_MODE=ignore-term \
		AEGIS_RUNNER_BASE_IMAGE="$e2e/images/base.qcow2" \
		AEGIS_RUNNER_STATE_DIR="$e2e" \
		AEGIS_RUNNER_LIBEXEC_DIR="$res" \
		AEGIS_RUNNER_MIN_DISK_KIB=1 \
		AEGIS_RUNNER_SYSTEMCTL="$bin/systemctl-idle" \
		AEGIS_RUNNER_MEMINFO="$fix/mem-ok" \
		AEGIS_RUNNER_CURL="$bin/curl-mock" \
		AEGIS_RUNNER_OVMF_CODE="$fix/OVMF_CODE.4m.fd" \
		AEGIS_RUNNER_OVMF_VARS="$fix/OVMF_VARS.4m.fd" \
		"$script" >/dev/null 2>&1 &
	bg_pid=$!
	wait_q=0
	while [ ! -s "$e2e/logs/qemu-inner-pid" ] && [ "$wait_q" -lt 50 ]; do
		wait_q=$((wait_q + 1))
		sleep 0.1
	done
	inner_qpid=$(cat "$e2e/logs/qemu-inner-pid" 2>/dev/null || true)
	kill -s TERM "$bg_pid" 2>/dev/null || true
	wait "$bg_pid" 2>/dev/null || true
	sleep 0.2
	q_state=
	if [ -n "$inner_qpid" ]; then
		q_state=$(ps -o state= -p "$inner_qpid" 2>/dev/null | tr -d '[:space:]' || true)
	fi
	if [ -n "$inner_qpid" ] && { [ -z "$q_state" ] || [ "$q_state" = "Z" ]; }; then
		pass "SIGTERM abort terminates SIGTERM-ignoring QEMU process group cleanly"
	else
		[ -z "$inner_qpid" ] || kill -9 "$inner_qpid" 2>/dev/null || true
		fail "SIGTERM abort left QEMU process alive (pid=$inner_qpid state=$q_state)"
	fi

	rc=0
	run_builder "$e2e" "$fix/runner-ok.json" no-sentinel >/dev/null 2>&1 || rc=$?
	if [ "$rc" -ne 0 ] && [ "$(cat "$e2e/images/base.qcow2")" = "old-base" ]; then
		pass "missing AEGIS_PROVISION_OK aborts without replacing base.qcow2"
	else
		fail "missing AEGIS_PROVISION_OK replaced base.qcow2 or exited 0 (rc=$rc)"
	fi

	rm -f "$e2e/logs/qemu-args" "$e2e/logs/passt-fd9" "$e2e/logs/qemu-fd9"
	if run_builder "$e2e" "$fix/runner-ok.json" ok >/dev/null 2>&1 &&
		[ "$(cat "$e2e/images/base.qcow2")" = "compacted-base-image" ] &&
		[ "$(stat -c '%a' "$e2e/images/base.qcow2")" = "644" ] &&
		[ ! -e "$e2e/images/.base.qcow2.tmp" ] &&
		[ ! -e "$e2e/logs/passt-fd9" ] &&
		[ ! -e "$e2e/logs/qemu-fd9" ] &&
		grep -q -- '-m 2048 ' "$e2e/logs/qemu-args" &&
		grep -q -- '-netdev stream,id=net0,server=off,addr.type=unix,addr.path=' "$e2e/logs/qemu-args" &&
		! grep -q -- ',path=' "$e2e/logs/qemu-args"; then
		pass "full stubbed build verifies checksums, QEMU addr.path, -m 2048, closed fd 9 and 0644 swap"
	else
		fail "full stubbed build failed assertions"
	fi
}

run_precheck_tests
run_validation_and_e2e_tests

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
