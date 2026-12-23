#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=traefik-helpers.sh
. "$(dirname -- "$0")/traefik-helpers.sh"

installed_modes() {
	(CDPATH='' cd -- "$host_root" && find . -type f -printf '%m %P\n' |
		LC_ALL=C sort -k 2)
}

store_token() {
	mkdir -p "${host_token%/*}" || exit 1
	printf 'encrypted\n' >"$host_token" || exit 1
}

enter_token() {
	(
		CDPATH='' cd -- "$traefik_module" &&
			run_in_host python3 -I "$repo_root/test/forgejo-pty.py" \
				--inputs "$1" --timeout 10 -- sh ./2.root.sh
	)
}

interrupt_prompt() {
	(
		CDPATH='' cd -- "$traefik_module" &&
			run_in_host env --default-signal=INT python3 -I \
				"$repo_root/test/forgejo-pty.py" --mode sigint \
				--timeout 10 -- sh ./2.root.sh
	)
}

test_install() {
	make_host install
	expect_status 0 'step 1 installs the files' run_step 1.root.sh
	expect 'step 1 installs each file with its mode' test \
		"$(installed_modes)" = "644 etc/pacman.d/hooks/90-aegis-traefik-restart.hook
644 etc/systemd/system/traefik.service.d/50-aegis-dns-token.conf
644 etc/traefik/routes/_base.yml
644 etc/traefik/traefik.yml
755 usr/local/bin/aegis-route"
	expect 'no placeholder stays in an installed file' test -z \
		"$(grep -rl '@DOMAIN@' "$host_root")"
	expect 'the settings request a wildcard certificate' grep -qF \
		"main: '*.$test_domain'" "$host_root/etc/traefik/traefik.yml"
	expect 'the settings listen on the loopback address only' test \
		"$(grep 'address:' "$host_root/etc/traefik/traefik.yml")" = \
		'    address: 127.0.0.1:443'
	expect 'the settings name the service of the token' grep -qx \
		'        provider: duckdns' "$host_root/etc/traefik/traefik.yml"
	expect 'the settings name an account' grep -q '^      email: .*@' \
		"$host_root/etc/traefik/traefik.yml"
	expect 'the unit gives Traefik the token of step 2' test "$(sed 1d \
		"$host_root/etc/systemd/system/traefik.service.d/50-aegis-dns-token.conf")" = \
		"ImportCredential=${host_token##*/}
Environment=DUCKDNS_TOKEN_FILE=%d/${host_token##*/}"
}

test_start() {
	make_host start
	expect_status 1 'step 3 fails without installed files' \
		run_step 3.root.systemctl.sh
	run_step 1.root.sh || exit 1
	expect_status 1 'step 3 fails without a token and a certificate' \
		run_step 3.root.systemctl.sh
	printf '{"letsencrypt": {"Certificates": null}}\n' \
		>"$host_root/etc/traefik/acme.json"
	expect_status 1 'step 3 fails with an account and no certificate' \
		run_step 3.root.systemctl.sh
	expect 'step 3 starts nothing after a refusal' not_logged '^systemctl '

	printf '{"letsencrypt": {"Certificates": [{"certificate": "TFM="}]}}\n' \
		>"$host_root/etc/traefik/acme.json"
	expect_status 0 'step 3 starts Traefik with a certificate and no token' \
		run_step 3.root.systemctl.sh
	rm -f -- "$host_root/etc/traefik/acme.json"
	store_token
	: >"$host_log"
	expect_status 0 'step 3 starts Traefik with a token' \
		run_step 3.root.systemctl.sh
	expect 'step 3 creates the certificate file before the restart' test \
		"$(cat "$host_log")" = 'systemd-tmpfiles --create traefik.conf
systemctl daemon-reload
systemctl enable traefik.service
systemctl restart traefik.service'

	: >"$host_log"
	printf 'entryPoints:\n  web:\n    address: :80\n' \
		>"$host_root/etc/traefik/traefik.yml"
	expect_status 1 'step 3 refuses other settings' run_step 3.root.systemctl.sh
	expect 'the refusal names the file' output_has \
		"Differs from the module: $host_root/etc/traefik/traefik.yml"
	run_step 1.root.sh || exit 1
	chmod 666 "$host_routes/_base.yml" || exit 1
	expect_status 1 'step 3 refuses another file mode' \
		run_step 3.root.systemctl.sh
	expect 'step 3 starts nothing with other files' not_logged '^systemctl '
	run_step 1.root.sh || exit 1
	set_stub systemctl-restart 1
	expect_status 1 'step 3 fails when Traefik does not start' \
		run_step 3.root.systemctl.sh
}

test_token() {
	make_host token
	expect_status 1 'step 2 fails without a token and a terminal' \
		run_step 2.root.sh
	expect 'step 2 names the command to run' output_has \
		'run pont -fx traefik in a terminal'
	expect_status 1 'step 2 refuses a text that is no token' \
		enter_token 'not-a-token'
	expect_status 1 'an interrupted prompt fails' interrupt_prompt
	expect 'an interrupted prompt turns the echo on again' output_has 'ECHO=1'
	expect 'a refused token leaves no file' test -z \
		"$(find "$host_root" -type f)"
	expect_status 0 'step 2 stores a pasted token' enter_token " $test_token "
	expect 'the terminal does not show the token' output_lacks "$test_token"
	expect 'the token file has the encrypted token only' test \
		"$(cat "$host_token")" = \
		"encrypted:$(printf '%s' "$test_token" | tr 0-9a-f g-v)"
	expect 'only root can read the token file' test \
		"$(stat -c %a "$host_token")" = 400
	expect 'the folder of the token is closed' test \
		"$(stat -c %a "${host_token%/*}")" = 700
	expect 'no command line has the token' not_logged "$test_token"
	expect 'the token has the name of its file' logged \
		"systemd-creds encrypt --name=${host_token##*/} - -"

	token_before=$(cksum "$host_token")
	expect_status 0 'step 2 keeps a usable token without a terminal' \
		run_step 2.root.sh
	set_stub decrypt-status 1
	expect_status 1 'step 2 fails without a terminal for an unusable token' \
		run_step 2.root.sh
	expect 'step 2 names the unusable token' output_has \
		"Stored DuckDNS token cannot be decrypted: $host_token"
	expect 'a failed step 2 keeps the stored token' test \
		"$(cksum "$host_token")" = "$token_before"
	expect_status 0 'step 2 replaces an unusable token' \
		enter_token fedcba98-7654-3210-fedc-ba9876543210
	expect 'the replaced token differs' test \
		"$(cksum "$host_token")" != "$token_before"
	expect 'step 2 leaves no temporary file' test \
		"$(find "$host_root" -type f)" = "$host_token"
}

check_on_port() {
	(
		AEGIS_TRAEFIK_TEST_PORT=$1
		AEGIS_TRAEFIK_TEST_WAIT_SECONDS=1
		export AEGIS_TRAEFIK_TEST_PORT AEGIS_TRAEFIK_TEST_WAIT_SECONDS
		run_step 4.root.sh
	)
}

test_last_step() {
	make_host last
	run_step 1.root.sh || exit 1
	set_stub systemctl-is-active 3
	expect_status 1 'step 4 fails at once when Traefik does not run' \
		run_step 4.root.sh
	expect 'step 4 names the service' output_has 'traefik.service is not active'
	set_stub systemctl-is-active 0
	free_port=$(pick_free_port) || exit 1
	expect_status 1 'step 4 checks the certificate' check_on_port "$free_port"
	expect 'step 4 waits for the certificate' output_has 'Waiting up to 1 seconds'
}

test_removal() {
	make_host removal
	run_step 1.root.sh || exit 1
	store_token
	printf '{}\n' >"$host_root/etc/traefik/acme.json"
	aegis_route set notes 5000 >/dev/null 2>&1 || exit 1
	printf 'other\n' >"$host_root/etc/credstore.encrypted/other"
	printf 'partial\n' >"$host_routes/.notes.new"
	printf 'partial\n' >"$host_token.new"
	files_before=$(snapshot_host)
	: >"$host_log"
	set_stub systemctl-disable 1
	expect_status 1 'the removal fails when Traefik does not stop' \
		run_step r0.root.pacman.sh
	expect 'the package stays when Traefik does not stop' not_logged \
		'^pacman -R'
	set_stub systemctl-disable 0
	set_stub pacman-Rn 1
	expect_status 1 'the removal fails when the package stays' \
		run_step r0.root.pacman.sh
	expect 'a failed removal removes no file' test \
		"$(snapshot_host)" = "$files_before"
	set_stub pacman-Rn 0
	chmod 500 "${host_token%/*}" || exit 1
	expect_status 1 'the removal fails when the token stays' \
		run_step r0.root.pacman.sh
	chmod 700 "${host_token%/*}" || exit 1
	expect_status 0 'the removal succeeds' run_step r0.root.pacman.sh
	expect 'the removal leaves the files of others only' test \
		"$(find "$host_root" -type f)" = \
		"$host_root/etc/credstore.encrypted/other"
	expect 'the removal leaves no empty folder of the module' test ! -e \
		"$host_root/etc/traefik" -a ! -e \
		"$host_root/etc/systemd/system/traefik.service.d"
	set_stub pacman-Q 1
	: >"$host_log"
	expect_status 0 'a removal without the package succeeds' \
		run_step r0.root.pacman.sh
	expect 'a removal without the package stops no service' not_logged \
		' disable '
}

test_install
test_start
test_token
test_last_step
test_removal
finish_tests
