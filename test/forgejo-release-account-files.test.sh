#!/bin/sh
# shellcheck source-path=SCRIPTDIR disable=SC2016

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"
# shellcheck source=forgejo-release-account-helpers.sh
. "$(dirname -- "$0")/forgejo-release-account-helpers.sh"

tokens_made() {
	grep -c ' admin user generate-access-token ' "$host_log" || true
}

token_is_listed() {
	jq -e --rawfile stored "$(release_file "$1")" --arg scope "$2" '
		any(.tokens[]; .token == ($stored | rtrimstr("\n")) and
			.scopes == [$scope])' "$account_api/state.json" >/dev/null
}

make_files() {
	reset_account_host
	setup_account >/dev/null || exit 1
	read_before=$(cat "$(release_file read)")
	publish_before=$(cat "$(release_file publish)")
	: >"$host_log"
	: >"$account_api/requests"
}

expect_new_publish_token() {
	expect "$1: status is invalid" test "$(account_status_line)" = \
		"invalid: release account $release_user"
	expect_status 0 "$1: setup succeeds" setup_account
	expect "$1: one new token" test "$(tokens_made)" -eq 1
	expect "$1: the file is a file" test ! -L "$(release_file publish)"
	expect "$1: the file has a publish token of the account" \
		token_is_listed publish write:package
	expect "$1: the token is new" test \
		"$(cat "$(release_file publish)")" != "$publish_before"
	expect "$1: the read token stays" test \
		"$(cat "$(release_file read)")" = "$read_before"
	expect "$1: status is valid again" test "$(account_status_line)" = \
		"valid: release account $release_user"
}

test_replaced_files() {
	make_files
	rm -f -- "$(release_file publish)"
	expect_new_publish_token 'a missing file'

	make_files
	printf '%s\n' "$read_before" >"$(release_file publish)"
	expect_new_publish_token 'a file with the token of the other role'

	make_files
	printf '%s-12345678\n' "$stub_secret" >"$(release_file publish)"
	expect_new_publish_token 'a file with an unknown token'

	make_files
	change_account_state '(.tokens[] | select(.scopes[0] == "write:package"))
		.scopes += ["write:user"]'
	expect_new_publish_token 'a token with one more scope'

	make_files
	: >"$(release_file publish)"
	expect_new_publish_token 'an empty file'

	make_files
	mv -- "$(release_file publish)" "$host/moved-token" || exit 1
	ln -s "$host/moved-token" "$(release_file publish)" || exit 1
	expect_new_publish_token 'a link in place of the file'
	expect 'the target of the link stays' test "$(cat "$host/moved-token")" = \
		"$publish_before"

	make_files
	rm -rf -- "$(dirname "$(release_file publish)")"
	expect_new_publish_token 'a missing folder'

	make_files
	change_account_state '.tokens |= map(select(.scopes[0] != "write:package"))'
	expect_new_publish_token 'a token that Forgejo does not know'
}

test_link_in_place_of_the_folder() {
	make_files
	publish_folder=$(dirname "$(release_file publish)")
	mv -- "$publish_folder" "$host/moved-folder" || exit 1
	ln -s "$host/moved-folder" "$publish_folder" || exit 1
	expect_status 1 'a link in place of the folder stops setup' setup_account
	expect 'the message names the folder' \
		output_has "cannot make the folder $publish_folder"
	expect 'a link in place of the folder gets no token' test \
		"$(tokens_made)" -eq 0
	rm -f -- "$publish_folder"
}

test_many_tokens() {
	make_files
	change_account_state '.tokens += [range(60) | {user: $user,
		name: "later-\(.)", scopes: ["write:package"],
		token: "stub-secret-value-\(90000000 + .)"}]'
	expect 'status finds the token below 60 newer ones' test \
		"$(account_status_line)" = "valid: release account $release_user"
	expect_status 0 'setup finds the token below 60 newer ones' setup_account
	expect '60 newer tokens cause no new one' test "$(tokens_made)" -eq 0
}

test_rights() {
	for role in read publish; do
		for changed in "$(release_file "$role")" \
			"$(dirname "$(release_file "$role")")"; do
			make_files
			chmod o+rx "$changed" || exit 1
			expect "status finds an open ${changed##*/} of the $role role" \
				test "$(account_status_line)" = \
				"invalid: release account $release_user"
			expect_status 0 'setup corrects the rights' setup_account
			expect 'setup corrected the rights without a new token' test \
				"$(tokens_made) $(stat -c %a "$(release_file "$role")") $(stat \
					-c %a "$(dirname "$(release_file "$role")")")" = '0 640 750'
		done
	done
}

test_files_of_another_group() {
	make_files
	set_stub passwd "$release_user:x:$(id -u):4000::/home/user:/bin/sh"
	set_stub group "$release_user:x:4000:"
	expect 'status finds token files of another group' test \
		"$(account_status_line)" = "invalid: release account $release_user"
}

