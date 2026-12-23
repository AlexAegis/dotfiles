# shellcheck shell=sh

: "${aegis_forgejo_github_api_url:?}" "${aegis_forgejo_api_timeout_seconds:?}"
: "${aegis_forgejo_github_cred_name:?}" "${aegis_forgejo_github_cred_file:?}"

aegis_forgejo_repository_pattern='[A-Za-z0-9._-]{1,100}'

aegis_forgejo_valid_repository_name() {
	case $1 in
		. | ..) return 1 ;;
	esac
	aegis_forgejo_matches "$1" "$aegis_forgejo_repository_pattern"
}

aegis_forgejo_github_request() {
	github_path=$1
	github_token_source=$2
	github_out_file=$3
	github_token=
	IFS= read -r github_token <"$github_token_source" ||
		[ -n "$github_token" ] || return 1
	aegis_forgejo_valid_token "$github_token" || return 1
	printf 'header = "Authorization: Bearer %s"\n' "$github_token" |
		curl -q --silent --show-error --retry 2 --retry-max-time 30 \
			--max-time "$aegis_forgejo_api_timeout_seconds" \
			--config - \
			--header 'Accept: application/vnd.github+json' \
			--header 'X-GitHub-Api-Version: 2022-11-28' \
			--output "$github_out_file" \
			--write-out '%{http_code}' \
			"$aegis_forgejo_github_api_url$github_path" 2>/dev/null
}

aegis_forgejo_check_github_token() {
	if ! github_code=$(aegis_forgejo_github_request /user "$1" "$2"); then
		printf 'unknown\n'
		return 0
	fi
	case $github_code in
		200) printf 'valid\n' ;;
		401 | 403) printf 'invalid\n' ;;
		*) printf 'unknown\n' ;;
	esac
}

aegis_forgejo_check_github_credential() {
	github_read_status=0
	aegis_forgejo_read_credential "$aegis_forgejo_github_cred_name" \
		"$aegis_forgejo_github_cred_file" "$1" "${3:-credstore}" ||
		github_read_status=$?
	case $github_read_status in
		0) aegis_forgejo_check_github_token "$1" "$2" ;;
		1) printf 'invalid\n' ;;
		*) printf 'unknown\n' ;;
	esac
}
