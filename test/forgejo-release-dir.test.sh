#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-release-helpers.sh
. "$(dirname -- "$0")/forgejo-release-helpers.sh"

run_release_with_dir() {
	run_in_dir "$host/tmp" as_user \
		"$host_root/usr/local/bin/aegis-forgejo-client" release "$@"
}

run_next_version_with_dir() {
	run_in_dir "$host/tmp" as_user \
		"$host_root/usr/local/bin/aegis-forgejo-client" next-version "$@"
}

test_release_with_directory_option() {
	make_repository dir-main
	push_release
	expect_status 0 'release -C publishes from outside the repository' \
		run_release_with_dir -C "$clone"
	expect_released 'release -C main clone' '1.1.0 latest' \
		"v1.1.0 $release_commit"

	push_change 'fix: linked worktree release'
	push_release
	git_clone worktree add -q "$host/clones/dir-linked" -b linked || exit 1
	expect_status 0 'release -C publishes a linked worktree from outside' \
		run_release_with_dir -C "$host/clones/dir-linked"
	expect 'release -C linked worktree uploaded' test "$(uploads)" = \
		'1.1.0 latest,1.1.1 latest'

	push_change 'fix: after merge with -C'
	push_release
	expect_status 0 'release -C <linked> --after-merge skips silently' \
		run_release_with_dir -C "$host/clones/dir-linked" --after-merge
	expect 'release -C <linked> --after-merge prints nothing' test \
		! -s "$command_output"
	expect_status 0 'release --after-merge -C <linked> skips silently' \
		run_release_with_dir --after-merge -C "$host/clones/dir-linked"
	expect 'release --after-merge -C <linked> prints nothing' test \
		! -s "$command_output"
	expect 'after-merge in linked worktree released nothing' test \
		"$(uploads)" = '1.1.0 latest,1.1.1 latest'

	expect_status 0 'release -C <main> --after-merge publishes' \
		run_release_with_dir -C "$clone" --after-merge
	expect 'release -C <main> --after-merge uploaded' test "$(uploads)" = \
		'1.1.0 latest,1.1.1 latest,1.1.2 latest'
}

test_dash_directory_does_not_use_oldpwd() {
	make_repository dir-dash
	push_release
	mkdir -p "$host/caller/-" || exit 1
	expect_status 1 'release -C - enters ./- instead of OLDPWD' \
		run_in_dir "$host/caller" as_user "OLDPWD=$clone" \
		"$host_root/usr/local/bin/aegis-forgejo-client" release -C -
	expect 'release -C - fails because ./- is not a Git repository' \
		output_has 'not in a Git repository'
	expect 'release -C - prints no OLDPWD path' output_lacks "$clone"
	expect 'release -C - uploads nothing from OLDPWD' test -z "$(uploads)"
}

test_directory_isolation_and_local_config_hardening() {
	make_repository dir-other
	other_clone=$clone
	make_repository dir-target
	push_release

	mkdir -p "$host/local-hooks" "$user_xdg/git" || exit 1
	cat >"$host/local-hooks/pre-push" <<EOF || exit 1
#!/bin/sh
printf 'hook-ran\n' >>"$host/local-hook-ran"
exit 1
EOF
	chmod +x "$host/local-hooks/pre-push" || exit 1
	git_clone config hook.my-pre-push.command "$host/local-hooks/pre-push" ||
		exit 1
	git_clone config hook.my-pre-push.event pre-push || exit 1

	cat >"$host/local-gpg.sh" <<EOF || exit 1
#!/bin/sh
printf 'local-gpg-ran\n' >>"$host/local-gpg-ran"
exit 1
EOF
	chmod +x "$host/local-gpg.sh" || exit 1

	cat >"$host/global-signer.sh" <<EOF || exit 1
#!/bin/sh
printf 'global-signer %s\n' "\$*" >>"$host/global-signer-ran"
out=
key_file=
while [ "\$#" -gt 0 ]; do
	case \$1 in
		-bsau) shift 2 ;;
		-f)
			key_file=\$2
			shift 2
			;;
		-n) shift 2 ;;
		-Y) shift 2 ;;
		*)
			out=\$1
			shift
			;;
	esac
done
[ -z "\$key_file" ] || cat -- "\$key_file" >"$host/global-signer-key"
printf '%s\n%s\n%s\n' \
	'-----BEGIN SSH SIGNATURE-----' 'STUBSIG' '-----END SSH SIGNATURE-----' \
	>"\${out}.sig"
