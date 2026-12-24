#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=github-runner-image-helpers.sh
. "$(dirname -- "$0")/github-runner-image-helpers.sh"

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
		AEGIS_RUNNER_LIBEXEC_DIR="$libexec" \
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
	sha256sum "$libexec/build-base-image.sh" "$libexec/provision-guest.sh" \
		"$libexec/aegis-runner-guest.sh" >"$pc/images/recipe.sha256"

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

	if run_precheck "$pc/images/base.qcow2" "$pc" "$bin/systemctl-busy" "$fix/mem-ok" 1 --force |
		grep -q 'deferring refresh' &&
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
