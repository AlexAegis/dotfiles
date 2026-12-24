#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=full-check-helpers.sh
. "$(dirname -- "$0")/full-check-helpers.sh"

repository=$scratch/repository
tab=$(printf '\t')
accented_name=$(printf 'caf\303\251')

expect_changed() {
	expect_text "$1" "$2" "$(record_text changed)"
	clear_records
}

commit_passes() {
	commit_name=$1
	shift
	expect_status 0 "$commit_name: check passes" \
		git -C "$repository" commit -q "$@"
}

set_submodule() {
	git -C "$repository" update-index --add \
		--cacheinfo "160000,$1,sub" || exit 1
}

prepare_first_commit() {
	make_repository "$repository"
	write_check "$repository" <<'EOT'
if [ "${FULL_CHECK_CHANGED+set}" ]; then
	LC_ALL=C sort "$FULL_CHECK_CHANGED" >"$records/changed"
else
	printf 'not set\n' >"$records/changed"
fi
EOT
	printf 'one\n' >"$repository/file"
	printf 'kept\n' >"$repository/kept"
	git -C "$repository" add -A || exit 1
}

test_commits() {
	commit_passes 'repository without a commit' -m 'test: first'
	expect_changed 'repository without a commit: not set' 'not set'

	mkdir "$repository/folder name" || exit 1
	printf 'two\n' >"$repository/folder name/$accented_name"
	printf 'two\n' >"$repository/tab${tab}name"
	git -C "$repository" mv file moved || exit 1
	chmod +x "$repository/kept" || exit 1
	git -C "$repository" add -A || exit 1
	commit_passes 'changed paths' -m 'test: second'
	expect_changed 'changed paths: one per line, not quoted, both names of a move' \
		"$(printf '%s\n' file "folder name/$accented_name" kept moved \
			"tab${tab}name")"

	commit_passes 'commit without changes' --allow-empty -m 'test: empty'
	expect_changed 'commit without changes: not set' 'not set'

	printf 'three\n' >"$repository/moved"
	commit_passes 'amend' -a --amend --no-edit
	expect_changed 'amend: compared with the replaced commit' moved
}

test_inherited_value() {
	expect_status 0 'inherited variable: check passes' \
		in_dir "$repository" env FULL_CHECK_CHANGED=/dev/null \
		"$full_check_command" staged
	expect_changed 'inherited variable: not set' 'not set'

	expect_status 0 'commit call: check passes' \
		in_dir "$repository" env FULL_CHECK_CHANGED=/dev/null \
		"$full_check_command" commit HEAD~1
	expect_changed 'commit call: not set' 'not set'
}

test_submodule() {
	printf '[submodule "sub"]\n\tpath = sub\n\turl = ./sub\n\tignore = all\n' \
		>"$repository/.gitmodules"
	git -C "$repository" add .gitmodules || exit 1
	set_submodule "$(git -C "$repository" rev-parse HEAD)"
	git -C "$repository" commit -q --no-verify -m 'test: submodule' || exit 1
	set_submodule "$(git -C "$repository" rev-parse HEAD)"
	commit_passes 'moved submodule' -m 'test: move submodule'
	expect_changed 'moved submodule: listed despite ignore = all' sub
	git -C "$repository" rm -q --cached sub || exit 1
	git -C "$repository" commit -q --no-verify -m 'test: no submodule' ||
		exit 1
}

test_merges() {
	git -C "$repository" checkout -q -b side || exit 1
	printf 'side\n' >"$repository/side"
	commit_unchecked "$repository" 'test: side'
	git -C "$repository" checkout -q main || exit 1
	printf 'main\n' >"$repository/main"
	commit_unchecked "$repository" 'test: main'
	expect_status 0 'clean merge: check passes' \
		git -C "$repository" merge -q --no-edit side
	expect_changed 'clean merge: not set' 'not set'

	git -C "$repository" checkout -q -b conflict || exit 1
	printf 'theirs\n' >"$repository/moved"
	commit_unchecked "$repository" 'test: theirs'
	git -C "$repository" checkout -q main || exit 1
	printf 'ours\n' >"$repository/moved"
	commit_unchecked "$repository" 'test: ours'
	if git -C "$repository" merge -q conflict >/dev/null 2>&1; then
		fail 'the fixture has no merge conflict'
	fi
	expect_status 1 'unmerged index: refused' \
		in_dir "$repository" "$full_check_command" staged
	expect 'unmerged index: check did not run' lacks_record changed
	printf 'both\n' >"$repository/moved"
	commit_passes 'merge after a conflict' -a --no-edit
	expect_changed 'merge after a conflict: not set' 'not set'
}

prepare_first_commit
test_commits
test_inherited_value
test_submodule
test_merges
expect 'no export left' no_export_left
finish_tests