EOF
	chmod +x "$host/global-signer.sh" || exit 1

	git_clone config user.name 'Clone Tagger' || exit 1
	git_clone config user.email clone-tagger@example.invalid || exit 1
	git_clone config tag.gpgSign invalid || exit 1
	git_clone config gpg.format openpgp || exit 1
	git_clone config gpg.program "$host/local-gpg.sh" || exit 1
	git_clone config gpg.ssh.program "$host/local-gpg.sh" || exit 1
	git_clone config user.signingKey "$host/local-gpg.sh" || exit 1

	printf '[gpg]\n\tformat = ssh\n[gpg "ssh"]\n\tprogram = %s\n[includeIf "gitdir:%s/"]\n\tpath = %s\n' \
		"$host/global-signer.sh" "$clone" "$user_xdg/git/key.inc" \
		>"$user_xdg/git/config" || exit 1
	printf '[tag]\n\tgpgSign = true\n' >"$user_xdg/git/key.inc" || exit 1
	run_isolated_git config --file "$user_xdg/git/key.inc" user.signingKey \
		"$(printf 'key::ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA\nmultiline-key-tail')" ||
		exit 1
	printf '[core]\n\tpager = cat\n' >"$user_home/.gitconfig" || exit 1
	printf '[gpg]\n\tformat = openpgp\n\tprogram = %s\n[tag]\n\tgpgSign = false\n' \
		"$host/local-gpg.sh" >"$host/system-gitconfig" || exit 1

	expect_status 0 'release -C honors XDG global signing and clone author while ignoring local signer' \
		run_in_dir "$other_clone" as_user env -u GIT_CONFIG_GLOBAL \
		"GIT_CONFIG_SYSTEM=$host/system-gitconfig" GIT_CONFIG_NOSYSTEM=0 \
		"GIT_DIR=$other_clone/.git" "GIT_WORK_TREE=$other_clone" \
		"$host_root/usr/local/bin/aegis-forgejo-client" release -C "$clone"
	expect_released 'release -C XDG global signed target' '1.1.0 latest' \
		"v1.1.0 $release_commit"
	expect 'target repo configured hook did not run' test \
		! -e "$host/local-hook-ran"
	expect 'local signing program in repo config did not run' test \
		! -e "$host/local-gpg-ran"
	expect 'XDG global signing program ran' grep -q '^global-signer ' \
		"$host/global-signer-ran"
	expect 'global signer received the multiline XDG includeIf signing key' test \
		"$(cat "$host/global-signer-key")" = \
		"$(printf 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA\nmultiline-key-tail')"
	expect 'pushed tag carries clone-local tagger identity' test \
		"$(git_origin for-each-ref --format='%(taggername) %(taggeremail)' \
			refs/tags/v1.1.0)" = 'Clone Tagger <clone-tagger@example.invalid>'
	expect 'pushed tag contains signature from global signer' \
		git_origin cat-file tag v1.1.0
	expect 'pushed tag signature matches global signer output' test \
		"$(git_origin cat-file tag v1.1.0 | grep -c 'BEGIN SSH SIGNATURE')" -eq 1

	rm -f -- "$host/global-signer-ran" "$host/global-signer-key" \
		"$host/local-gpg-ran"
	make_repository dir-bare-sign
	push_release
	git_clone config user.name 'Clone Tagger' || exit 1
	git_clone config user.email clone-tagger@example.invalid || exit 1
	git_clone config tag.gpgSign invalid || exit 1
	git_clone config gpg.format openpgp || exit 1
	git_clone config gpg.program "$host/local-gpg.sh" || exit 1
	git_clone config gpg.ssh.program "$host/local-gpg.sh" || exit 1
	git_clone config user.signingKey "$host/local-gpg.sh" || exit 1
	printf '[gpg]\n\tformat = ssh\n[gpg "ssh"]\n\tprogram = %s\n[includeIf "gitdir:%s/"]\n\tpath = %s\n' \
		"$host/global-signer.sh" "$clone" "$user_xdg/git/key.inc" \
		>"$user_xdg/git/config" || exit 1
	printf '[tag]\n\tgpgSign\n' >"$user_xdg/git/key.inc" || exit 1
	run_isolated_git config --file "$user_xdg/git/key.inc" user.signingKey \
		"$(printf 'key::ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA\nmultiline-key-tail')" ||
		exit 1
	expect_status 0 'release -C honors bare tag.gpgSign in global includeIf' \
		run_in_dir "$other_clone" as_user env -u GIT_CONFIG_GLOBAL \
		"GIT_CONFIG_SYSTEM=$host/system-gitconfig" GIT_CONFIG_NOSYSTEM=0 \
		"$host_root/usr/local/bin/aegis-forgejo-client" release -C "$clone"
	expect_released 'release -C bare tag.gpgSign' '1.1.0 latest' \
		"v1.1.0 $release_commit"
	expect 'global signer ran for bare tag.gpgSign' grep -q '^global-signer ' \
		"$host/global-signer-ran"
	expect 'global signer received key for bare tag.gpgSign' test \
		"$(cat "$host/global-signer-key")" = \
		"$(printf 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA\nmultiline-key-tail')"
	expect 'pushed tag contains signature for bare tag.gpgSign' test \
		"$(git_origin cat-file tag v1.1.0 | grep -c 'BEGIN SSH SIGNATURE')" -eq 1

	rm -f -- "$user_xdg/git/config" "$user_xdg/git/key.inc" \
		"$user_home/.gitconfig" "$host/global-signer-ran" \
		"$host/global-signer-key"
	printf '[gpg]\n\tformat = openpgp\n\tprogram = %s\n[tag]\n\tgpgSign = true\n' \
		"$host/local-gpg.sh" >"$host/system-gitconfig" || exit 1
	make_repository dir-nosystem
	push_release
	expect_status 0 'release -C honors GIT_CONFIG_NOSYSTEM=1' \
		run_in_dir "$host/tmp" as_user \
		"GIT_CONFIG_SYSTEM=$host/system-gitconfig" GIT_CONFIG_NOSYSTEM=1 \
		"$host_root/usr/local/bin/aegis-forgejo-client" release -C "$clone"
	expect_released 'release -C nosystem' '1.1.0 latest' \
		"v1.1.0 $release_commit"
	expect 'system signer did not run under GIT_CONFIG_NOSYSTEM=1' test \
		! -e "$host/local-gpg-ran"
}

