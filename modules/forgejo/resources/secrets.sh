#!/bin/sh
# shellcheck source-path=SCRIPTDIR
set -eu
umask 077

aegis_forgejo_library_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=library.sh
. "$aegis_forgejo_library_dir/library.sh"

create_secret() {
	generator_key=$(printf '%s\n' "$1" | LC_ALL=C tr '[:lower:]' '[:upper:]')
	aegis_forgejo_begin_file "$aegis_forgejo_secrets_dir/$1" || return 1
	if "$aegis_forgejo_binary" generate secret "$generator_key" \
		>"$aegis_forgejo_pending_file" && [ -s "$aegis_forgejo_pending_file" ]; then
		aegis_forgejo_commit_file "$aegis_forgejo_secrets_dir/$1" 640 \
			"$aegis_forgejo_config_owner"
		return
	fi
	aegis_forgejo_discard_pending_file
	return 1
}

[ -r "$aegis_forgejo_template_file" ] ||
	aegis_forgejo_fail "missing $aegis_forgejo_template_file"
secret_names=$(LC_ALL=C sed -n \
	's|^[A-Z_]*_URI = file:@SECRETS_DIR@/\([a-z_]*\)$|\1|p' \
	"$aegis_forgejo_template_file")
[ -n "$secret_names" ] ||
	aegis_forgejo_fail "no secret file in $aegis_forgejo_template_file"

case ${1:-} in
	'')
		install -d -m 750 -o "$aegis_forgejo_admin_user" \
			-g "$aegis_forgejo_service_group" -- "$aegis_forgejo_secrets_dir"
		for secret_name in $secret_names; do
			[ ! -s "$aegis_forgejo_secrets_dir/$secret_name" ] || continue
			create_secret "$secret_name" ||
				aegis_forgejo_fail "cannot create secret file $secret_name"
		done
		;;
	--check)
		missing_count=0
		for secret_name in $secret_names; do
			[ ! -s "$aegis_forgejo_secrets_dir/$secret_name" ] || continue
			aegis_forgejo_error "secret file \
$aegis_forgejo_secrets_dir/$secret_name is missing or empty"
			missing_count=$((missing_count + 1))
		done
		[ "$missing_count" -eq 0 ]
		;;
	*)
		printf 'Usage: secrets.sh [--check]\n' >&2
		exit 2
		;;
esac
