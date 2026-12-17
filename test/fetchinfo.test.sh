#!/bin/sh

set -e
zsh=$(command -v zsh) || {
	printf 'skip: fetchinfo login test needs zsh\n'
	exit 0
}
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

mkdir "$tmp/alias.d" "$tmp/bin"
for tool in find sort; do
	ln -s "$(command -v "$tool")" "$tmp/bin/$tool"
done
cp "$root/modules/zsh/XDG_CONFIG_HOME.zsh/zsh/.zlogin" "$tmp/"
cp "$root/modules/home/XDG_BIN_HOME.home/sourcein" "$tmp/.zshrc"
for provider in neofetch fastfetch; do
	cp "$root/modules/$provider/XDG_CONFIG_HOME.$provider/alias.d/"*.alias "$tmp/alias.d/"
	mkdir "$tmp/$provider"
	printf '#!/bin/sh\necho %s\n' "$provider" >"$tmp/$provider/$provider"
	chmod +x "$tmp/$provider/$provider"
done

check_login() {
	banner=$(env -i HOME="$tmp" ZDOTDIR="$tmp" PATH="$tmp/bin$2" TERM=dumb \
		DIR="$tmp/alias.d" REGEX='.*\.alias' QUIET=1 \
		"$zsh" -dlic '! alias nf >/dev/null && ! alias clnf >/dev/null' 2>&1)
	if [ "$banner" != "$1" ]; then
		printf 'Expected login banner "%s", got "%s"\n' "$1" "$banner" >&2
		exit 1
	fi
}

check_login '' ''
check_login neofetch ":$tmp/neofetch"
check_login fastfetch ":$tmp/fastfetch"
check_login fastfetch ":$tmp/neofetch:$tmp/fastfetch"
printf 'ok: Zsh uses the available fetchinfo provider and prefers Fastfetch\n'