test_directory_option_refusals() {
	make_repository dir-refuse
	printf 'file\n' >"$host/not-a-dir" || exit 1

	expect_status 2 'release -C without a directory exits 2' \
		run_release_with_dir -C
	expect_status 2 'release -C with an empty directory exits 2' \
		run_release_with_dir -C ''
	expect_status 2 'release with duplicate -C exits 2' \
		run_release_with_dir -C "$clone" -C "$clone"
	expect_status 2 'release with duplicate --after-merge exits 2' \
		run_release_with_dir --after-merge --after-merge
	expect_status 2 'release -C with an unknown flag exits 2' \
		run_release_with_dir -C "$clone" --now

	expect_status 2 'next-version -C without a directory exits 2' \
		run_next_version_with_dir -C
	expect_status 2 'next-version -C with an empty directory exits 2' \
		run_next_version_with_dir -C ''
	expect_status 2 'next-version with duplicate -C exits 2' \
		run_next_version_with_dir -C "$clone" -C "$clone"
	expect_status 2 'next-version with -C after version exits 2' \
		run_next_version_with_dir 0.1.1 -C "$clone"

	expect_status 1 'release -C on a missing directory exits 1' \
		run_release_with_dir -C "$host/missing-dir"
	expect 'missing directory prints cannot enter' \
		output_has "cannot enter $host/missing-dir"
	expect 'missing directory prints no misleading Repeat with line' \
		output_lacks 'Repeat with:'

	expect_status 1 'release -C on a regular file exits 1' \
		run_release_with_dir -C "$host/not-a-dir"
	expect 'regular file prints cannot enter' \
		output_has "cannot enter $host/not-a-dir"

	expect_status 1 'next-version -C on a missing directory exits 1' \
		run_next_version_with_dir -C "$host/missing-dir"
	expect 'next-version missing directory prints cannot enter' \
		output_has "cannot enter $host/missing-dir"
}

make_release_host release-dir
test_release_with_directory_option
test_dash_directory_does_not_use_oldpwd
test_directory_isolation_and_local_config_hardening
test_directory_option_refusals
finish_tests
