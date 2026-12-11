#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
bin="$root/modules/home/XDG_BIN_HOME.home"
failures=0

tmp=$(mktemp -d) || exit 1
trap 'rm -rf -- "${tmp:?}"' EXIT
trap 'exit 1' HUP INT TERM

module_bin="$tmp/modules/home/XDG_BIN_HOME.home"
mkdir -p "$tmp/env" "$tmp/bin" "$module_bin" "$tmp/modules/xdg" \
	"$tmp/config/environment.d" "$tmp/config/alias.d" "$tmp/config/rc.d" ||
	exit 1
printf 'SOURCEIN_FIXTURE=loaded\n' >"$tmp/env/a.env" || exit 1
printf 'LOADENV_FIXTURE=loaded\n' >"$tmp/config/a.env" || exit 1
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

environment_after_allexport_sourcein() {
	# shellcheck disable=SC2016 # the child shell expands them
	env -u IFS DIR="$tmp/env" REGEX='.*\.env' QUIET=1 SOURCEIN="$bin/sourcein" \
		"$1" -c 'set -a; . "$SOURCEIN"; env'
}

caller_ifs_after_sourcein() {
	# shellcheck disable=SC2016 # the child shell expands them
	env -u IFS DIR="$tmp/env" REGEX='.*\.env' QUIET=1 SOURCEIN="$bin/sourcein" \
		CALLER_IFS="$2" "$1" -c '
			case $CALLER_IFS in unset) unset IFS ;; *) IFS=$CALLER_IFS ;; esac
			set -a
			. "$SOURCEIN"
			printf "[%s]" "${IFS-unset}"'
}

names_left_by_loadenv() {
	# shellcheck disable=SC2016 # the child shell expands them
	env -i PATH="$PATH" HOME="$tmp" QUIET=1 XDG_CONFIG_HOME="$tmp/config" \
		XDG_BIN_HOME="$tmp/bin" "$1" -c '
			before=$(env | sed "s/=.*//" | sort)
			. "$XDG_BIN_HOME/loadenv"
			env | sed "s/=.*//" | sort | grep -vxF -e OLDPWD -e "$before"
			for name in DIR REGEX script_location script_link_location \
				current_pwd loadenv_rc_exts loadenv_source_rc ext; do
				eval "[ -z \"\${$name+set}\" ]" || printf "%s\n" "$name"
			done' "$tmp/bin/loadenv"
}

for shell in sh dash bash zsh; do
	command -v "$shell" >/dev/null 2>&1 || continue
	if environment=$(environment_after_allexport_sourcein "$shell"); then
		if printf '%s\n' "$environment" | grep -q '^IFS='; then
			fail "$shell" 'sourcein should not export IFS'
		fi
		if ! printf '%s\n' "$environment" | grep -qx 'SOURCEIN_FIXTURE=loaded'; then
			fail "$shell" 'sourcein should export the sourced variables'
		fi
	else
		fail "$shell" 'sourcein failed'
	fi
	for caller_ifs in : unset; do
		expected="[$caller_ifs]"
		actual=$(caller_ifs_after_sourcein "$shell" "$caller_ifs")
		[ "$actual" = "$expected" ] ||
			fail "$shell" "sourcein should restore IFS $expected, got $actual"
	done
	if names=$(names_left_by_loadenv "$shell"); then
		expected=$(printf '%s\n' LOADENV_FIXTURE XDG_FIXTURE)
		[ "$names" = "$expected" ] ||
			fail "$shell" "loadenv should leave only the loaded variables, got: $(
				printf '%s' "$names" | tr '\n' ' '
			)"
	else
		fail "$shell" 'loadenv failed'
	fi
done

[ "$failures" -eq 0 ]
