#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
bin="$root/modules/home/XDG_BIN_HOME.home"
failures=0

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

mkdir -p "$tmp/env" "$tmp/env-empty" "$tmp/env-ifs" "$tmp/env-ifs-save" \
	"$tmp/env-ifs-seen" "$tmp/env-ret" "$tmp/env-fail" "$tmp/env-broken" ||
	exit 1
printf 'SOURCEIN_FIXTURE=loaded\n' >"$tmp/env/a.env" || exit 1
printf 'IFS=:\nSOURCEIN_IFS_FIXTURE=loaded\n' >"$tmp/env-ifs/01-set-ifs.env" ||
	exit 1
cat <<'EOF' >"$tmp/env-ifs/02-after.env" || exit 1
if [ -n "${SOURCEIN_IFS_ENV_LOG:-}" ]; then
	env >>"$SOURCEIN_IFS_ENV_LOG"
fi
EOF
cat <<'EOF' >"$tmp/env-ifs-save/01-save-restore.env" || exit 1
_fixture_old_ifs="$IFS"
IFS=:
IFS="$_fixture_old_ifs"
unset -v _fixture_old_ifs
SOURCEIN_IFS_SAVE_FIXTURE=loaded
EOF
cp "$tmp/env-ifs/02-after.env" "$tmp/env-ifs-save/02-after.env" || exit 1
cat <<'EOF' >"$tmp/env-ifs-seen/01-first.env" || exit 1
printf '1:[%s]\n' "${IFS-unset}" >>"$SOURCEIN_SEEN_LOG"
EOF
cat <<'EOF' >"$tmp/env-ifs-seen/02-second.env" || exit 1
printf '2:[%s]\n' "${IFS-unset}" >>"$SOURCEIN_SEEN_LOG"
EOF
printf 'ret=from_file\nf=from_file\n' >"$tmp/env-ret/01-set-ret.env" || exit 1
cat <<'EOF' >"$tmp/env-ret/02-after.env" || exit 1
env >>"$SOURCEIN_RET_ENV_LOG"
EOF
printf 'IFS=:\nreturn 7\n' >"$tmp/env-fail/01-fail.env" || exit 1
cat <<'EOF' >"$tmp/env-fail/02-ok.env" || exit 1
AFTER_FAIL_OK=1
env >>"$SOURCEIN_ENV_LOG"
EOF
cat <<'EOF' >"$tmp/env-fail/03-after.env" || exit 1
env >>"$SOURCEIN_ENV_LOG"
EOF
ln -s "$tmp/does-not-exist" "$tmp/env-broken/01-broken.env" || exit 1

default_ifs=$(printf ' \t\nx')
default_ifs=${default_ifs%x}

fail() {
	printf '%s: %s\n' "$1" "$2" >&2
	failures=$((failures + 1))
}

run_env_shell() {
	spec="$1"
	body="$2"
	shift 2
	case $spec in
		bash-posix) env "$@" bash -o posix -c "$body" ;;
		*) env "$@" "$spec" -c "$body" ;;
	esac
}

shell_unexports_ifs() {
	# dash <= 0.5.12 (Ubuntu 24.04) keeps VEXPORT on static IFS across unset
	# and has no unexport builtin; dash 0.5.13+, bash and zsh clear it.
	# shellcheck disable=SC2016 # the child shell expands them
	run_env_shell "$1" '
		set -a; IFS=:; set +a
		[ -n "${ZSH_VERSION:-}" ] && typeset -g +x IFS
		unset -v IFS; IFS=";"
		! env | grep -q "^IFS="' -u IFS
}

environment_after_allexport_sourcein() {
	# shellcheck disable=SC2016 # the child shell expands them
	body='
		set -a
		. "$SOURCEIN" || exit
		env
		for name in _sourcein_old_ifs _sourcein_ret f ret; do
			eval "[ -z \"\${$name+set}\" ]" || printf "LEAKED_VAR=%s\n" "$name"
		done
		command -v _sourcein_capture_fail >/dev/null 2>&1 &&
			printf "LEAKED_FN=_sourcein_capture_fail\n"
		exit 0'
	run_env_shell "$1" "$body" -u IFS DIR="$tmp/env" REGEX='.*\.env' \
		QUIET=1 SOURCEIN="$bin/sourcein"
}

