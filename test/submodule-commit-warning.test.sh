#!/bin/sh

root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
failures=0

tmp=$(mktemp -d) || exit 1
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

git rev-parse --local-env-vars >"$tmp/git-vars" || exit 1
while IFS= read -r git_var; do
	unset "$git_var"
done <"$tmp/git-vars"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" \
	GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 \
	GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.invalid \
	GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.invalid

dotfiles="$tmp/dotfiles"
linked="$tmp/linked"
pointers=0

pass() {
	printf 'ok: %s\n' "$1"
}

fail() {
	printf 'FAIL: %s\n' "$1"
	failures=$((failures + 1))
}

move_pointer() {
	pointers=$((pointers + 1))
	git -C "$1" update-index --add \
		--cacheinfo "160000,$(printf '%040d' "$pointers"),$2" || exit 1
}

change_file() {
	mkdir -p "$dotfiles/${1%/*}" || exit 1
	printf '%s\n' "$2" >>"$dotfiles/$1" && git -C "$dotfiles" add "$1" || exit 1
}

warns() {
	output=$(git -C "$2" commit -q --allow-empty -m "$1" 2>&1) || {
		fail "$1: commit refused: $output"
		return
	}
	case $output in
		'Warning: only submodule pointer updates staged'*'Do not open a pull request'*'Add them to the next pull request'*)
			pass "$1: warning"
			;;
		*) fail "$1: no warning: $output" ;;
	esac
}

stays_silent() {
	output=$(git -C "$dotfiles" commit -q --allow-empty -m "$1" 2>&1) || {
		fail "$1: commit refused: $output"
		return
	}
	if [ -z "$output" ]; then
		pass "$1: no warning"
	else
		fail "$1: unexpected output: $output"
	fi
}

mkdir -p "$HOME" "$dotfiles" || exit 1
cp -R "$root/.githooks" "$dotfiles/" || exit 1
git init -q "$dotfiles" || exit 1
git -C "$dotfiles" config core.hooksPath .githooks || exit 1

cat <<'EOF' >"$dotfiles/.gitmodules"
[submodule "modules/pont"]
	path = modules/pont
	url = https://example.invalid/pont
	ignore = all
[submodule "modules/wallpapers"]
	path = modules/wallpapers
	url = https://example.invalid/wallpapers
EOF
git -C "$dotfiles" add .gitmodules .githooks || exit 1
move_pointer "$dotfiles" modules/pont
move_pointer "$dotfiles" modules/wallpapers
stays_silent 'new submodules'

move_pointer "$dotfiles" modules/wallpapers
warns 'one submodule' "$dotfiles"
move_pointer "$dotfiles" modules/pont
warns 'submodule that .gitmodules ignores' "$dotfiles"
move_pointer "$dotfiles" modules/pont
move_pointer "$dotfiles" modules/wallpapers
warns 'two submodules' "$dotfiles"

move_pointer "$dotfiles" modules/pont
change_file docs/guide.md 'first line'
stays_silent 'submodule after a file'
move_pointer "$dotfiles" modules/pont
change_file test/guide.md 'first line'
stays_silent 'submodule before a file'
change_file docs/guide.md 'second line'
stays_silent 'file'
stays_silent 'empty commit'
move_pointer "$dotfiles" modules/added
stays_silent 'added pointer'
git -C "$dotfiles" update-index --force-remove modules/added || exit 1
stays_silent 'removed pointer'

git -C "$dotfiles" worktree add -q "$linked" -b linked || exit 1
move_pointer "$linked" modules/pont
warns 'linked worktree' "$linked"

move_pointer "$dotfiles" modules/pont
if git -C "$dotfiles" commit -q -m 'lost warning' 2>/dev/full; then
	pass 'commit not stopped by a warning that cannot be written'
else
	fail 'commit stopped by a warning that cannot be written'
fi

[ "$failures" -eq 0 ] || {
	printf '%s test(s) failed\n' "$failures"
	exit 1
}
