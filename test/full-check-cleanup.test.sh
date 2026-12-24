#!/bin/sh
# shellcheck source-path=SCRIPTDIR
# shellcheck disable=SC2016,SC2329

# shellcheck source=full-check-helpers.sh
. "$(dirname -- "$0")/full-check-helpers.sh"

repository=$scratch/repository
make_fifos
AEGIS_FULL_CHECK_TEST_GRACE_SECONDS=2
export AEGIS_FULL_CHECK_TEST_GRACE_SECONDS
make_repository "$repository"

stage_check() {
	clear_records
	write_check "$repository"
	git -C "$repository" add -A || exit 1
}

start_staged() {
	(
		cd "$repository" &&
			exec env --default-signal=HUP,INT,TERM "$full_check_command" staged
	) >"$command_output" 2>&1 &
	started_pid=$!
}

stop_with() {
	kill -s "$1" "$started_pid" || exit 1
	end_started
}

nothing_left() {
	no_export_left && is_gone "$(record_text server)" &&
		is_gone "$(record_text check)"
}

test_server_after_a_finished_check() {
	for check_status in 0 3; do
		stage_check <<EOT
sleep 1000 &
printf '%s\n' "\$!" >"\$records/server"
printf '%s\n' "\$\$" >"\$records/check"
exit $check_status
EOT
		expect_status "$check_status" "check with status $check_status returns" \
			timeout "$wait_limit_seconds" \
			git -C "$repository" hook run pre-commit
		expect "status $check_status: no export and no server left" nothing_left
	done
}

test_signals() {
	stage_check <<'EOT'
sleep 1000 &
printf '%s\n' "$!" >"$records/server"
printf '%s\n' "$$" >"$records/check"
printf 'ready\n' >"$ready"
wait
: >"$records/survived"
EOT
	for signal_case in 'HUP 129' 'INT 130' 'TERM 143'; do
		signal=${signal_case% *}
		start_staged
		read_fifo "$ready" >/dev/null
		expect "$signal: export exists while the check runs" \
			test -d "$(find "$export_parent" -mindepth 1 -maxdepth 1)"
		stop_with "$signal"
		expect_text "$signal: status" "${signal_case#* }" "$started_status"
		expect "$signal: no export and no process left" nothing_left
		expect "$signal: check did not continue" lacks_record survived
		expect "$signal: no KILL is reported" output_lacks KILL
	done
}

test_closed_terminal() {
	stage_check <<'EOT'
sleep 1000 &
printf '%s\n' "$!" >"$records/server"
printf '%s\n' "$$" >"$records/check"
printf 'ready\n' >"$ready"
wait
EOT
	for terminal in first second third; do
		{
			printf '"$full_check_command" staged\n'
			cat "$release"
		} | (
			cd "$repository" &&
				exec script -qc 'bash --norc --noprofile -i' /dev/null
		) >/dev/null 2>&1 &
		terminal_pid=$!
		read_fifo "$ready" >/dev/null
		kill -KILL "$terminal_pid" || exit 1
		open_release
		wait_for "end of the check in the $terminal closed terminal" \
			nothing_left
		pass "$terminal closed terminal: no export and no process left"
	done
}

test_signal_during_the_cleanup() {
	stage_check <<'EOT'
sh -c 'trap "kill -KILL \$! 2>/dev/null; printf \"cleaning\n\" >\"\$ready\"
		cat \"\$release\" >/dev/null; mkdir -p \"\$TMPDIR/late\"; exit" TERM
	printf "started\n" >"$ready"
	while :; do sleep 1000 & wait; done' &
printf '%s\n' "$!" >"$records/server"
printf '%s\n' "$$" >"$records/check"
cat "$release" >/dev/null
EOT
	AEGIS_FULL_CHECK_TEST_GRACE_SECONDS=$wait_limit_seconds
	start_staged
	AEGIS_FULL_CHECK_TEST_GRACE_SECONDS=2
	read_fifo "$ready" >/dev/null
	open_release
	read_fifo "$ready" >/dev/null
	kill -s TERM "$started_pid" || exit 1
	open_release
	end_started
	expect_text 'TERM during the cleanup: status of the check' 0 \
		"$started_status"
	expect 'TERM during the cleanup: nothing left' nothing_left
}

