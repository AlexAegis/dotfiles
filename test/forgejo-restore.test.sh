#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

real_date=$(command -v date) || exit 1
real_mv=$(command -v mv) || exit 1
real_find=$(command -v find) || exit 1

install_stamp_date_stub() {
	{
		printf '#!/bin/sh\nstub_host="%s"\nreal_date="%s"\n' \
			"$host" "$real_date"
		cat <<'EOF'
if [ "$#" -eq 2 ] && [ "$1" = -u ] && [ "$2" = +%Y%m%dT%H%M%SZ ] &&
	[ -f "$stub_host/stubs/restore-stamp" ]; then
	cat "$stub_host/stubs/restore-stamp"
	exit 0
fi
exec "$real_date" "$@"
EOF
	} >"$host_bin/date" || exit 1
	chmod +x "$host_bin/date" || exit 1
}

seed_valid_instance_data() {
	mkdir -p "$host/backup" "$host_root/var/lib/forgejo/data/packages/tmp" ||
		exit 1
	sqlite3 "$host_root/var/lib/forgejo/data/forgejo.db" \
		"CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT); INSERT INTO items VALUES (1, 'v1');" ||
		exit 1
	pkg_body='package-v1'
	pkg_hash=$(printf '%s' "$pkg_body" | sha256sum | awk '{print $1}')
	pkg_dir=$host_root/var/lib/forgejo/data/packages/$(printf '%s' "$pkg_hash" | cut -c1-2)/$(printf '%s' "$pkg_hash" | cut -c3-4)
	mkdir -p "$pkg_dir" || exit 1
	printf '%s' "$pkg_body" >"$pkg_dir/$pkg_hash"
	printf 'in-flight\n' >"$host_root/var/lib/forgejo/data/packages/tmp/partial"

	bare_repo=$host_root/var/lib/forgejo/data/forgejo-repositories/owner/demo.git
	mkdir -p "$bare_repo" "$host/seed-git" || exit 1
	run_isolated_git init --bare -q "$bare_repo" || exit 1
	run_isolated_git -C "$host/seed-git" init -q -b main || exit 1
	printf 'demo\n' >"$host/seed-git/file.txt"
	run_isolated_git -C "$host/seed-git" add file.txt || exit 1
	run_isolated_git -C "$host/seed-git" commit -q -m 'seed' || exit 1
	run_isolated_git -C "$host/seed-git" push -q "$bare_repo" main || exit 1
	run_isolated_git -C "$host/seed-git" push -q "$bare_repo" \
		main:refs/heads/feature.git/topic || exit 1
}

make_archive_host() {
	make_host "$1"
	seed_valid_instance_data
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		"BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	install_stamp_date_stub
	set_stub restore-stamp 20261221T040000Z
	run_job backup.sh >/dev/null || exit 1
	good_archive=$(find "$host/backup" -maxdepth 1 -type f -name 'forgejo-*.tar.zst')
	: >"$host_log"
}

unpack_good_tree() {
	mkdir -p "$1" || exit 1
	tar --force-local -I zstd -xf "$good_archive" -C "$1" || exit 1
}

pack_bad_tree() {
	tar --force-local -I zstd -cf "$1" -C "$2" \
		var/lib/forgejo etc/forgejo etc/aegis-forgejo || exit 1
}

expect_both_reject() {
	reject_label=$1
	reject_archive=$2
	reject_msg=$3
	expect_status 1 "restore rejects $reject_label" \
		aegis_forgejo restore "$reject_archive"
	expect "restore diagnostic explains $reject_label" output_has "$reject_msg"
	expect_status 1 "restore --verify rejects $reject_label" \
		aegis_forgejo restore --verify "$reject_archive"
	expect "restore --verify diagnostic explains $reject_label" \
		output_has "$reject_msg"
}

