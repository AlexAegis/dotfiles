#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
bin="$root/modules/home/XDG_BIN_HOME.home"
failures=0

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

mkdir -p "$tmp/env-empty" "$tmp/env-ifs" "$tmp/env-fail" || exit 1
printf 'IFS=:\nSOURCEIN_IFS_FIXTURE=loaded\n' >"$tmp/env-ifs/01-set-ifs.env" ||
	exit 1
printf ':\n' >"$tmp/env-ifs/02-after.env" || exit 1
printf 'IFS=:\nreturn 7\n' >"$tmp/env-fail/01-fail.env" || exit 1
cat <<'EOF' >"$tmp/env-fail/02-ok.env" || exit 1
AFTER_FAIL_OK=1
env >>"$SOURCEIN_ENV_LOG"
EOF
cat <<'EOF' >"$tmp/env-fail/03-after.env" || exit 1
env >>"$SOURCEIN_ENV_LOG"
EOF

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

check_local_ifs_preservation() {
	target="$1"
	can_unexport="$2"
	for test_dir in "$tmp/env-ifs" "$tmp/env-empty"; do
		for local_mode in inner unset; do
			check_inner=1
			if [ "$can_unexport" -eq 0 ] && [ "$test_dir" = "$tmp/env-ifs" ] && [ "$local_mode" = inner ]; then
				check_inner=0
			fi
			# shellcheck disable=SC2016 # the child shell expands them
			body='
				IFS="outer"
				wrap() {
					case $LOCAL_MODE in
						inner) local IFS="inner" ;;
						unset) local IFS; unset -v IFS ;;
					esac
					set -a
					. "$SOURCEIN" || return
					if [ "$CHECK_INNER_EXPORT" = 1 ] && env | grep -q "^IFS="; then
						printf "INNER_EXPORTED"
						return 2
					fi
					printf "inner=[%s]" "${IFS-unset}"
				}
				wrap || exit
				env | grep -q "^IFS=" && { printf "OUTER_EXPORTED"; exit 3; }
				printf " outer=[%s]" "${IFS-unset}"'
			case $local_mode in
				inner) expected='inner=[inner] outer=[outer]' ;;
				unset) expected='inner=[unset] outer=[outer]' ;;
			esac
			rc=0
			out=$(run_env_shell "$target" "$body" -u IFS DIR="$test_dir" \
				REGEX='.*\.env' QUIET=1 SOURCEIN="$bin/sourcein" \
				LOCAL_MODE="$local_mode" CHECK_INNER_EXPORT="$check_inner") || rc=$?
			[ "$rc" -eq 0 ] && [ "$out" = "$expected" ] ||
				fail "$target (local $local_mode, $test_dir)" "expected [$expected], got rc=$rc [$out]"
		done
	done
}

check_zsh_function_ifs() {
	for mode_cmd in 'emulate -L sh' 'emulate sh' 'unsetopt GLOBAL_EXPORT'; do
		for test_dir in "$tmp/env-ifs" "$tmp/env-fail"; do
			rm -f -- "$tmp/zsh-fail.log"
			# shellcheck disable=SC2016 # the child shell expands them
			body='
				IFS=";"
				printf() {
					case $- in *a*) command printf "ALLEXPORT_ON_IN_PRINTF\n" ;; esac
					[ "${IFS-unset}" = ";" ] || command printf "BAD_IFS_IN_PRINTF=[%s]\n" "${IFS-unset}"
					if env | grep -qE "^(IFS|ret|_sourcein_ret)="; then
						command printf "EXPORTED_IN_PRINTF\n"
					fi
					command printf "$@"
				}
				wrap() {
					eval "$MODE_CMD"
					set -a
					. "$SOURCEIN" || return
				}
				wrap || exit
				if env | grep -q "^IFS="; then
					command printf "EXPORTED_IFS\n"
					exit 2
				fi
				command printf "FINAL=[%s]\n" "${IFS-unset}"'
			rc=0
			out=$(run_env_shell zsh "$body" -u IFS DIR="$test_dir" \
				REGEX='.*\.env' QUIET=1 SOURCEIN="$bin/sourcein" \
				SOURCEIN_ENV_LOG="$tmp/zsh-fail.log" MODE_CMD="$mode_cmd") || rc=$?
			if [ "$rc" -ne 0 ] ||
				! printf '%s\n' "$out" | grep -qx 'FINAL=\[;\]' ||
				printf '%s\n' "$out" | grep -qE '^(ALLEXPORT_ON_IN_PRINTF|BAD_IFS_IN_PRINTF|EXPORTED_IN_PRINTF|EXPORTED_IFS)'; then
				fail "zsh ($mode_cmd, $test_dir)" "expected FINAL=[;] without exported state, got rc=$rc out=$out"
			fi
			if [ "$test_dir" = "$tmp/env-fail" ]; then
				printf '%s\n' "$out" | grep -qF "Return value of $tmp/env-fail/01-fail.env is 7" ||
					fail "zsh ($mode_cmd, env-fail)" "missing failure report in: $out"
				if [ ! -s "$tmp/zsh-fail.log" ] ||
					! grep -qx 'AFTER_FAIL_OK=1' "$tmp/zsh-fail.log" ||
					grep -q '^IFS=' "$tmp/zsh-fail.log"; then
					fail "zsh ($mode_cmd, env-fail)" "zsh-fail.log missing AFTER_FAIL_OK=1 or leaked IFS"
				fi
			fi
		done

		# shellcheck disable=SC2016 # the child shell expands them
		body='
			IFS="outer"
			wrap() {
				eval "$MODE_CMD"
				local IFS="inner"
				set -a
				. "$SOURCEIN" || return
				env | grep -q "^IFS=" && return 2
				printf "inner=[%s]" "${IFS-unset}"
			}
			wrap || exit
			env | grep -q "^IFS=" && exit 3
			printf " outer=[%s]" "${IFS-unset}"'
		rc=0
		out=$(run_env_shell zsh "$body" -u IFS DIR="$tmp/env-ifs" \
			REGEX='.*\.env' QUIET=1 SOURCEIN="$bin/sourcein" \
			MODE_CMD="$mode_cmd") || rc=$?
		if [ "$rc" -ne 0 ] || [ "$out" != 'inner=[inner] outer=[outer]' ]; then
			fail "zsh local ($mode_cmd)" "expected [inner=[inner] outer=[outer]], got rc=$rc [$out]"
		fi
	done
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
	check_local_ifs_preservation "$shell" "$can_unexport"
	[ "$shell" = zsh ] && check_zsh_function_ifs
done

[ "$unexport_shells" -gt 0 ] || fail test 'no shell supported unexporting IFS'
[ "$failures" -eq 0 ]
