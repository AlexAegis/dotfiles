# shellcheck shell=sh

: "${aegis_forgejo_effective_uid:?}" "${aegis_forgejo_admin_user:?}"
: "${aegis_forgejo_admin_group:?}" "${aegis_forgejo_service_user:?}"
: "${aegis_forgejo_binary:?}" "${aegis_forgejo_work_dir:?}"
: "${aegis_forgejo_app_ini:?}" "${aegis_forgejo_admin_owner:?}"
: "${aegis_forgejo_credstore_dir:?}" "${aegis_forgejo_api_cred_name:?}"
: "${aegis_forgejo_api_cred_file:?}" "${aegis_forgejo_api_timeout_seconds:?}"
: "${aegis_forgejo_health_wait_seconds:?}" "${aegis_forgejo_service_unit:?}"
: "${aegis_forgejo_pending_file=}"

aegis_forgejo_local_base_url() {
	if [ -n "$aegis_forgejo_api_url_override" ]; then
		printf '%s\n' "${aegis_forgejo_api_url_override%/}"
		return 0
	fi
	api_port=$(aegis_forgejo_instance_value HTTP_PORT) || return 1
	printf 'http://127.0.0.1:%s\n' "$api_port"
}

aegis_forgejo_run_cli() {
	if [ "$aegis_forgejo_effective_uid" = 0 ]; then
		runuser -u "$aegis_forgejo_service_user" -- \
			env -u GITEA_WORK_DIR -u GITEA_CUSTOM -u FORGEJO_WORK_DIR \
			-u FORGEJO_CUSTOM "$aegis_forgejo_binary" \
			--work-path "$aegis_forgejo_work_dir" \
			--config "$aegis_forgejo_app_ini" "$@"
	else
		env -u GITEA_WORK_DIR -u GITEA_CUSTOM -u FORGEJO_WORK_DIR \
			-u FORGEJO_CUSTOM "$aegis_forgejo_binary" \
			--work-path "$aegis_forgejo_work_dir" \
			--config "$aegis_forgejo_app_ini" "$@"
	fi
}

aegis_forgejo_valid_token() {
	[ -n "$1" ] && aegis_forgejo_matches "$1" '[A-Za-z0-9._-]+'
}

aegis_forgejo_make_token() {
	made_token_user=$1
	made_token_nonce=$(od -An -tx1 -N4 /dev/urandom | tr -d ' \n')
	made_token_name=$2-$(date -u +%Y%m%dT%H%M%SZ)-$made_token_nonce
	made_token_scopes=$3
	made_token_scratch=$4
	if ! aegis_forgejo_run_cli admin user generate-access-token \
		--username "$made_token_user" --token-name "$made_token_name" \
		--scopes "$made_token_scopes" --raw \
		>"$made_token_scratch/raw-token" \
		2>"$made_token_scratch/token-errors"; then
		cat "$made_token_scratch/token-errors" >&2 || true
		aegis_forgejo_error "cannot generate a token for $made_token_user"
		return 1
	fi
	made_token=$(awk 'NF { line = $0 } END { print line }' \
		"$made_token_scratch/raw-token" | tr -d '\r')
	aegis_forgejo_valid_token "$made_token" || {
		aegis_forgejo_error 'generated token has an unexpected format'
		return 1
	}
	printf '%s\n' "$made_token"
}

aegis_forgejo_check_admin_user() {
	admin_check_name=$1
	if ! admin_list=$(aegis_forgejo_run_cli admin user list --admin 2>/dev/null); then
		printf 'unknown\n'
		return 0
	fi
	if printf '%s\n' "$admin_list" |
		LC_ALL=C awk -v target="$admin_check_name" \
			'$1 ~ /^[0-9]+$/ && ("x" $2) == ("x" target) { found = 1 } END { exit !found }'; then
		printf 'valid\n'
	else
		printf 'invalid\n'
	fi
}