test_restore_rejects_bad_archives_before_changes() {
	make_archive_host rejects
	snapshot_before=$(snapshot_host)

	expect_status 1 'restore rejects missing archive' \
		aegis_forgejo restore "$host/backup/no-such.tar.zst"

	printf 'not-zstd\n' >"$host/backup/corrupt.tar.zst"
	expect_both_reject 'corrupt zstd archive' "$host/backup/corrupt.tar.zst" \
		'failed zstd check'

	tar --force-local -I zstd -cf "$host/backup/empty.tar.zst" -T /dev/null ||
		exit 1
	expect_both_reject 'empty archive' "$host/backup/empty.tar.zst" \
		'empty archive'

	unpack_good_tree "$host/bad-missing"
	tar --force-local -I zstd -cf "$host/backup/missing-root.tar.zst" \
		-C "$host/bad-missing" var/lib/forgejo etc/aegis-forgejo || exit 1
	expect_both_reject 'archive missing required directory' \
		"$host/backup/missing-root.tar.zst" 'archive missing required directories'

	unpack_good_tree "$host/bad-outside"
	printf 'x\n' >"$host/bad-outside/etc/passwd"
	tar --force-local -I zstd -cf "$host/backup/outside.tar.zst" \
		-C "$host/bad-outside" \
		var/lib/forgejo etc/forgejo etc/aegis-forgejo etc/passwd || exit 1
	expect_both_reject 'archive member outside allowed directories' \
		"$host/backup/outside.tar.zst" 'disallowed archive member: etc/passwd'

	unpack_good_tree "$host/bad-trav"
	printf 'x\n' >"$host/bad-trav/var/lib/escape"
	tar --force-local -P -I zstd -cf "$host/backup/traversal.tar.zst" \
		-C "$host/bad-trav" var/lib/forgejo etc/forgejo etc/aegis-forgejo \
		'var/lib/forgejo/../escape' || exit 1
	expect_both_reject 'archive member with .. traversal' \
		"$host/backup/traversal.tar.zst" \
		'disallowed archive member: var/lib/forgejo/../escape'

	unpack_good_tree "$host/bad-root-link"
	rm -rf -- "$host/bad-root-link/var/lib/forgejo"
	ln -s . "$host/bad-root-link/var/lib/forgejo" || exit 1
	pack_bad_tree "$host/backup/root-symlink.tar.zst" "$host/bad-root-link"
	expect_both_reject 'archive where root dir is a symlink' \
		"$host/backup/root-symlink.tar.zst" 'archive root must be a directory'

	unpack_good_tree "$host/bad-link"
	ln -s /etc/passwd "$host/bad-link/var/lib/forgejo/badlink" || exit 1
	pack_bad_tree "$host/backup/badlink.tar.zst" "$host/bad-link"
	expect_both_reject 'unsafe absolute symlink in archive' \
		"$host/backup/badlink.tar.zst" 'unsafe symlink target in archive'

	unpack_good_tree "$host/bad-arrow"
	ln -s '/etc/passwd -> safe' "$host/bad-arrow/var/lib/forgejo/a -> b" ||
		exit 1
	pack_bad_tree "$host/backup/arrowlink.tar.zst" "$host/bad-arrow"
	expect_both_reject 'symlink target with embedded -> suffix' \
		"$host/backup/arrowlink.tar.zst" 'unsafe symlink target in archive'

	unpack_good_tree "$host/bad-relsym"
	ln -s '../../etc/shadow -> safe' "$host/bad-relsym/var/lib/forgejo/up" ||
		exit 1
	pack_bad_tree "$host/backup/relsym.tar.zst" "$host/bad-relsym"
	expect_both_reject 'relative .. symlink target' \
		"$host/backup/relsym.tar.zst" 'unsafe symlink target in archive'

	unpack_good_tree "$host/bad-hl"
	ln "$host/bad-hl/etc/forgejo/app.ini" "$host/bad-hl/var/lib/forgejo/hl" ||
		exit 1
	pack_bad_tree "$host/backup/cross-hl.tar.zst" "$host/bad-hl"
	expect_both_reject 'cross-subtree hardlink' \
		"$host/backup/cross-hl.tar.zst" 'unsafe hardlink target in archive'

	unpack_good_tree "$host/bad-fifo"
	mkfifo "$host/bad-fifo/var/lib/forgejo/pipe" || exit 1
	pack_bad_tree "$host/backup/fifo.tar.zst" "$host/bad-fifo"
	expect_both_reject 'FIFO entry in archive' \
		"$host/backup/fifo.tar.zst" 'disallowed archive entry type'

	expect 'bad archive rejections made zero filesystem changes' test \
		"$(snapshot_host)" = "$snapshot_before"

	cp "$good_archive" "$host_root/var/lib/forgejo/inside.tar.zst" || exit 1
	snapshot_with_inside=$(snapshot_host)
	expect_status 1 'restore rejects archive inside a restored directory' \
		aegis_forgejo restore "$host_root/var/lib/forgejo/inside.tar.zst"
	expect 'inside-archive rejection made zero filesystem changes' test \
		"$(snapshot_host)" = "$snapshot_with_inside"
	rm -f -- "$host_root/var/lib/forgejo/inside.tar.zst"

	snapshot_before_mount=$(snapshot_host)
	write_stub "$host_bin/mountpoint" <<'EOF'
exit 0
EOF
	expect_status 1 'restore rejects mount-point target directory' \
		aegis_forgejo restore "$good_archive"
	expect 'mount-point error names refused mount point' \
		output_has 'refusing to restore over mount point'
	expect 'mount-point rejection made zero filesystem changes' test \
		"$(snapshot_host)" = "$snapshot_before_mount"
	rm -f -- "$host_bin/mountpoint"

	expect 'all refused restores made zero systemctl calls' test \
		"$(grep -c '^systemctl ' "$host_log" || true)" -eq 0
}

