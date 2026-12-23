#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -u
umask 077

# shellcheck source=resources/library.sh
. ./resources/library.sh

if [ -e "$token_file" ]; then
	! systemd-creds decrypt "--name=$token_name" "$token_file" - \
		</dev/null >/dev/null 2>&1 || exit 0
	printf 'Stored DuckDNS token cannot be decrypted: %s\n' "$token_file" >&2
fi
[ -t 0 ] ||
	fail 'no usable DuckDNS token: run pont -fx traefik in a terminal'

new_token_file=$token_file.new
saved_tty=$(stty -g) || fail 'cannot read terminal settings'
trap 'trap "" HUP INT TERM; stty "$saved_tty"; rm -f -- "$new_token_file"' EXIT
trap 'trap "" HUP INT TERM; exit 1' HUP INT TERM

stty -echo || fail 'cannot disable terminal echo'
printf 'DuckDNS token (hidden): ' >&2
IFS= read -r token || token=
stty "$saved_tty"
printf '\n' >&2

token=$(printf '%s' "$token" | tr -d '[:space:]')
printf '%s\n' "$token" |
	grep -Eqx '[0-9A-Fa-f]{8}(-[0-9A-Fa-f]{4}){3}-[0-9A-Fa-f]{12}' ||
	fail 'not a DuckDNS token: expected the format of a UUID'

mkdir -p -- "${token_file%/*}" || exit 1
printf '%s' "$token" |
	systemd-creds encrypt "--name=$token_name" - - >"$new_token_file" ||
	fail 'cannot encrypt the token'
if ! chmod 400 "$new_token_file" ||
	! mv -f -- "$new_token_file" "$token_file"; then
	fail "cannot store the token: $token_file"
fi
printf 'Stored: %s\n' "$token_file"
