#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=llama-cpp-helpers.sh
. "$(dirname -- "$0")/llama-cpp-helpers.sh"

host_root="$scratch/root"
host_bin="$scratch/bin"
steps="$scratch/steps"
data_home="$scratch/data"
staged="$data_home/llama-cpp/bin/llama-server"
target="$host_root/usr/local/bin/llama-server"
mkdir -p "$host_bin" "$steps" "$data_home/llama-cpp/bin" || exit 1

expect_text '.tags contains ai' 'ai' "$(cat "$llama_module/.tags")"
expect_status 0 '.condition succeeds when linux is set' \
	env -i linux=1 /bin/sh -c "$(cat "$llama_module/.condition")"
expect_status 1 '.condition fails when linux is unset' \
	env -i /bin/sh -c "$(cat "$llama_module/.condition")"
# shellcheck disable=SC2016
expect '.dependencies lists required Linux modules' \
	test "$(cat "$llama_module/.dependencies")" = "$(printf 'xdg ? [ "$linux" ]\nsys ? [ "$linux" ]\ncuda ? [ "$linux" ]\ngcc ? [ "$linux" ]\ngit ? [ "$linux" ]\nssl ? [ "$linux" ]')"

cat >"$host_bin/pacman" <<'EOF' || exit 1
#!/bin/sh
if [ "${1:-}" = -Q ]; then
	[ "${STUB_PACMAN_INSTALLED:-0}" = 1 ]
	exit $?
fi
printf '%s\n' "$*" >"$STUB_PACMAN_LOG"
EOF
chmod +x "$host_bin/pacman"

pacman_log="$scratch/pacman.log"
expect_status 0 '0.root.pacman.sh.condition runs when packages missing' \
	env PATH="$host_bin:/usr/bin:/bin" STUB_PACMAN_INSTALLED=0 \
	sh "$llama_module/0.root.pacman.sh.condition"
expect_status 1 '0.root.pacman.sh.condition skips when packages installed' \
	env PATH="$host_bin:/usr/bin:/bin" STUB_PACMAN_INSTALLED=1 \
	sh "$llama_module/0.root.pacman.sh.condition"
expect_status 0 '0.root.pacman.sh installs cmake and ninja' \
	env PATH="$host_bin:/usr/bin:/bin" STUB_PACMAN_LOG="$pacman_log" \
	sh "$llama_module/0.root.pacman.sh"
expect_text 'pacman call installs cmake and ninja' \
	'-Syu --needed --noconfirm cmake ninja' "$(cat "$pacman_log")"

me_ug="$(id -un):$(id -gn)"
for step in 2.root.sh 2.root.sh.condition u1.root.sh u1.root.sh.condition r0.root.sh; do
	sed -e "s|/usr/local/bin/|$host_root&|g" \
		-e "s|root:root|$me_ug|g" \
		"$llama_module/$step" >"$steps/$step" || exit 1
	chmod +x "$steps/$step"
done

# shellcheck disable=SC2329
is_regular_file() {
	[ ! -L "$1" ] && [ -f "$1" ]
}

# shellcheck disable=SC2329
are_regular_files() {
	is_regular_file "$1" && is_regular_file "$2"
}

# shellcheck disable=SC2329
run_root_install_umask_077() {
	(
		umask 077
		XDG_DATA_HOME="$data_home" sh "$steps/2.root.sh"
	)
}

expect '2.root.sh.condition and u1.root.sh.condition are regular files' \
	are_regular_files \
	"$llama_module/2.root.sh.condition" "$llama_module/u1.root.sh.condition"

# shellcheck disable=SC2329
run_root_step() {
	step=$1
	shift
	(
		cd "$llama_module" &&
			env XDG_DATA_HOME="$data_home" "$@" sh "$steps/$step"
	)
}

expect_status 1 '2.root.sh.condition skips (exit 1) when staged binary missing' \
	run_root_step 2.root.sh.condition
expect_status 1 'u1.root.sh.condition skips (exit 1) when staged binary missing' \
	run_root_step u1.root.sh.condition

printf '#!/bin/sh\necho v1\n' >"$staged"
chmod 0755 "$staged"

expect_status 0 '2.root.sh.condition triggers before first install' \
	run_root_step 2.root.sh.condition
expect_status 0 '2.root.sh installs under umask 077 creating 0755 dir and binary' \
	run_root_install_umask_077
expect 'installed target matches staged binary' cmp -s "$staged" "$target"
expect_text 'target dir created with mode 755 under umask 077' \
	'755' "$(stat -c '%a' "$host_root/usr/local/bin")"
expect_text 'target binary installed with mode 755' \
	'755' "$(stat -c '%a' "$target")"
expect_status 1 '2.root.sh.condition skips after install' \
	run_root_step 2.root.sh.condition
expect_status 1 'u1.root.sh.condition skips after install' \
	run_root_step u1.root.sh.condition

printf '#!/bin/sh\necho v2\n' >"$staged"
expect_status 0 'u1.root.sh.condition triggers after staged update' \
	run_root_step u1.root.sh.condition
