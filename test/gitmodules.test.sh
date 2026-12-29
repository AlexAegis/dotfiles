#!/bin/sh

set -e

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'trap "" HUP INT TERM; rm -rf -- "${tmp:?}"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

git -C "$root" -c core.quotePath=false ls-files --stage >"$tmp/stage"
awk '
	/^160000 / {
		tab = index($0, "\t")
		if (tab > 0) print substr($0, tab + 1)
	}
' "$tmp/stage" | LC_ALL=C sort >"$tmp/gitlinks"

[ -s "$tmp/gitlinks" ] || {
	printf 'FAIL: no 160000 gitlinks found\n' >&2
	exit 1
}

git -C "$root" config --file .gitmodules --get-regexp '^submodule\..*\.path$' \
	>"$tmp/gm-raw"

awk '
	{
		if (substr($0, 1, 10) != "submodule.") exit 2
		idx = index($0, ".path ")
		if (idx <= 10) exit 2
		name = substr($0, 11, idx - 11)
		path = substr($0, idx + 6)
		print path "\t" name
	}
' "$tmp/gm-raw" >"$tmp/gm-unsorted"
LC_ALL=C sort "$tmp/gm-unsorted" >"$tmp/gm-pairs"

cut -f 1 "$tmp/gm-pairs" >"$tmp/gm-paths"

failures=0
while IFS= read -r path; do
	[ -n "$path" ] || continue
	if ! grep -qxF -- "$path" "$tmp/gm-paths"; then
		printf 'FAIL: gitlink %s missing from .gitmodules\n' "$path" >&2
		failures=$((failures + 1))
	fi
done <"$tmp/gitlinks"

while IFS="$(printf '\t')" read -r path name; do
	[ -n "$path" ] || continue
	if ! grep -qxF -- "$path" "$tmp/gitlinks"; then
		printf 'FAIL: orphan .gitmodules entry %s (%s) has no gitlink\n' \
			"$name" "$path" >&2
		failures=$((failures + 1))
		continue
	fi
	branch=$(git -C "$root" config --file .gitmodules --get \
		"submodule.$name.branch" 2>/dev/null) || branch=
	if [ -z "$branch" ] || [ "$branch" = . ]; then
		printf 'FAIL: submodule %s (%s) lacks explicit branch\n' \
			"$name" "$path" >&2
		failures=$((failures + 1))
	fi
done <"$tmp/gm-pairs"

if ! git -C "$root" config --file .gitmodules --get-regexp \
	'^submodule\..*\.ignore$' >"$tmp/ignore"; then
	printf 'FAIL: missing or unreadable submodule ignore settings\n' >&2
	exit 1
fi
LC_ALL=C sort "$tmp/ignore" >"$tmp/actual"
for path in modules/ai-prompts modules/ambrosia modules/approval-queue \
	modules/b-side modules/compute-router modules/pont; do
	name=$(awk -F '\t' -v path="$path" '$1 == path { print $2 }' "$tmp/gm-pairs")
	[ -n "$name" ] || {
		printf 'FAIL: missing submodule at %s\n' "$path" >&2
		exit 1
	}
	printf 'submodule.%s.ignore all\n' "$name"
done >"$tmp/keys"
LC_ALL=C sort "$tmp/keys" >"$tmp/expected"
if ! diff -u "$tmp/expected" "$tmp/actual"; then
	printf 'FAIL: unexpected submodule ignore settings\n' >&2
	failures=$((failures + 1))
fi

if [ "$failures" -ne 0 ]; then
	printf '%s .gitmodules check(s) failed\n' "$failures" >&2
	exit 1
fi

count=$(wc -l <"$tmp/gitlinks" | tr -d ' ')
printf 'ok: all %s submodules match .gitmodules and track explicit branches\n' \
	"$count"
