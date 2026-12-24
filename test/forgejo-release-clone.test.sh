#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-release-helpers.sh
. "$(dirname -- "$0")/forgejo-release-helpers.sh"

write_hooks() {
	mkdir -p "$1" || exit 1
	for hook in pre-push reference-transaction post-checkout \
		post-index-change; do
		printf '#!/bin/sh\nprintf "%%s\\n" "%s" >>"%s"\nexit 1\n' \
			"$hook" "$host/hooks-run" >"$1/$hook" || exit 1
		chmod +x "$1/$hook" || exit 1
	done
}

expect_no_hook() {
	expect "$1: no hook runs" test ! -e "$host/hooks-run"
	rm -f -- "$host/hooks-run"
}

test_hooks() {
	make_repository worktree-hooks
	push_release
	write_hooks "$clone/.githooks"
	git_clone config core.hooksPath .githooks || exit 1
	expect_status 0 'a clone with uncommitted hooks releases' release
	expect_released 'uncommitted hooks' '1.1.0 latest' "v1.1.0 $release_commit"
	expect_no_hook 'uncommitted hooks'

	make_repository user-hooks
	push_release
	write_hooks "$host/user-hooks"
	cp -- "$host/gitconfig" "$host/gitconfig-away" || exit 1
	run_isolated_git config --file "$host/gitconfig" core.hooksPath \
		"$host/user-hooks" || exit 1
	expect_status 0 'a user with hooks releases' release
	expect_released 'hooks of the user' '1.1.0 latest' "v1.1.0 $release_commit"
	expect_no_hook 'hooks of the user'
	mv -- "$host/gitconfig-away" "$host/gitconfig" || exit 1

	make_repository configured-hooks
	push_release
	for hook in pre-push reference-transaction post-checkout; do
		git_clone config "hook.my $hook.x.command" \
			"$host/user-hooks/$hook" || exit 1
		git_clone config "hook.my $hook.x.event" "$hook" || exit 1
	done
	expect_status 0 'a clone with hooks in its configuration releases' release
	expect_released 'configured hooks' '1.1.0 latest' "v1.1.0 $release_commit"
	expect_no_hook 'configured hooks'
}

test_only_the_release_tag() {
	make_repository follow
	push_change 'fix: one'
	push_release
	as_user git -C "$clone" pull -q --ff-only origin main || exit 1
	git_clone tag -a -m local local-note HEAD~1 || exit 1
	git_clone config push.followTags true || exit 1
	expect_status 0 'a clone that pushes tags on its own releases' release
	expect_released 'only the release tag' '1.1.0 latest' \
		"v1.1.0 $release_commit"
}

test_author_of_the_clone() {
	make_repository author
	push_release
	cp -- "$host/gitconfig" "$host/gitconfig-away" || exit 1
	printf '[user]\n\tuseConfigOnly = true\n' >"$host/gitconfig" || exit 1
	git_clone config user.name 'Clone Author' || exit 1
	git_clone config user.email clone@example.invalid || exit 1
	expect_status 0 'an author that only the clone names releases' release
	mv -- "$host/gitconfig-away" "$host/gitconfig" || exit 1
	expect_released 'author of the clone' '1.1.0 latest' \
		"v1.1.0 $release_commit"
	expect 'the tag names the author of the clone' test \
		"$(git_origin for-each-ref --format='%(taggername) %(taggeremail)' \
			refs/tags/v1.1.0)" = 'Clone Author <clone@example.invalid>'
}

test_fetch_head() {
	make_repository fetch-head
	push_release
	printf 'of another fetch\n' >"$clone/.git/FETCH_HEAD" || exit 1
	expect_status 0 'a release beside another fetch succeeds' release
	expect 'FETCH_HEAD of the other fetch stays' test \
		"$(cat "$clone/.git/FETCH_HEAD")" = 'of another fetch'
}

test_surrounding_repository() {
	make_repository surrounded
	printf '%s\n' 'cp index.js built.js' \
		"git rev-parse --show-toplevel >'$host/found-repository' || true" \
		>"$author/scripts/build.sh" || exit 1
	push_release
	mkdir -p "$host/surrounding/tmp" || exit 1
	run_isolated_git init -q "$host/surrounding" || exit 1
	expect_status 0 'a release with a temporary folder in a repository succeeds' \
		run_release_in "$clone" "TMPDIR=$host/surrounding/tmp"
	expect 'the build ran' test -e "$host/found-repository"
	expect 'the build finds no surrounding repository' test \
		! -s "$host/found-repository"
}

make_release_host clone
test_hooks
test_only_the_release_tag
test_author_of_the_clone
test_fetch_head
test_surrounding_repository
finish_tests
