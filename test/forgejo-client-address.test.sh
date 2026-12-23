#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

old_key=//forge.test:3411/api/packages/packages/npm/:_authToken
new_key=//code.test/api/packages/packages/npm/:_authToken
first_token=$stub_secret-first
second_token=$stub_secret-second

make_moved_client() {
	make_host "$1"
	write_stub "$host_bin/npm" <<'EOF'
[ "$1 $2" = 'config set' ] || exit 2
printf '%s=%s\n' "$3" "$4" >>"$NPM_CONFIG_USERCONFIG"
EOF
	write_stub "$host_bin/sudo" <<'EOF'
exit 1
EOF
	client_xdg=$host/xdg
	client_npmrc=$client_xdg/node/npmrc
	mkdir -p "$client_xdg/node" "$host/home" "$host/cargo" || exit 1
	printf '[registries.my-priv]\ntoken = "Bearer %s"\n' "$first_token" \
		>"$host/cargo/credentials.toml" || exit 1
	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		PACKAGE_OWNER=packages CARGO_REGISTRY=my-priv NPM_SCOPE=@priv
	run_client apply >/dev/null || exit 1
}

run_client() {
	run_in_host env "HOME=$host/home" "XDG_CONFIG_HOME=$client_xdg" \
		"NPM_CONFIG_USERCONFIG=$client_npmrc" "CARGO_HOME=$host/cargo" \
		"$host_root/usr/local/bin/aegis-forgejo-client" "$@" </dev/null
}

use_new_address() {
	write_instance_env INSTANCE_URL=https://code.test HTTP_PORT=3411 \
		"PACKAGE_OWNER=${1-packages}" CARGO_REGISTRY=my-priv NPM_SCOPE=@priv
	: >"$host_log"
}

token_lines() {
	grep ':_authToken' "$client_npmrc" || true
}

test_token_moves() {
	make_moved_client moves
	printf '%s\n' '# registry' "$old_key=$first_token" \
		'//registry.npmjs.org/:_authToken=other' >>"$client_npmrc"
	chmod 644 "$client_npmrc" || exit 1
	use_new_address
	expect_status 0 'apply succeeds after the address changed' \
		run_client apply --auto-login
	expect 'the token moves to the new address and other tokens stay' test \
		"$(token_lines)" = "$new_key=$first_token
//registry.npmjs.org/:_authToken=other"
	expect 'the file with the token has mode 600' test \
		"$(stat -c %a "$client_npmrc")" = 600
	expect 'comments stay' grep -qxF '# registry' "$client_npmrc"
	expect 'the scope has the new address' test \
		"$(grep '^@priv:' "$client_npmrc")" = \
		'@priv:registry=https://code.test/api/packages/packages/npm/'
	expect 'cargo gets the new address' grep -qxF \
		'CARGO_REGISTRIES_MY_PRIV_INDEX=sparse+https://code.test/api/packages/packages/cargo/' \
		"$client_xdg/environment.d/60-aegis-forgejo.conf"
	expect 'apply asks for no second token' not_logged_regex '^sudo '
	expect 'apply prints no token' output_lacks "$stub_secret"

	moved_npmrc=$(LC_ALL=C sort "$client_npmrc")
	expect_status 0 'a repeated apply succeeds' run_client apply --auto-login
	expect 'a repeated apply keeps the token' test \
		"$(LC_ALL=C sort "$client_npmrc")" = "$moved_npmrc"

	write_instance_env INSTANCE_URL=http://forge.test:3411 HTTP_PORT=3411 \
		PACKAGE_OWNER=packages CARGO_REGISTRY=my-priv NPM_SCOPE=@priv
	expect_status 0 'apply succeeds after a change back to http' \
		run_client apply
	expect 'the token moves back' grep -qxF "$old_key=$first_token" \
		"$client_npmrc"
}

test_token_of_new_address_stays() {
	make_moved_client existing
	printf '%s\n' "$old_key=$first_token" "$new_key=$second_token" \
		>>"$client_npmrc"
	use_new_address
	expect_status 0 'apply succeeds with a token of the new address' \
		run_client apply
	expect 'the token of the new address stays and the old one goes' test \
		"$(token_lines)" = "$new_key=$second_token"

	make_moved_client empty-line
	printf '%s\n' "  $old_key = $first_token" "$new_key=" >>"$client_npmrc"
	use_new_address
	expect_status 0 'apply succeeds with an empty token of the new address' \
		run_client apply
	expect 'the stored token replaces the empty one' test \
		"$(token_lines)" = "$new_key= $first_token"
}

test_nothing_to_move() {
	make_moved_client no-token
	use_new_address
	expect_status 0 'apply succeeds without a stored token' run_client apply
	expect 'apply writes no token' test -z "$(token_lines)"

	make_moved_client no-owner
	printf '%s\n' "$old_key=$first_token" >>"$client_npmrc"
	use_new_address ''
	expect_status 0 'apply succeeds without a package owner' run_client apply
	expect 'the token stays without a package owner' test \
		"$(token_lines)" = "$old_key=$first_token"
}

test_failed_write() {
	real_mv=$(command -v mv) || exit 1
	for failed_write in 1 2; do
		make_moved_client "failed-write-$failed_write"
		printf '%s\n' "$old_key=$first_token" >>"$client_npmrc"
		use_new_address
		{
			printf '#!/bin/sh\nreal_mv="%s"\nfailed_write=%s\ncount_file="%s"\n' \
				"$real_mv" "$failed_write" "$host/npmrc-writes"
			cat <<'EOF'
case $* in
	*/node/npmrc)
		printf 'write\n' >>"$count_file"
		[ "$(wc -l <"$count_file")" -ne "$failed_write" ] || exit 1
		;;
esac
exec "$real_mv" "$@"
EOF
		} >"$host_bin/mv" || exit 1
		chmod +x "$host_bin/mv" || exit 1
		expect_status 1 "apply fails when npmrc write $failed_write fails" \
			run_client apply
		expect "a failed write $failed_write keeps the token" test \
			"$(token_lines)" = "$old_key=$first_token"
		expect "a failed write $failed_write keeps the old address on record" \
			grep -qxF 'AEGIS_FORGEJO_URL=http://forge.test:3411' \
			"$client_xdg/environment.d/60-aegis-forgejo.conf"
		expect "a failed write $failed_write leaves no temporary file" test \
			"$(find "$client_xdg/node" -type f | wc -l)" -eq 1
		expect_status 0 "apply succeeds after a failed write $failed_write" \
			run_client apply
		expect "the next apply moves the token after a failed write $failed_write" \
			test "$(token_lines)" = "$new_key=$first_token"
	done
}

test_token_moves
test_token_of_new_address_stays
test_nothing_to_move
test_failed_write
finish_tests
