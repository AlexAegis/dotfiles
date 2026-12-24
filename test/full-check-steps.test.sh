#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=full-check-helpers.sh
. "$(dirname -- "$0")/full-check-helpers.sh"

host_root=$scratch/root
host_bin=$scratch/bin
steps=$scratch/steps
installed_command=$host_root/usr/local/bin/aegis-full-check
installed_tmpfiles=$host_root/etc/tmpfiles.d/aegis-full-check.conf
installed_lock=$host_root/run/aegis-full-check/lock
mkdir -p "$host_root/run" "$host_bin" "$steps" || exit 1

cat >"$host_bin/systemd-tmpfiles" <<EOF || exit 1
#!/bin/sh
[ "\$*" = "--create $installed_tmpfiles" ] || exit 64
umask 022
mkdir -p "$host_root/run/aegis-full-check"
: >>"$installed_lock"
EOF
chmod +x "$host_bin/systemd-tmpfiles" || exit 1

for step in 0.root.sh 0.root.sh.condition r0.root.sh; do
	sed -e "s|/usr/local/bin/|$host_root&|g" -e "s|/etc/|$host_root&|g" \
		-e "s|/run/|$host_root&|g" -e "s|root:root|$(id -un):$(id -gn)|g" \
		"$full_check_module/$step" >"$steps/$step" || exit 1
	grep -qF -- "$host_root" "$steps/$step" || {
		fail "$step names no path of the host"
		finish_tests
	}
	expect "$step names no path outside the scratch root" sh -c \
		'! sed "s|$2||g" "$1" |
			grep -qE "(^|[^[:alnum:]_./-])/(usr/local|etc|run|var)/"' \
		sh "$steps/$step" "$host_root/[^ ]*"
done

run_step() {
	in_dir "$full_check_module" env "PATH=$host_bin:$PATH" sh "$steps/$1"
}

mode_of() {
	stat -c %a "$1" 2>/dev/null
}

test_install() {
	expect_status 0 'condition: run before the first install' \
		run_step 0.root.sh.condition
	expect_status 0 'install passes under umask 077' sh -c \
		'umask 077; cd "$1" && PATH=$2:$PATH sh "$3"' sh \
		"$full_check_module" "$host_bin" "$steps/0.root.sh"
	expect 'command installed' cmp -s \
		"$full_check_module/resources/aegis-full-check" "$installed_command"
	expect_text 'every user can run the command' 755 \
		"$(mode_of "$installed_command")"
	expect_text 'every user can read the tmpfiles entry' 644 \
		"$(mode_of "$installed_tmpfiles")"
	expect 'lock file created' test -f "$installed_lock"
	expect_status 1 'condition: skip after the install' \
		run_step 0.root.sh.condition
	expect_status 0 'second install passes' run_step 0.root.sh
}

test_condition_finds_a_difference() {
	printf 'changed\n' >>"$installed_command"
	expect_status 0 'condition: run after a change of the command' \
		run_step 0.root.sh.condition
	run_step 0.root.sh || exit 1
	chmod 600 "$installed_tmpfiles" || exit 1
	expect_status 0 'condition: run after a change of a mode' \
		run_step 0.root.sh.condition
	run_step 0.root.sh || exit 1
	rm -f -- "$installed_lock" || exit 1
	expect_status 0 'condition: run without the lock file' \
		run_step 0.root.sh.condition
	run_step 0.root.sh || exit 1
	chmod 600 "$installed_lock" || exit 1
	expect_status 0 'condition: run with a lock file that is not readable' \
		run_step 0.root.sh.condition
	chmod 644 "$installed_lock" || exit 1
	expect_status 1 'condition: skip again' run_step 0.root.sh.condition
}

test_failed_install() {
	mv "$host_bin/systemd-tmpfiles" "$scratch/tmpfiles" || exit 1
	printf '#!/bin/sh\nexit 1\n' >"$host_bin/systemd-tmpfiles"
	chmod +x "$host_bin/systemd-tmpfiles" || exit 1
	expect_status 1 'install fails when systemd-tmpfiles fails' \
		run_step 0.root.sh
	mv -f "$scratch/tmpfiles" "$host_bin/systemd-tmpfiles" || exit 1
}

test_removal() {
	: >"$host_root/etc/tmpfiles.d/other.conf" || exit 1
	expect_status 0 'removal passes' run_step r0.root.sh
	expect 'removal leaves no file of the module' test -z \
		"$(find "$host_root" -name '*full-check*')"
	expect 'removal keeps other files' test -e \
		"$host_root/etc/tmpfiles.d/other.conf"
	expect_status 0 'second removal passes' run_step r0.root.sh
}

test_lock_definition() {
	expect_text 'tmpfiles entry: folder and file of root, readable for all' \
		"$(printf '%s\n' 'd /run/aegis-full-check 0755 root root -' \
			'f /run/aegis-full-check/lock 0644 root root -')" \
		"$(cat "$full_check_module/resources/tmpfiles.conf")"
	expect 'command and tmpfiles entry name the same lock' grep -qx \
		'lock_file=/run/aegis-full-check/lock' \
		"$full_check_module/resources/aegis-full-check"
	if command -v systemd-tmpfiles >/dev/null 2>&1; then
		expect_status 0 'systemd-tmpfiles accepts the entry' \
			systemd-tmpfiles --dry-run --create "--root=$scratch/tmpfiles-root" \
			"$full_check_module/resources/tmpfiles.conf"
	else
		printf 'skip: no systemd-tmpfiles\n'
	fi
}

test_install
test_condition_finds_a_difference
test_failed_install
test_removal
test_lock_definition
finish_tests