sourcein_fail_and_helper_exports() {
	target="$1"
	can_unexport="$2"
	log="$tmp/sourcein-fail-$target.log"
	rm -f -- "$log"
	if [ "$can_unexport" -eq 1 ]; then
		printf_pat='^(IFS|ret|_sourcein_ret)='
		log_pat='^(f|ret|_sourcein_ret|_sourcein_old_ifs|IFS)='
	else
		printf_pat='^(ret|_sourcein_ret)='
		log_pat='^(f|ret|_sourcein_ret|_sourcein_old_ifs)='
	fi
	# shellcheck disable=SC2016 # the child shell expands them
	body='
		IFS=";"
		printf() {
			case $- in *a*) command printf "ALLEXPORT_ON_IN_PRINTF\n" ;; esac
			[ "${IFS-unset}" = ";" ] || command printf "BAD_IFS_IN_PRINTF=[%s]\n" "${IFS-unset}"
			env | grep -qE "$PRINTF_PAT" && command printf "EXPORTED_IN_PRINTF\n"
			command printf "$@"
		}
		set -a
		. "$SOURCEIN" || exit
		for name in _sourcein_old_ifs _sourcein_ret f ret; do
			eval "[ -z \"\${$name+set}\" ]" || printf "LEAKED_VAR=%s\n" "$name"
		done
		command -v _sourcein_capture_fail >/dev/null 2>&1 &&
			command printf "LEAKED_FN=_sourcein_capture_fail\n"
		exit 0'
	out=$(run_env_shell "$target" "$body" -u IFS DIR="$tmp/env-fail" \
		REGEX='.*\.env' QUIET=1 SOURCEIN="$bin/sourcein" \
		SOURCEIN_ENV_LOG="$log" PRINTF_PAT="$printf_pat") || return 1
	printf '%s\n' "$out" | grep -qF "Return value of $tmp/env-fail/01-fail.env is 7" ||
		fail "$target" "sourcein should report non-zero return status, got: $out"
	printf '%s\n' "$out" | grep -qE '^(ALLEXPORT_ON_IN_PRINTF|BAD_IFS_IN_PRINTF|EXPORTED_IN_PRINTF|LEAKED_)' &&
		fail "$target" "sourcein leaked state during or after failing file: $out"
	[ -s "$log" ] || {
		fail "$target" "sourcein did not record child env after failing file"
		return 0
	}
	grep -qx 'AFTER_FAIL_OK=1' "$log" ||
		fail "$target" "sourcein did not continue exporting variables after failing file"
	grep -qE "$log_pat" "$log" &&
		fail "$target" "sourcein exported helper variables into sourced child env"
	return 0
}

sourcein_broken_symlink() {
	target="$1"
	# shellcheck disable=SC2016 # the child shell expands them
	body='
		IFS=";"
		printf() {
			[ "${IFS-unset}" = ";" ] || command printf "BAD_IFS_IN_PRINTF=[%s]\n" "${IFS-unset}"
			if env | grep -qE "^(IFS|_sourcein_ret)="; then
				command printf "EXPORTED_IN_PRINTF\n"
			fi
			command printf "$@"
		}
		set -a
		. "$SOURCEIN" || exit
		if env | grep -q "^IFS="; then
			command printf "EXPORTED_AFTER\n"
		fi
		[ "${IFS-unset}" = ";" ] || command printf "BAD_IFS_AFTER=[%s]\n" "${IFS-unset}"'
	out=$(run_env_shell "$target" "$body" -u IFS DIR="$tmp/env-broken" \
		REGEX='.*\.env' QUIET=1 SOURCEIN="$bin/sourcein") || return 1
	printf '%s\n' "$out" | grep -qF "Return value of $tmp/env-broken/01-broken.env is 1" ||
		fail "$target" "sourcein should report broken symlink status 1, got: $out"
	if printf '%s\n' "$out" | grep -qE '^(BAD_IFS_|EXPORTED_)'; then
		fail "$target" "sourcein corrupted IFS on broken symlink: $out"
	fi
}

sourcein_ret_and_f_isolation() {
	target="$1"
	log="$tmp/sourcein-ret-$target.log"
	rm -f -- "$log"
	# shellcheck disable=SC2016 # the child shell expands them
	body='set -a; . "$SOURCEIN" || exit'
	run_env_shell "$target" "$body" -u IFS DIR="$tmp/env-ret" \
		REGEX='.*\.env' QUIET=1 SOURCEIN="$bin/sourcein" \
		SOURCEIN_RET_ENV_LOG="$log" || return 1
	[ -s "$log" ] || {
		fail "$target" "sourcein did not record child env for ret/f fixture"
		return 0
	}
	grep -qx 'ret=0' "$log" &&
		fail "$target" "sourcein leaked ret=0 after sourced file set ret"
	grep -qx 'ret=from_file' "$log" ||
		fail "$target" "sourcein clobbered ret set by sourced file"
	grep -q '^f=' "$log" &&
		fail "$target" "sourcein exported f into subsequent sourced file"
	return 0
}

sourcein_caller_ifs_seen() {
	target="$1"
	for caller_ifs_val in ';' unset; do
		log="$tmp/ifs-seen-$target-$caller_ifs_val.log"
		rm -f -- "$log"
		# shellcheck disable=SC2016 # the child shell expands them
		body='
			case $CALLER_IFS in
				unset) unset -v IFS ;;
				*) IFS=$CALLER_IFS ;;
			esac
			set -a
			. "$SOURCEIN" || exit'
		if ! run_env_shell "$target" "$body" -u IFS DIR="$tmp/env-ifs-seen" \
			REGEX='.*\.env' QUIET=1 SOURCEIN="$bin/sourcein" \
			CALLER_IFS="$caller_ifs_val" SOURCEIN_SEEN_LOG="$log"; then
			fail "$target" "sourcein failed in IFS-seen check ($caller_ifs_val)"
			continue
		fi
		expected=$(printf '1:[%s]\n2:[%s]' "$caller_ifs_val" "$caller_ifs_val")
		actual=$(cat "$log")
		[ "$actual" = "$expected" ] ||
			fail "$target" "both files should see caller IFS ($caller_ifs_val), got: $actual"
	done
}