test_restore_swap_recovery_and_host_move() {
	make_archive_host swap
	sqlite3 "$host_root/var/lib/forgejo/data/forgejo.db" \
		"UPDATE items SET name = 'v2' WHERE id = 1;" || exit 1
	write_instance_env INSTANCE_URL=http://other.test:3412 HTTP_PORT=3412 \
		"BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	: >"$host_log"

	set_stub restore-stamp 20261221T050000Z
	expect_status 0 'restore succeeds over existing instance' \
		aegis_forgejo restore "$good_archive"
	expect 'restore disables forgejo.service before swapping' logged \
		'systemctl disable --now forgejo.service'
	expect 'restore re-enables and starts forgejo.service' logged \
		'systemctl start forgejo.service'
	expect 'restore prints preserved .before-restore directories' \
		output_has "Preserved previous directory: $host_root/var/lib/forgejo.before-restore-20261221T050000Z"
	expect 'restore names configure and setup as the next commands' \
		test "$(tail -n 3 "$command_output")" = 'Continue with:
  sudo aegis-forgejo configure
  sudo aegis-forgejo setup'
	expect 'restored sqlite database has v1 data' test \
		"$(sqlite3 "$host_root/var/lib/forgejo/data/forgejo.db" 'SELECT name FROM items WHERE id=1;')" = v1
	expect 'preserved .before-restore database kept v2 data' test \
		"$(sqlite3 "$host_root/var/lib/forgejo.before-restore-20261221T050000Z/data/forgejo.db" 'SELECT name FROM items WHERE id=1;')" = v2
	expect 'restored instance.local.env has original hostname' grep -qxF \
		'INSTANCE_URL=http://forge.test:3411' "$host_root/etc/aegis-forgejo/instance.local.env"

	rm -rf -- "$host_root/etc/forgejo"
	set_stub restore-stamp 20261221T060000Z
	expect_status 0 'second restore repairs host after interrupted swap' \
		aegis_forgejo restore "$good_archive"
	expect 'repaired host has valid app.ini after second restore' \
		aegis_forgejo configure --check

	mkdir -p "$host/colon-dir" || exit 1
	cp "$good_archive" "$host/colon-dir/2026-12-21T03:30:00Z.tar.zst" || exit 1
	set_stub restore-stamp 20261221T063000Z
	expect_status 0 'restore --verify handles relative archive name with colons' \
		run_in_dir "$host/colon-dir" aegis_forgejo restore --verify \
		2026-12-21T03:30:00Z.tar.zst
	expect_status 0 'restore handles relative archive name with colons' \
		run_in_dir "$host/colon-dir" aegis_forgejo restore \
		2026-12-21T03:30:00Z.tar.zst

	make_archive_host partial-swap
	{
		printf '#!/bin/sh\nreal_mv="%s"\ntarget="%s"\n' \
			"$real_mv" "$host_root/etc/forgejo"
		cat <<'EOF'
for arg in "$@"; do
	[ "$arg" = "$target" ] && exit 1
done
exec "$real_mv" "$@"
EOF
	} >"$host_bin/mv" || exit 1
	chmod +x "$host_bin/mv" || exit 1
	set_stub restore-stamp 20261221T070000Z
	expect_status 1 'restore fails when second directory swap fails' \
		aegis_forgejo restore "$good_archive"
	expect 'partial swap still prints already-preserved directory' \
		output_has "Preserved previous directory: $host_root/var/lib/forgejo.before-restore-20261221T070000Z"
	rm -f -- "$host_bin/mv"

	make_archive_host host-move
	cp "$good_archive" "$host/copied.tar.zst" || exit 1
	rm -rf -- "$host/backup"
	set_stub restore-stamp 20261221T080000Z
	expect_status 0 'host-move restore succeeds when archived BACKUP_DIR is absent' \
		aegis_forgejo restore "$host/copied.tar.zst"
	expect 'host-move restore names configure and setup as the next commands' \
		test "$(tail -n 3 "$command_output")" = 'Continue with:
  sudo aegis-forgejo configure
  sudo aegis-forgejo setup'
}

