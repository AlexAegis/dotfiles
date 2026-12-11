#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
bin="$root/modules/home/XDG_BIN_HOME.home"
failures=0

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

module_bin="$tmp/modules/home/XDG_BIN_HOME.home"
mkdir -p "$tmp/bin" "$module_bin" "$tmp/modules/xdg" \
	"$tmp/config/environment.d" "$tmp/config/alias.d" "$tmp/config/rc.d" ||
	exit 1
cat <<'EOF' >"$tmp/config/a.env" || exit 1
LOADENV_FIXTURE=loaded
if [ -n "${LOADENV_ENV_LOG:-}" ]; then
	env >>"$LOADENV_ENV_LOG"
fi
EOF
cat <<'EOF' >"$tmp/config/rc.d/a.sh" || exit 1
RC_FIXTURE=loaded
if [ -n "${LOADENV_RC_ENV_LOG:-}" ]; then
	env >>"$LOADENV_RC_ENV_LOG"
fi
EOF
printf 'XDG_FIXTURE=loaded\n' >"$tmp/modules/xdg/e.user.sh" || exit 1
cp "$bin/loadenv" "$bin/sourcein" "$module_bin/" || exit 1
for script in loadenv sourcein; do
	ln -s "../modules/home/XDG_BIN_HOME.home/$script" "$tmp/bin/$script" ||
		exit 1
done

fail() {
	printf '%s: %s\n' "$1" "$2" >&2
	failures=$((failures + 1))
}

run_env_shell() {
	spec="$1"
	body="$2"
	arg0="$3"
	shift 3
	if [ -n "$arg0" ]; then
		case $spec in
			bash-posix) env "$@" bash -o posix -c "$body" "$arg0" ;;
			*) env "$@" "$spec" -c "$body" "$arg0" ;;
		esac
	else
		case $spec in
			bash-posix) env "$@" bash -o posix -c "$body" ;;
			*) env "$@" "$spec" -c "$body" ;;
		esac
	fi
}

names_left_by_loadenv() {
	arg0=
	[ "$2" = loadenv ] && arg0="$tmp/bin/loadenv"
	# shellcheck disable=SC2016 # the child shell expands them
	body='
		before=$(env | sed "s/=.*//" | sort)
		set -a
		. "$XDG_BIN_HOME/loadenv" || exit
		env | sed "s/=.*//" | sort | grep -vxF -e OLDPWD -e "$before"
		for name in DIR REGEX script_location script_link_location \
			current_pwd loadenv_rc_exts loadenv_source_rc ext \
			_loadenv_had_dir _loadenv_old_dir \
			_loadenv_had_regex _loadenv_old_regex \
			_sourcein_old_ifs _sourcein_ret f ret; do
			eval "[ -z \"\${$name+set}\" ]" || printf "%s\n" "$name"
		done
		command -v _sourcein_capture_fail >/dev/null 2>&1 &&
			printf "_sourcein_capture_fail\n"
		exit 0'
	run_env_shell "$1" "$body" "$arg0" -i PATH="$PATH" HOME="$tmp" QUIET=1 \
		XDG_CONFIG_HOME="$tmp/config" XDG_BIN_HOME="$tmp/bin"
}

loadenv_child_env_clean() {
	target="$1"
	arg0_label="$2"
	arg0=
	[ "$arg0_label" = loadenv ] && arg0="$tmp/bin/loadenv"
	env_log="$tmp/loadenv-env-$target-$arg0_label.log"
	rc_log="$tmp/loadenv-rc-$target-$arg0_label.log"
	rm -f -- "$env_log" "$rc_log"
	# shellcheck disable=SC2016 # the child shell expands them
	body='set -a; . "$XDG_BIN_HOME/loadenv" || exit'
	run_env_shell "$target" "$body" "$arg0" -i PATH="$PATH" HOME="$tmp" QUIET=1 \
		XDG_CONFIG_HOME="$tmp/config" XDG_BIN_HOME="$tmp/bin" \
		LOADENV_ENV_LOG="$env_log" LOADENV_RC_ENV_LOG="$rc_log" || return 1
	for log in "$env_log" "$rc_log"; do
		[ -s "$log" ] || {
			fail "$target ($arg0_label)" "did not record child env in $log"
			continue
		}
		if grep -qE '^((script_location|script_link_location|current_pwd|DIR|REGEX|f|ret|_sourcein_ret|IFS|_sourcein_old_ifs|ext)=|(_loadenv_|loadenv_))' "$log"; then
			fail "$target ($arg0_label)" "loadenv exported helper variables into child env"
		fi
	done
}

