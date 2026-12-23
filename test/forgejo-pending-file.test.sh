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

fail_all_renames() {
	write_stub "$host_bin/mv" <<'EOF'
exit 1
EOF
}

test_atomic_write() {
	make_host written
	target=$host_root/etc/written
	printf 'old\n' >"$target"
	chmod 600 "$target" || exit 1
	expect_status 0 'aegis_forgejo_write_file succeeds' \
		use_pending_file write "$target" <"$forgejo_resources/units"
	if cmp -s "$forgejo_resources/units" "$target" &&
		[ "$(stat -c %a "$target")" = 640 ] && [ -z "$(hidden_files)" ]; then
		pass 'write replaces target with expected content, mode and no leftover temp file'
	else
		fail 'write replaces target with expected content, mode and no leftover temp file'
	fi
	expect_status 1 'write fails when parent directory is missing' \
		use_pending_file write "$host_root/etc/missing/written" </dev/null
	expect 'write error includes target path' output_has \
		"cannot create temporary file for $host_root/etc/missing/written"

	mkdir -p "$host/victim-dir" || exit 1
	ln -s "$host/victim-dir" "$host_root/etc/sym-dir" || exit 1
	expect_status 0 'write replaces symlink-to-directory atomically via mv -fT' \
		use_pending_file write "$host_root/etc/sym-dir" <"$forgejo_resources/units"
	expect 'symlink-to-directory was replaced by regular file' \
		test -f "$host_root/etc/sym-dir" -a ! -L "$host_root/etc/sym-dir"
	expect 'target directory of replaced symlink remains empty' \
		test -z "$(find "$host/victim-dir" -mindepth 1)"
}

test_pending_file_cleanup() {
	make_host pending
	target=$host_root/etc/pending
	printf 'old\n' >"$target"
	for ending in discard leave signal; do
		use_pending_file "$ending" "$target" >/dev/null 2>&1
		if [ -z "$(hidden_files)" ] && [ "$(cat "$target")" = old ]; then
			pass "temp file cleaned up on $ending and target preserved"
		else
			fail "temp file cleaned up on $ending and target preserved"
		fi
	done
	expect_status 1 'pending-file trap exits 1 on SIGTERM' \
		use_pending_file signal "$target"

	fail_all_renames
	expect_status 1 'write fails when mv fails' \
		use_pending_file write "$target" <"$forgejo_resources/units"
	if [ -z "$(hidden_files)" ] && [ "$(cat "$target")" = old ] &&
		output_has "cannot write $target"; then
		pass 'failed rename cleans up temp file and preserves target'
	else
		fail 'failed rename cleans up temp file and preserves target'
	fi
}

test_callers_clean_up_after_failed_rename() {
	make_host users
	printf '%s\n' '10.0.0.7 printer' >"$host_root/etc/hosts"
	fail_all_renames
	expect_status 1 'instance-file.sh fails when mv fails' \
		run_job instance-file.sh
	expect 'instance-file.sh creates no instance.env on failed rename' \
		test ! -e "$host_root/etc/aegis-forgejo/instance.env"
	write_instance_env INSTANCE_URL=http://forge.test:3300
	expect_status 1 'secrets.sh fails when mv fails' run_job secrets.sh
	mkdir -p "$host_root/etc/forgejo" || exit 1
	expect_status 1 'render-app-ini.sh fails when mv fails' \
		run_job render-app-ini.sh
	expect_status 1 'hosts-line.sh fails when mv fails' \
		run_job hosts-line.sh
	expect_status 1 'manifest.sh install fails when mv fails' \
		run_in_host sh "$forgejo_resources/manifest.sh" install
	if [ -z "$(hidden_files)" ] &&
		[ -z "$(find "$host_root" -name '*.new')" ] &&
		[ -z "$(find "$host_root/etc/forgejo" -type f)" ] &&
		[ "$(cat "$host_root/etc/hosts")" = '10.0.0.7 printer' ]; then
		pass 'no caller leaves temp files or modified targets after failed rename'
	else
		fail 'no caller leaves temp files or modified targets after failed rename'
		hidden_files | sed 's/^/    /'
	fi
}

test_atomic_write
test_pending_file_cleanup
test_callers_clean_up_after_failed_rename
finish_tests