test_restore_verify() {
	make_archive_host verify
	snapshot_before=$(snapshot_host)
	expect_status 0 'restore --verify succeeds with .git branch and packages/tmp' \
		aegis_forgejo restore --verify "$good_archive"
	expect 'restore --verify prints Verified backup line' \
		output_has "Verified backup: $good_archive"
	expect 'restore --verify removes scratch directory in BACKUP_DIR' test -z \
		"$(find "$host/backup" -maxdepth 1 -name '.aegis-forgejo-verify.*')"
	expect 'restore --verify leaves host files unchanged' test \
		"$(snapshot_host)" = "$snapshot_before"

	bs_dir=$host/'back\dir'
	mkdir -p "$bs_dir" || exit 1
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		"BACKUP_DIR=$bs_dir"
	expect_status 0 'restore --verify handles BACKUP_DIR containing backslash' \
		aegis_forgejo restore --verify "$good_archive"
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		"BACKUP_DIR=$host/backup"

	ro_root=$host/ro-archive
	mkdir -p "$ro_root" || exit 1
	tar --force-local -I zstd -xf "$good_archive" -C "$ro_root" || exit 1
	mkdir -p "$ro_root/var/lib/forgejo/readonly" || exit 1
	printf 'x\n' >"$ro_root/var/lib/forgejo/readonly/file"
	chmod 500 "$ro_root/var/lib/forgejo/readonly" || exit 1
	pack_bad_tree "$host/backup/ro.tar.zst" "$ro_root"
	chmod 700 "$ro_root/var/lib/forgejo/readonly" || exit 1
	expect_status 0 'restore --verify cleans up extracted mode 500 directories' \
		aegis_forgejo restore --verify "$host/backup/ro.tar.zst"
	expect 'verify removed scratch dir containing mode 500 dir' test -z \
		"$(find "$host/backup" -maxdepth 1 -name '.aegis-forgejo-verify.*')"

	snapshot_before_failures=$(snapshot_host)

	bad_root=$host/corrupt-db
	mkdir -p "$bad_root" || exit 1
	tar --force-local -I zstd -xf "$good_archive" -C "$bad_root" || exit 1
	printf 'corrupted-sqlite-header' >"$bad_root/var/lib/forgejo/data/forgejo.db"
	pack_bad_tree "$host/backup/bad-db.tar.zst" "$bad_root"
	expect_status 1 'restore --verify fails on corrupted sqlite database' \
		aegis_forgejo restore --verify "$host/backup/bad-db.tar.zst"
	expect 'restore --verify cleans up scratch dir after db failure' test -z \
		"$(find "$host/backup" -maxdepth 1 -name '.aegis-forgejo-verify.*')"

	bad_pkg=$host/corrupt-pkg
	mkdir -p "$bad_pkg" || exit 1
	tar --force-local -I zstd -xf "$good_archive" -C "$bad_pkg" || exit 1
	printf 'tampered' >"$bad_pkg/var/lib/forgejo/data/packages/$(printf '%s' "$pkg_hash" | cut -c1-2)/$(printf '%s' "$pkg_hash" | cut -c3-4)/$pkg_hash"
	pack_bad_tree "$host/backup/bad-pkg.tar.zst" "$bad_pkg"
	expect_status 1 'restore --verify fails on mismatched package checksum' \
		aegis_forgejo restore --verify "$host/backup/bad-pkg.tar.zst"
	expect 'package failure reports checksum mismatch' \
		output_has 'package checksum mismatch'

	bad_git=$host/corrupt-git
	mkdir -p "$bad_git" || exit 1
	tar --force-local -I zstd -xf "$good_archive" -C "$bad_git" || exit 1
	git_obj=$(find "$bad_git/var/lib/forgejo/data/forgejo-repositories/owner/demo.git/objects" -type f | head -n 1)
	chmod u+w "$git_obj" || exit 1
	printf 'corrupt-object' >"$git_obj"
	pack_bad_tree "$host/backup/bad-git.tar.zst" "$bad_git"
	expect_status 1 'restore --verify fails on corrupted git repository' \
		aegis_forgejo restore --verify "$host/backup/bad-git.tar.zst"
	expect 'git failure reports git fsck failed' output_has 'git fsck failed'

	{
		printf '#!/bin/sh\nreal_find="%s"\n' "$real_find"
		cat <<'EOF'
case " $* " in
	*' -type l '*) exit 1 ;;
esac
exec "$real_find" "$@"
EOF
	} >"$host_bin/find" || exit 1
	chmod +x "$host_bin/find" || exit 1
	expect_status 1 'restore --verify fails when package symlink find fails' \
		aegis_forgejo restore --verify "$good_archive"
	expect 'symlink find failure reports package inspection error' \
		output_has 'cannot inspect var/lib/forgejo/data/packages'
	rm -f -- "$host_bin/find"

	expect 'all --verify failures left host files unchanged' test \
		"$(snapshot_host)" = "$snapshot_before_failures"
	expect 'all --verify failures removed scratch directories' test -z \
		"$(find "$host/backup" -maxdepth 1 -name '.aegis-forgejo-verify.*')"

	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 BACKUP_DIR=
	snapshot_unset=$(snapshot_host)
	expect_status 1 'restore --verify fails when BACKUP_DIR is unset' \
		aegis_forgejo restore --verify "$good_archive"
	expect 'unset BACKUP_DIR --verify failure left host files unchanged' test \
		"$(snapshot_host)" = "$snapshot_unset"
}

test_restore_rejects_bad_archives_before_changes
test_restore_swap_recovery_and_host_move
test_restore_verify
finish_tests