caller_ifs_after_sourcein() {
	rm -f -- "$5"
	# shellcheck disable=SC2016 # the child shell expands them
	body='
		case $CALLER_IFS in
			unset) unset -v IFS ;;
			empty) IFS="" ;;
			default) IFS=$(printf " \t\nx"); IFS=${IFS%x} ;;
			*) IFS=$CALLER_IFS ;;
		esac
		set -a
		. "$SOURCEIN" || exit
		if [ -n "$EXPECT_VAR" ] && ! env | grep -qx "$EXPECT_VAR=loaded"; then
			printf "MISSING_%s" "$EXPECT_VAR"
			exit 4
		fi
		if [ "$CHECK_IFS_EXPORT" = 1 ] && env | grep -q "^IFS="; then
			printf "EXPORTED_IFS"
			exit 2
		fi
		for name in _sourcein_old_ifs _sourcein_ret f ret; do
			eval "[ -z \"\${$name+set}\" ]" || {
				printf "LEAKED_%s" "$name"
				exit 3
			}
		done
		printf "[%s]" "${IFS-unset}"'
	run_env_shell "$1" "$body" -u IFS DIR="$2" REGEX='.*\.env' QUIET=1 \
		SOURCEIN="$bin/sourcein" CALLER_IFS="$3" EXPECT_VAR="$4" \
		SOURCEIN_IFS_ENV_LOG="$5" CHECK_IFS_EXPORT="$6"
}

unexport_shells=0
for shell in sh dash bash bash-posix zsh; do
	case $shell in
		bash-posix) command -v bash >/dev/null 2>&1 || continue ;;
		*) command -v "$shell" >/dev/null 2>&1 || continue ;;
	esac
	can_unexport=0
	if shell_unexports_ifs "$shell"; then
		can_unexport=1
		unexport_shells=$((unexport_shells + 1))
	fi

	if environment=$(environment_after_allexport_sourcein "$shell"); then
		printf '%s\n' "$environment" | grep -q '^IFS=' &&
			fail "$shell" 'sourcein should not export IFS'
		printf '%s\n' "$environment" | grep -q '^LEAKED_' &&
			fail "$shell" 'sourcein should unset helper variables and functions'
		printf '%s\n' "$environment" | grep -qx 'SOURCEIN_FIXTURE=loaded' ||
			fail "$shell" 'sourcein should export the sourced variables'
	else
		fail "$shell" 'sourcein failed'
	fi

	sourcein_fail_and_helper_exports "$shell" "$can_unexport" ||
		fail "$shell" 'sourcein fail-helper test failed'
	sourcein_broken_symlink "$shell" ||
		fail "$shell" 'sourcein broken symlink test failed'
	sourcein_ret_and_f_isolation "$shell" ||
		fail "$shell" 'sourcein ret/f isolation test failed'
	sourcein_caller_ifs_seen "$shell"

	for dir in "$tmp/env" "$tmp/env-empty" "$tmp/env-ifs" "$tmp/env-ifs-save"; do
		case $dir in
			*/env-ifs) expect_var=SOURCEIN_IFS_FIXTURE ;;
			*/env-ifs-save) expect_var=SOURCEIN_IFS_SAVE_FIXTURE ;;
			*/env-empty) expect_var= ;;
			*) expect_var=SOURCEIN_FIXTURE ;;
		esac
		for caller_ifs in default empty : unset; do
			case $caller_ifs in
				default) expected="[$default_ifs]" ;;
				empty) expected='[]' ;;
				*) expected="[$caller_ifs]" ;;
			esac
			check_ifs_export=1
			case $dir in
				*/env-ifs | */env-ifs-save)
					[ "$can_unexport" -eq 0 ] && [ "$caller_ifs" != unset ] && check_ifs_export=0
					;;
			esac
			ifs_log="$tmp/ifs-after-$shell-$caller_ifs.log"
			if actual=$(caller_ifs_after_sourcein "$shell" "$dir" "$caller_ifs" "$expect_var" "$ifs_log" "$check_ifs_export"); then
				[ "$actual" = "$expected" ] ||
					fail "$shell ($dir)" "sourcein should restore IFS $expected, got $actual"
			else
				fail "$shell ($dir)" "sourcein IFS check ($caller_ifs) failed: $actual"
			fi
			case $dir in
				*/env-ifs | */env-ifs-save)
					[ -s "$ifs_log" ] ||
						fail "$shell ($dir/$caller_ifs)" "did not record 02-after.env child env"
					[ "$check_ifs_export" -eq 1 ] && grep -q '^IFS=' "$ifs_log" &&
						fail "$shell ($dir/$caller_ifs)" "sourcein leaked exported IFS to subsequent file"
					;;
			esac
		done
	done
done

[ "$unexport_shells" -gt 0 ] || fail test 'no shell supported unexporting IFS'
[ "$failures" -eq 0 ]