caller_dir_regex_after_loadenv() {
	# shellcheck disable=SC2016 # the child shell expands them
	body='
		case $MODE in
			exported) export DIR=caller_dir REGEX=caller_regex ;;
			local) DIR=caller_dir; REGEX=caller_regex ;;
			empty) DIR=""; REGEX="" ;;
			unset) unset -v DIR REGEX ;;
		esac
		set -a
		. "$XDG_BIN_HOME/loadenv" || exit
		env | grep -qx "LOADENV_FIXTURE=loaded" || exit 4
		env_dir=no
		env_regex=no
		env | grep -qx "DIR=caller_dir" && env_dir=yes
		env | grep -qx "REGEX=caller_regex" && env_regex=yes
		env | grep -q "^DIR=" && [ "$env_dir" = no ] && env_dir=other
		env | grep -q "^REGEX=" && [ "$env_regex" = no ] && env_regex=other
		printf "DIR=%s REGEX=%s ENV_DIR=%s ENV_REGEX=%s" \
			"${DIR-__unset__}" "${REGEX-__unset__}" "$env_dir" "$env_regex"'
	run_env_shell "$1" "$body" "$tmp/bin/loadenv" -i PATH="$PATH" HOME="$tmp" \
		QUIET=1 XDG_CONFIG_HOME="$tmp/config" XDG_BIN_HOME="$tmp/bin" MODE="$2"
}

check_dir_regex_mode() {
	target_shell="$1"
	target_mode="$2"
	case $target_mode in
		exported) expected='DIR=caller_dir REGEX=caller_regex ENV_DIR=yes ENV_REGEX=yes' ;;
		local) expected='DIR=caller_dir REGEX=caller_regex ENV_DIR=no ENV_REGEX=no' ;;
		empty) expected='DIR= REGEX= ENV_DIR=no ENV_REGEX=no' ;;
		unset) expected='DIR=__unset__ REGEX=__unset__ ENV_DIR=no ENV_REGEX=no' ;;
	esac
	if actual=$(caller_dir_regex_after_loadenv "$target_shell" "$target_mode"); then
		[ "$actual" = "$expected" ] ||
			fail "$target_shell" "loadenv $target_mode DIR/REGEX expected [$expected], got [$actual]"
	else
		fail "$target_shell" "loadenv failed in DIR/REGEX $target_mode test"
	fi
}

for shell in sh dash bash bash-posix zsh; do
	case $shell in
		bash-posix) command -v bash >/dev/null 2>&1 || continue ;;
		*) command -v "$shell" >/dev/null 2>&1 || continue ;;
	esac

	for arg0_mode in loadenv default; do
		if names=$(names_left_by_loadenv "$shell" "$arg0_mode"); then
			if [ "$arg0_mode" = loadenv ] || [ "$shell" = zsh ]; then
				expected=$(printf '%s\n' LOADENV_FIXTURE RC_FIXTURE XDG_FIXTURE)
			else
				expected=$(printf '%s\n' LOADENV_FIXTURE RC_FIXTURE)
			fi
			[ "$names" = "$expected" ] ||
				fail "$shell ($arg0_mode)" "loadenv should leave only the loaded variables, got: $(
					printf '%s' "$names" | tr '\n' ' '
				)"
		else
			fail "$shell ($arg0_mode)" 'loadenv failed'
		fi

		loadenv_child_env_clean "$shell" "$arg0_mode" ||
			fail "$shell ($arg0_mode)" 'loadenv child env check failed'
	done

	for mode in exported local empty unset; do
		check_dir_regex_mode "$shell" "$mode"
	done
done

[ "$failures" -eq 0 ]
