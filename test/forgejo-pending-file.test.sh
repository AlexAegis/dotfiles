#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

cat >"$scratch/use-pending-file.sh" <<'EOF' || exit 1
aegis_forgejo_library_dir=$1
. "$aegis_forgejo_library_dir/library.sh"
case $2 in
	write) aegis_forgejo_write_file "$3" 640 "$aegis_forgejo_admin_owner" ;;
	discard)
		aegis_forgejo_begin_file "$3" || exit 1
		printf 'partial\n' >"$aegis_forgejo_pending_file"
		aegis_forgejo_discard_pending_file
		;;
	leave)
		aegis_forgejo_begin_file "$3" || exit 1
		printf 'partial\n' >"$aegis_forgejo_pending_file"
		exit 3
		;;
	signal)
		aegis_forgejo_begin_file "$3" || exit 1
		printf 'partial\n' >"$aegis_forgejo_pending_file"
		kill -TERM "$$"
		sleep 5
		;;
esac
EOF

use_pending_file() {
	run_in_host sh "$scratch/use-pending-file.sh" \
		"$host_root/usr/local/libexec/aegis-forgejo" "$@"
}

hidden_files() {
	find "$host_root" -name '.*'
}

fail_each_rename() {
	write_stub "$host_bin/mv" <<'EOF'
exit 1
EOF
}

test_written_file() {
	make_host written
	target=$host_root/etc/written
	printf 'old\n' >"$target"
	chmod 600 "$target" || exit 1
	expect_status 0 'the write of a new file passes' \
		use_pending_file write "$target" <"$forgejo_resources/units"
	if cmp -s "$forgejo_resources/units" "$target" &&
		[ "$(stat -c %a "$target")" = 640 ] && [ -z "$(hidden_files)" ]; then
		pass 'the write replaces the target with the content and the mode'
	else
		fail 'the write replaces the target with the content and the mode'
	fi
	expect_status 1 'the write fails in a missing folder' \
		use_pending_file write "$host_root/etc/missing/written" </dev/null
	expect 'the failed write names the target' output_has \
		"cannot create a file next to $host_root/etc/missing/written"
}

test_no_pending_file_remains() {
	make_host pending
	target=$host_root/etc/pending
	printf 'old\n' >"$target"
	for ending in discard leave signal; do
		use_pending_file "$ending" "$target" >/dev/null 2>&1
		if [ -z "$(hidden_files)" ] && [ "$(cat "$target")" = old ]; then
			pass "a pending file is gone after a $ending and the target stays"
		else
			fail "a pending file is gone after a $ending and the target stays"
		fi
	done
	expect_status 1 'a script with a pending file ends with 1 on TERM' \
		use_pending_file signal "$target"

	fail_each_rename
	expect_status 1 'the write fails when the rename fails' \
		use_pending_file write "$target" <"$forgejo_resources/units"
	if [ -z "$(hidden_files)" ] && [ "$(cat "$target")" = old ] &&
		output_has "cannot write $target"; then
		pass 'a failed rename leaves no pending file and keeps the target'
	else
		fail 'a failed rename leaves no pending file and keeps the target'
	fi
}

test_users_leave_no_file_after_a_failed_rename() {
	make_host users
	printf '%s\n' '10.0.0.7 printer' >"$host_root/etc/hosts"
	fail_each_rename
	expect_status 1 'instance-file.sh fails when the rename fails' \
		run_job instance-file.sh
	expect 'instance-file.sh creates no instance.env without the rename' \
		test ! -e "$host_root/etc/aegis-forgejo/instance.env"
	write_instance_env HOST_NAME=forge.test
	expect_status 1 'secrets.sh fails when the rename fails' run_job secrets.sh
	mkdir -p "$host_root/etc/forgejo" || exit 1
	expect_status 1 'render-app-ini.sh fails when the rename fails' \
		run_job render-app-ini.sh
	expect_status 1 'hosts-line.sh fails when the rename fails' \
		run_job hosts-line.sh
	expect_status 1 'manifest.sh install fails when the rename fails' \
		run_in_host sh "$forgejo_resources/manifest.sh" install
	if [ -z "$(hidden_files)" ] &&
		[ -z "$(find "$host_root" -name '*.new')" ] &&
		[ -z "$(find "$host_root/etc/forgejo" -type f)" ] &&
		[ "$(cat "$host_root/etc/hosts")" = '10.0.0.7 printer' ]; then
		pass 'no user of the helper leaves a pending file or a changed target'
	else
		fail 'no user of the helper leaves a pending file or a changed target'
		hidden_files | sed 's/^/    /'
	fi
}

test_written_file
test_no_pending_file_remains
test_users_leave_no_file_after_a_failed_rename
finish_tests