aegis_forgejo_check_admin_user_readonly() {
	ro_admin_name=$1
	ro_scratch_dir=$2
	ro_db=$aegis_forgejo_work_dir/data/forgejo.db
	if [ ! -e "$ro_db" ] && [ ! -L "$ro_db" ]; then
		printf 'invalid\n'
		return 0
	fi
	if [ ! -f "$ro_db" ] || [ -L "$ro_db" ] || [ ! -r "$ro_db" ]; then
		printf 'unknown\n'
		return 0
	fi
	ro_copy_dir=$ro_scratch_dir/ro-db
	rm -rf -- "$ro_copy_dir"
	mkdir -p "$ro_copy_dir" || {
		printf 'unknown\n'
		return 0
	}
	cp -- "$ro_db" "$ro_copy_dir/forgejo.db" 2>/dev/null || {
		printf 'unknown\n'
		return 0
	}
	if [ -f "$ro_db-wal" ] && [ ! -L "$ro_db-wal" ]; then
		cp -- "$ro_db-wal" "$ro_copy_dir/forgejo.db-wal" 2>/dev/null || {
			printf 'unknown\n'
			return 0
		}
	fi
	python3 -I - "$ro_copy_dir/forgejo.db" "$ro_admin_name" <<'EOF'
import sqlite3, sys
db_path, target = sys.argv[1], sys.argv[2]
try:
    con = sqlite3.connect(db_path)
    try:
        has_table = con.execute(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='user'"
        ).fetchone()
        if not has_table:
            print("invalid")
            sys.exit(0)
        row = con.execute(
            'SELECT 1 FROM "user" WHERE name = ? AND is_admin = 1 LIMIT 1',
            (target,),
        ).fetchone()
        print("valid" if row else "invalid")
    finally:
        con.close()
except sqlite3.Error:
    print("unknown")
EOF
}

aegis_forgejo_cred_file_valid() {
	cred_target=$1
	[ -f "$cred_target" ] && [ ! -L "$cred_target" ] || return 1
	cred_meta=$(stat -c '%a %U:%G' -- "$cred_target" 2>/dev/null) || return 1
	[ "$cred_meta" = "400 $aegis_forgejo_admin_owner" ]
}

aegis_forgejo_read_credential() {
	read_cred_name=$1
	read_cred_file=$2
	read_dest_file=$3
	read_source=${4:-credstore}
	case $read_source in
		unit)
			if [ -z "${CREDENTIALS_DIRECTORY:-}" ] ||
				[ ! -f "$CREDENTIALS_DIRECTORY/$read_cred_name" ] ||
				[ -L "$CREDENTIALS_DIRECTORY/$read_cred_name" ]; then
				return 2
			fi
			if ! raw_cred=$(cat -- "$CREDENTIALS_DIRECTORY/$read_cred_name"); then
				return 2
			fi
			;;
		credstore)
			command -v systemd-creds >/dev/null 2>&1 || return 2
			aegis_forgejo_cred_file_valid "$read_cred_file" || return 1
			if ! raw_cred=$(systemd-creds decrypt "--name=$read_cred_name" \
				"$read_cred_file" - </dev/null 2>/dev/null); then
				return 1
			fi
			;;
		*) return 2 ;;
	esac
	raw_cred=${raw_cred%"$(printf '\r')"}
	aegis_forgejo_valid_token "$raw_cred" || return 1
	(umask 077 && printf '%s\n' "$raw_cred" >"$read_dest_file") || return 2
}

aegis_forgejo_encrypt_credential() {
	enc_cred_name=$1
	enc_cred_file=$2
	enc_source_file=$3
	command -v systemd-creds >/dev/null 2>&1 || {
		aegis_forgejo_error 'missing systemd-creds'
		return 1
	}
	if ! install -d -m 700 -o "$aegis_forgejo_admin_user" -g "$aegis_forgejo_admin_group" -- "$aegis_forgejo_credstore_dir"; then
		aegis_forgejo_error "cannot create $aegis_forgejo_credstore_dir"
		return 1
	fi
	aegis_forgejo_begin_file "$enc_cred_file" || return 1
	if (umask 077 && systemd-creds encrypt "--name=$enc_cred_name" - - \
		<"$enc_source_file" >"$aegis_forgejo_pending_file") &&
		[ -s "$aegis_forgejo_pending_file" ]; then
		aegis_forgejo_commit_file "$enc_cred_file" 400 "$aegis_forgejo_admin_owner"
		return
	fi
	aegis_forgejo_discard_pending_file
	aegis_forgejo_error "cannot encrypt credential $enc_cred_file"
	return 1
}