test_owner_and_group() {
	reset_account_host
	set_stub passwd "$release_user:x:$(id -u):4000::/home/user:/bin/sh"
	set_stub group "$release_user:x:4000:"
	write_stub "$host_bin/chown" </dev/null
	expect_status 0 'setup makes files for another group' setup_account
	rm -f -- "$host_bin/chown"
	release_root=$host_root/var/lib/aegis-forgejo
	expect 'the group gets each folder and file, also before the rename' test \
		"$(sed -n "s#^chown.* $(id -un):4000 $release_root/##p" "$host_log" |
			sed 's/\.token\..*/.token.new/' | LC_ALL=C sort | paste -sd ' ')" = \
		'.release-publish.new .release-read.new release-publish release-publish/.token.new release-publish/token release-read release-read/.token.new release-read/token'
}

test_owner_is_the_administrator() {
	reset_account_host
	set_stub passwd "releaser:x:$(id -u):$(id -g)::/home/user:/bin/sh"
	set_stub group "releaser:x:$(id -g):"
	write_account_instance RELEASE_USER=releaser
	write_stub "$host_bin/chown" </dev/null
	setup_account >"$command_output" 2>&1
	rm -f -- "$host_bin/chown"
	expect 'no chown gives anything to the release user' \
		not_logged_regex '^chown.* releaser:'
	expect 'chown gives the folders to the administrator' grep -q \
		"^chown -- $(id -un):$(id -g) " "$host_log"
	write_account_instance "RELEASE_USER=$release_user"
}

test_secrets_in_arguments() {
	reset_account_host
	for recorded_program in curl jq; do
		write_stub "$host_bin/$recorded_program" <<STUB
exec $(command -v "$recorded_program") "\$@"
STUB
	done
	expect_status 0 'setup succeeds with recorded programs' setup_account
	rm -f -- "$host_bin/curl" "$host_bin/jq"
	for recorded_program in curl jq; do
		expect "the calls of $recorded_program are recorded" \
			grep -q "^$recorded_program " "$host_log"
	done
	expect 'no program gets a secret as an argument' \
		not_logged_regex "$stub_secret"
}

test_rights_before_the_rename() {
	reset_account_host
	write_stub "$host_bin/mv" <<STUB
for moved in "\$@"; do
	case \$moved in
		*release-*)
			[ ! -e "\$moved" ] ||
				stat -c '%a %u:%g' "\$moved" >>"$host/rights-before-the-rename"
			;;
	esac
done
exec $(command -v mv) "\$@"
STUB
	expect_status 0 'setup makes the folders and files' setup_account
	rm -f -- "$host_bin/mv"
	expect 'folders and files have their final rights before the rename' test \
		"$(sort "$host/rights-before-the-rename" | paste -sd ,)" = \
		"640 $(id -u):$(id -g),640 $(id -u):$(id -g),750 $(id -u):$(id \
			-g),750 $(id -u):$(id -g)"
}

test_token_that_forgejo_does_not_list() {
	reset_account_host
	set_stub token-is-listed 0
	expect_status 1 'setup fails when Forgejo does not list the new token' \
		setup_account
	expect 'the message names the file of the token' output_has \
		"cannot verify the token in $(release_file read)"
	rm -f -- "$host/stubs/token-is-listed"
}

test_failed_write() {
	make_files
	printf '%s-12345678\n' "$stub_secret" >"$(release_file publish)"
	write_stub "$host_bin/mv" <<STUB
for moved_to in "\$@"; do :; done
[ "\$moved_to" != "$(release_file publish)" ] || exit 1
exec $(command -v mv) "\$@"
STUB
	expect_status 1 'a failed write stops setup' setup_account
	rm -f -- "$host_bin/mv"
	expect 'a failed write leaves the old file' test \
		"$(cat "$(release_file publish)")" = "$stub_secret-12345678"
	expect 'a failed write leaves no temporary file' test \
		"$(find "$(dirname "$(release_file publish)")" -mindepth 1 | wc -l)" -eq 1
	expect_status 0 'the next setup repairs a failed write' setup_account
	expect 'the repaired file has a token of the account' \
		token_is_listed publish write:package
}

test_token_command() {
	make_files
	expect_status 0 'aegis-forgejo token still makes a token' \
		aegis_forgejo token read
	expect 'aegis-forgejo token makes it for the administrator' test \
		"$(jq -r '.tokens[-1] | "\(.user) \(.scopes[0])"' \
			"$account_api/state.json")" = 'forge-admin read:package'
}

make_account_host files
test_replaced_files
test_link_in_place_of_the_folder
test_many_tokens
test_rights
test_files_of_another_group
test_owner_and_group
test_owner_is_the_administrator
test_secrets_in_arguments
test_rights_before_the_rename
test_token_that_forgejo_does_not_list
test_failed_write
test_token_command
finish_tests