expect_status 0 'u1.root.sh runs rewritten sibling 2.root.sh' \
	run_root_step u1.root.sh
expect 'u1.root.sh updated rewritten target' cmp -s "$staged" "$target"
expect_status 1 'u1.root.sh.condition skips after update' \
	run_root_step u1.root.sh.condition

chmod 0700 "$target"
expect_status 0 '2.root.sh.condition triggers on mode mismatch' \
	run_root_step 2.root.sh.condition
expect_status 0 '2.root.sh repairs mode' run_root_step 2.root.sh
expect_text 'mode repaired to 755' '755' "$(stat -c '%a' "$target")"

rm -f "$target"
ln -s "$staged" "$target"
expect_status 0 '2.root.sh.condition triggers when target is symlink' \
	run_root_step 2.root.sh.condition
expect_status 0 '2.root.sh replaces symlink target with regular file' \
	run_root_step 2.root.sh
expect 'target is no longer a symlink' test ! -L "$target"

sym_target_dir="$scratch/target-dir-link"
mkdir -p "$sym_target_dir" || exit 1
rm -f "$target"
ln -s "$sym_target_dir" "$target"
expect_status 0 '2.root.sh.condition triggers on symlink-to-directory target' \
	run_root_step 2.root.sh.condition
expect_status 0 '2.root.sh replaces symlink-to-directory target with regular file' \
	run_root_step 2.root.sh
expect 'symlink-to-directory target replaced by regular file' \
	is_regular_file "$target"
expect 'referenced directory untouched' test -d "$sym_target_dir"

root_stubs="$scratch/root-stubs"
runuser_log="$scratch/runuser.log"
mkdir -p "$root_stubs" || exit 1
cat >"$root_stubs/id" <<'EOF' || exit 1
#!/bin/sh
if [ "${1:-}" = -u ]; then
	printf '0\n'
	exit 0
fi
exec /usr/bin/id "$@"
EOF
cat >"$root_stubs/runuser" <<EOF || exit 1
#!/bin/sh
printf '%s\n' "\$*" >>"$runuser_log"
shift 3
exec "\$@"
EOF
chmod +x "$root_stubs/id" "$root_stubs/runuser"

: >"$runuser_log"
expect_status 1 '2.root.sh.condition uses runuser when uid 0 with SUDO_USER' \
	run_root_step 2.root.sh.condition PATH="$root_stubs:/usr/bin:/bin" SUDO_USER="$(id -un)"
expect 'condition invoked runuser' test -s "$runuser_log"

: >"$runuser_log"
expect_status 0 '2.root.sh uses runuser when uid 0 with SUDO_USER' \
	run_root_step 2.root.sh PATH="$root_stubs:/usr/bin:/bin" SUDO_USER="$(id -un)"
expect '2.root.sh invoked runuser' test -s "$runuser_log"

expect_status 1 '2.root.sh refuses staged binary owned by another user' \
	run_root_step 2.root.sh SUDO_USER=nonexistent_other_owner

: >"$staged"
chmod 0755 "$staged"
expect_status 1 '2.root.sh refuses 0-byte staged binary' run_root_step 2.root.sh

rm -f "$staged"
ln -s "$target" "$staged"
expect_status 2 '2.root.sh.condition exits 2 on symlinked staged binary' \
	run_root_step 2.root.sh.condition
expect_status 1 '2.root.sh refuses symlinked staged binary' run_root_step 2.root.sh
rm -f "$staged"

sym_data="$scratch/sym-data"
ln -s "$data_home" "$sym_data"
expect_status 2 '2.root.sh.condition exits 2 on symlinked XDG_DATA_HOME' \
	env XDG_DATA_HOME="$sym_data" sh "$steps/2.root.sh.condition"
expect_status 2 '2.root.sh.condition exits 2 on symlinked XDG_DATA_HOME with trailing slash' \
	env XDG_DATA_HOME="$sym_data/" sh "$steps/2.root.sh.condition"
expect_status 2 '2.root.sh.condition exits 2 on relative XDG_DATA_HOME' \
	env XDG_DATA_HOME="relative/data" sh "$steps/2.root.sh.condition"
expect_status 1 '2.root.sh refuses symlinked XDG_DATA_HOME' \
	env XDG_DATA_HOME="$sym_data" sh "$steps/2.root.sh"
expect_status 1 '2.root.sh refuses symlinked XDG_DATA_HOME with trailing slash' \
	env XDG_DATA_HOME="$sym_data/" sh "$steps/2.root.sh"
expect_status 1 '2.root.sh refuses empty XDG_DATA_HOME' \
	env XDG_DATA_HOME="" sh "$steps/2.root.sh"

printf '#!/bin/sh\necho keep\n' >"$host_root/usr/local/bin/other-tool"
: >"$host_root/usr/local/bin/.llama-server.stale"
expect_status 0 'r0.root.sh removes target and stale temp files' \
	run_root_step r0.root.sh
expect 'target removed' test ! -e "$target"
expect 'stale temp file removed' test ! -e "$host_root/usr/local/bin/.llama-server.stale"
expect 'sibling binary kept' test -f "$host_root/usr/local/bin/other-tool"

finish_tests