test_processes_that_resist() {
	stage_check <<'EOT'
sh -c 'trap "" HUP INT TERM
	printf "%s\n" "$$" >"$records/server"
	printf "ready\n" >"$ready"
	while :; do sleep 1000; done' &
printf '%s\n' "$$" >"$records/check"
cat "$release" >/dev/null
EOT
	start_staged
	read_fifo "$ready" >/dev/null
	stop_with TERM
	expect 'process that ignores TERM is ended' nothing_left
	expect 'process that got KILL is named' \
		output_has 'still running after TERM, sending KILL: sh'

	stage_check <<'EOT'
trap '' TERM
printf '%s\n' "$$" >"$records/check"
printf 'ready\n' >"$ready"
exec sleep 1000
EOT
	start_staged
	read_fifo "$ready" >/dev/null
	stop_with TERM
	expect_text 'check that ignores TERM: status' 143 "$started_status"
	expect_text 'check that ignores TERM: only the report as output' \
		'aegis-full-check: still running after TERM, sending KILL: sleep' \
		"$(cat "$command_output")"

	stage_check <<'EOT'
printf '%s\n' "$$" >"$records/check"
timeout 1000 sh -c 'printf "%s\n" "$$" >"$records/server"
	printf "ready\n" >"$ready"
	exec sleep 1000' &
wait
EOT
	start_staged
	read_fifo "$ready" >/dev/null
	kill -KILL "$(record_text check)" || exit 1
	end_started
	expect_text 'killed check: status' 137 "$started_status"
	expect 'process in another group of the session is ended' nothing_left
}

test_closed_error_output() {
	stage_check <<'EOT'
sh -c 'trap "" TERM
	printf "%s\n" "$$" >"$records/server"
	printf "ready\n" >"$ready"
	exec sleep 1000' 2>/dev/null &
printf '%s\n' "$$" >"$records/check"
wait
EOT
	error_output=$scratch/error-output
	mkfifo "$error_output" || exit 1
	(
		cd "$repository" &&
			exec env --default-signal=TERM,PIPE "$full_check_command" staged
	) 2>"$error_output" &
	started_pid=$!
	exec 8<"$error_output"
	read_fifo "$ready" >/dev/null
	exec 8<&-
	stop_with TERM
	expect_text 'closed error output: status' 143 "$started_status"
	expect 'closed error output: no export and no process left' nothing_left
}

test_deepest_nested_check() {
	stage_check <<'EOT'
trap '' TERM
printf '%s\n' "$$" >"$records/server"
printf '%s\n' "$$" >"$records/check"
printf 'ready\n' >"$ready"
while :; do sleep 1000; done
EOT
	export AEGIS_FULL_CHECK_GRACE_SECONDS=1
	start_staged
	unset AEGIS_FULL_CHECK_GRACE_SECONDS
	read_fifo "$ready" >/dev/null
	stop_with TERM
	expect 'check with the shortest limit is ended' nothing_left
}

test_interrupt_while_the_folder_is_made() {
	stage_check <<'EOT'
exit 0
EOT
	mkdir -p "$scratch/interrupted" || exit 1
	cat >"$scratch/interrupted/mktemp" <<EOT || exit 1
#!/bin/sh
folder=\$($(command -v mktemp) "\$@") || exit 1
kill -s INT "\$\$"
printf '%s\n' "\$folder"
EOT
	chmod +x "$scratch/interrupted/mktemp" || exit 1
	expect_status 0 'INT to mktemp alone: check runs' \
		in_dir "$repository" env --default-signal=INT "PATH=$scratch/interrupted:$PATH" \
		"$full_check_command" staged
	expect 'INT to mktemp alone: no folder left' no_export_left
}

test_check_ends_itself() {
	stage_check <<'EOT'
trap 'printf "ended\n" >"$records/ended"; exit 0' TERM
sleep 1000 &
printf '%s\n' "$!" >"$records/server"
printf '%s\n' "$$" >"$records/check"
printf 'ready\n' >"$ready"
wait
EOT
	start_staged
	read_fifo "$ready" >/dev/null
	stop_with TERM
	expect 'check can clean up on TERM' has_record ended
	expect 'check that ends itself: nothing left' nothing_left
}