aegis_forgejo_api_request() {
	req_method=$1
	req_path=$2
	req_token_file=$3
	req_body_file=$4
	req_out_file=$5
	req_base=$(aegis_forgejo_local_base_url) || return 1
	req_token=
	IFS= read -r req_token <"$req_token_file" || [ -n "$req_token" ] || return 1
	aegis_forgejo_valid_token "$req_token" || return 1
	if [ -n "$req_body_file" ]; then
		printf 'header = "Authorization: token %s"\n' "$req_token" |
			curl -q --silent --show-error --noproxy '*' \
				--max-time "$aegis_forgejo_api_timeout_seconds" \
				--config - \
				--request "$req_method" \
				--header 'Accept: application/json' \
				--header 'Content-Type: application/json' \
				--data-binary "@$req_body_file" \
				--output "$req_out_file" \
				--write-out '%{http_code}' \
				"$req_base$req_path" 2>/dev/null
	else
		printf 'header = "Authorization: token %s"\n' "$req_token" |
			curl -q --silent --show-error --noproxy '*' \
				--max-time "$aegis_forgejo_api_timeout_seconds" \
				--config - \
				--request "$req_method" \
				--header 'Accept: application/json' \
				--output "$req_out_file" \
				--write-out '%{http_code}' \
				"$req_base$req_path" 2>/dev/null
	fi
}

aegis_forgejo_response_message() {
	jq -r 'if type == "object" and (.message | type) == "string" then .message else empty end' \
		"$1" 2>/dev/null || true
}

aegis_forgejo_check_api_credential() {
	cred_admin=$1
	cred_token_file=$2
	cred_body_file=$3
	cred_source=${4:-credstore}
	read_status=0
	aegis_forgejo_read_credential "$aegis_forgejo_api_cred_name" \
		"$aegis_forgejo_api_cred_file" "$cred_token_file" "$cred_source" ||
		read_status=$?
	case $read_status in
		0) ;;
		1)
			printf 'invalid\n'
			return 0
			;;
		*)
			printf 'unknown\n'
			return 0
			;;
	esac
	if ! api_code=$(aegis_forgejo_api_request GET /api/v1/user \
		"$cred_token_file" '' "$cred_body_file"); then
		printf 'unknown\n'
		return 0
	fi
	case $api_code in
		200)
			if ! api_login=$(jq -er \
				'([.login, .username] | map(select(type == "string" and length > 0)) | first) // empty' \
				"$cred_body_file" 2>/dev/null); then
				printf 'unknown\n'
				return 0
			fi
			if [ "$api_login" = "$cred_admin" ]; then
				printf 'valid\n'
			else
				printf 'invalid\n'
			fi
			;;
		401 | 403) printf 'invalid\n' ;;
		*) printf 'unknown\n' ;;
	esac
}

aegis_forgejo_check_org() {
	org_name=$1
	org_token_file=$2
	org_body_file=$3
	if ! org_code=$(aegis_forgejo_api_request GET "/api/v1/orgs/$org_name" \
		"$org_token_file" '' "$org_body_file"); then
		printf 'unknown\n'
		return 0
	fi
	case $org_code in
		200)
			if ! org_vis=$(jq -er \
				'.visibility | select(type == "string" and length > 0)' \
				"$org_body_file" 2>/dev/null); then
				printf 'unknown\n'
				return 0
			fi
			if [ "$org_vis" = private ]; then
				printf 'valid\n'
			else
				printf 'not_private\n'
			fi
			;;
		404) printf 'invalid\n' ;;
		*) printf 'unknown\n' ;;
	esac
}

aegis_forgejo_wait_healthz() {
	health_base=$(aegis_forgejo_local_base_url) || return 1
	health_url=$health_base/api/healthz
	wait_deadline=$(($(date +%s) + aegis_forgejo_health_wait_seconds))
	until curl -q --silent --fail --noproxy '*' --max-time 5 \
		--output /dev/null "$health_url"; do
		[ "$(date +%s)" -lt "$wait_deadline" ] || {
			aegis_forgejo_error "health check timed out after \
${aegis_forgejo_health_wait_seconds}s: $health_url \
(see journalctl -u $aegis_forgejo_service_unit)"
			return 1
		}
		sleep 1
	done
}
