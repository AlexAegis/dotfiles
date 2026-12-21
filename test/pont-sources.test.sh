#!/bin/sh

set -e

root=$(CDPATH='' cd -P "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

pont="$root/modules/pont/pont.sh"
[ -x "$pont" ] || {
	printf 'FAIL: missing Pont executable: git submodule update --init modules/pont\n' >&2
	exit 1
}

cat >"$tmp/getent" <<'EOF'
#!/bin/sh
printf 'test:x:1000:1000::%s:/bin/sh\n' "$HOME"
EOF
chmod +x "$tmp/getent"

(
	CDPATH='' cd -P "$tmp"
	env -i PATH="$PWD:$PATH" HOME="$PWD" USER=test TMPDIR="$PWD" \
		XDG_CONFIG_HOME="$PWD" DOTFILES_HOME="$root" PONT_TARGET="$PWD" PONT_HASH_HOME="$PWD" \
		PONT_ROOT_FLAG=0 GIT_ALLOW_PROTOCOL= "$pont" --list-sources -I
) >"$tmp/sources"

git -C "$root" -c core.quotePath=false ls-files --stage >"$tmp/stage"
printf 'path\trepository\ttracked_branch\trevision\tmodule\tinstalled\n' >"$tmp/expected"
awk -F '\t' '/^160000 / { print $2 }' "$tmp/stage" >>"$tmp/expected"
awk -F '\t' 'NR == 1 { print; next } NF != 6 { exit 1 } { print $1 }' \
	"$tmp/sources" >"$tmp/actual"
diff -u "$tmp/expected" "$tmp/actual"
printf 'ok: pont --list-sources lists the submodules in the dotfiles index\n'