test_nested_check() {
	stage_check <<'EOT'
if [ "${level:-1}" = 3 ]; then
	trap '' TERM
	printf '%s\n' "$$" >"$records/server"
	printf 'ready\n' >"$ready"
	while :; do sleep 1000; done
fi
printf '%s\n' "$$" >"$records/check"
git init -q nested
cp -R .githooks nested/ && cd nested && git add -A || exit 1
level=$((${level:-1} + 1)) "$full_check_command" staged
EOT
	AEGIS_FULL_CHECK_TEST_GRACE_SECONDS=8
	start_staged
	AEGIS_FULL_CHECK_TEST_GRACE_SECONDS=2
	read_fifo "$ready" >/dev/null
	stop_with TERM
	expect 'check in a nested check that ignores TERM: nothing left' \
		nothing_left
}

test_signal_during_the_export() {
	git config --global filter.hold.smudge \
		"sh -c 'cat; printf ready >\"\$ready\"; cat \"\$release\"'" || exit 1
	printf 'held filter=hold\n' >"$repository/.gitattributes"
	printf 'text\n' >"$repository/held"
	stage_check <<'EOT'
: >"$records/survived"
EOT
	start_staged
	read_fifo "$ready" >/dev/null
	kill -s TERM "$started_pid" || exit 1
	open_release
	end_started
	expect_text 'TERM during the export: status' 143 "$started_status"
	expect 'TERM during the export: check did not run' lacks_record survived
	expect 'TERM during the export: no export left' no_export_left
	git -C "$repository" rm -q -f .gitattributes held || exit 1
}

test_read_only_folder() {
	stage_check <<'EOT'
mkdir -p locked/inner && : >locked/inner/file && chmod 0 locked/inner &&
	chmod 500 locked
EOT
	expect_status 0 'check that makes a read-only folder passes' \
		in_dir "$repository" "$full_check_command" staged
	expect 'read-only folder is removed' no_export_left

	printf 'text\n' >"$scratch/linked" && chmod 444 "$scratch/linked" || exit 1
	stage_check <<EOT
mkdir locked && ln "$scratch/linked" locked/file && chmod 555 locked
EOT
	expect_status 0 'check that links a file from outside passes' \
		in_dir "$repository" "$full_check_command" staged
	expect 'folder with the link is removed' no_export_left
	expect_text 'linked file keeps its mode' 444 \
		"$(stat -c %a "$scratch/linked")"
}

test_environment_of_the_check() {
	stage_check <<'EOT'
sed -n 's/^SigIgn:[[:space:]]*//p' /proc/self/status >"$records/ignored"
cat >"$records/input"
EOT
	expect_status 0 'check under a hook that ignores signals passes' \
		in_dir "$repository" sh -c \
		'trap "" INT QUIT PIPE; printf input | "$full_check_command" staged'
	expect_text 'check starts with INT, QUIT and PIPE at their default' 0 \
		"$((0x$(record_text ignored) & 0x1006))"
	expect_text 'check reads an empty standard input' '' "$(record_text input)"

	stage_check <<'EOT'
exit 4
EOT
	expect_status 4 'inherited job control hides no failure' \
		in_dir "$repository" env SHELLOPTS=monitor "$full_check_command" staged
}

test_closed_output() {
	stage_check <<'EOT'
cat "$release" >/dev/null
exit 3
EOT
	(
		cd "$repository" || exit 1
		output_status=0
		"$full_check_command" staged || output_status=$?
		printf '%s\n' "$output_status" >"$records/output-status"
	) 2>&1 | (
		exec <&-
		timeout "$wait_limit_seconds" sh -c ': >"$release"'
	)
	expect 'closed output: check failure is no success' \
		test "$(record_text output-status)" -gt 0
	expect 'closed output: no export left' no_export_left
}

test_export_that_stays() {
	stage_check <<'EOT'
exit 0
EOT
	mkdir -p "$scratch/bin" || exit 1
	printf '#!/bin/sh\nexit 1\n' >"$scratch/bin/rm"
	chmod +x "$scratch/bin/rm" || exit 1
	expect_status 0 'export that cannot be removed: status of the check' \
		in_dir "$repository" env "PATH=$scratch/bin:$PATH" \
		"$full_check_command" staged
	left_export=$(find "$export_parent" -mindepth 1 -maxdepth 1)
	expect 'export that cannot be removed is named' output_has "$left_export"
	rm -rf -- "${left_export:?}"
}

test_server_after_a_finished_check
test_signals
test_closed_terminal
test_signal_during_the_cleanup
test_processes_that_resist
test_closed_error_output
test_deepest_nested_check
test_interrupt_while_the_folder_is_made
test_check_ends_itself
test_nested_check
test_signal_during_the_export
test_read_only_folder
test_environment_of_the_check
test_closed_output
test_export_that_stays
finish_tests
