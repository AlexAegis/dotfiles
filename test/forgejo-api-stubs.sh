# shellcheck shell=sh

write_api_stubs() {
	api_stub_bin=$1
	write_stub "$api_stub_bin/systemd-creds" <<'EOF'
op=$1
shift
cred_name=
while [ "$#" -gt 0 ]; do
	case $1 in
		--name=*) cred_name=${1#--name=} ;;
		*) break ;;
	esac
	shift
done
case $op in
	encrypt)
		[ "$(stub_value creds-encrypt-status 0)" -eq 0 ] || exit 1
		plain=$(cat)
		[ -n "$plain" ] || exit 1
		[ "$(stub_value creds-encrypt-other 0)" -eq 0 ] || plain=other
		printf 'ENC:%s:%s\n' "$cred_name" "$plain"
		;;
	decrypt)
		[ "$(stub_value creds-decrypt-status 0)" -eq 0 ] || exit 1
		in_file=$1
		line=$(cat "$in_file") || exit 1
		case $line in
			"ENC:$cred_name:"*) printf '%s' "${line#ENC:"$cred_name":}" ;;
			*) exit 1 ;;
		esac
		;;
	*) exit 2 ;;
esac
EOF
	write_stub "$api_stub_bin/curl" <<'EOF'
method=GET
out_file=
data_file=
url=
has_config=0
while [ "$#" -gt 0 ]; do
	case $1 in
		-X | --request)
			method=$2
			shift 2
			;;
		--output | -o)
			out_file=$2
			shift 2
			;;
		--data-binary)
			data_file=${2#@}
			shift 2
			;;
		--config)
			has_config=1
			shift 2
			;;
		-H | --header | --max-time | --noproxy | --retry | --retry-max-time | --write-out) shift 2 ;;
		-*) shift ;;
		*)
			url=$1
			shift
			;;
	esac
done
case $url in
	*/api/healthz) exit "$(stub_value curl-status 0)" ;;
esac
respond() {
	[ -z "$out_file" ] || printf '%s\n' "$2" >"$out_file"
	printf '%s' "$1"
	exit 0
}
respond_page() {
	page_query=${url#*\?}
	page=$(printf '%s\n' "$page_query" | tr '&' '\n' | sed -n 's/^page=//p')
	size=$(printf '%s\n' "$page_query" | tr '&' '\n' | sed -nE 's/^(per_page|limit)=//p')
	respond 200 "$(jq -c --argjson page "$page" --argjson size "$size" \
		'.[(($page - 1) * $size):($page * $size)]' "$stub_host/stubs/$1" \
		2>/dev/null || printf '[]')"
}
respond_head() {
	head_sha=$(jq -r --arg key "$2" '.[$key] // empty' "$stub_host/stubs/$1" 2>/dev/null)
	[ -n "$head_sha" ] || respond 404 '{"message":"Branch not found"}'
	respond 200 "$(jq -cn --arg field "$3" --arg head "$head_sha" \
		'{commit: {($field): $head}}')"
}
set_mirror_head() {
	[ -e "$stub_host/stubs/mirror-heads" ] || printf '{}\n' >"$stub_host/stubs/mirror-heads"
	jq -c --arg name "$1" --slurpfile source "$stub_host/stubs/github-heads" \
		'. + ($source[0] | with_entries(select(.key | startswith($name + ":"))))' \
		"$stub_host/stubs/mirror-heads" >"$stub_host/stubs/mirror-heads.new" &&
		mv "$stub_host/stubs/mirror-heads.new" "$stub_host/stubs/mirror-heads"
}
meet_other_migrations() {
	expected_count=$(stub_value parallel-migrations 0)
	[ "$expected_count" -gt 0 ] || return 0
	meeting=$stub_host/stubs/$1
	mkdir -p "$meeting/$2"
	meeting_deadline=$(($(date +%s) + 10))
	until present_count=$(find "$meeting" -mindepth 1 | wc -l) &&
		printf '%s\n' "$present_count" >>"$meeting-counts" &&
		{ [ "$present_count" -ge "$expected_count" ] || [ -e "$meeting-met" ]; }; do
		[ "$(date +%s)" -lt "$meeting_deadline" ] || break
		/usr/bin/env PATH=/usr/bin:/bin sleep 0.05
	done
	: >"$meeting-met"
	/usr/bin/env PATH=/usr/bin:/bin sleep 0.3
	rmdir "$meeting/$2"
}
cfg_line=
[ "$has_config" -ne 1 ] || cfg_line=$(cat)
case $url in
	https://api.github.com/*)
		[ "$(stub_value github-transport-status 0)" -eq 0 ] || exit 28
		path=/${url#https://api.github.com/}
		printf '%s %s\n' "$method" "$path" >>"$stub_host/stubs/github-calls.log"
		case $cfg_line in
			*"Authorization: Bearer $(stub_value github-expected-token unset)\""*) ;;
			*) respond 401 '{"message":"Bad credentials"}' ;;
		esac
		case $path in
			/user) respond "$(stub_value github-user-code 200)" '{"login":"octo"}' ;;
			/user/memberships/orgs\?*)
				members_code=$(stub_value github-organizations-code 200)
				[ "$members_code" = 200 ] ||
					respond "$members_code" '{"message":"forbidden"}'
				respond_page github-organizations
				;;
			/user/repos\?*)
				repos_code=$(stub_value github-repos-code 200)
				[ "$repos_code" = 200 ] || respond "$repos_code" '{"message":"failed"}'
				case $path in
					*"&page=$(stub_value github-repos-fail-page none)")
						respond 502 'bad gateway'
						;;
				esac
				if [ -f "$stub_host/stubs/github-repos-body" ]; then
					respond 200 "$(cat "$stub_host/stubs/github-repos-body")"
				fi
				respond_page github-repositories
				;;
			/repos/octo/*/branches/*)
				head_code=$(stub_value github-head-code 200)
				[ "$head_code" = 200 ] || respond "$head_code" '{"message":"failed"}'
				if [ -f "$stub_host/stubs/github-head-body" ]; then
					respond 200 "$(cat "$stub_host/stubs/github-head-body")"
				fi
				head_path=${path#/repos/octo/}
				respond_head github-heads "${head_path%%/*}:${head_path#*/branches/}" sha
				;;
		esac
		respond 404 '{"message":"Not Found"}'
		;;
esac
[ "$(stub_value api-transport-status 0)" -eq 0 ] || exit 28
if [ -n "$data_file" ] && [ -f "$data_file" ]; then
	cp "$data_file" "$stub_host/stubs/last-request-body"
fi
printf '%s %s\n' "$method" "${url#*://*/}" >>"$stub_host/stubs/api-calls.log"
path=/${url#*://*/}
auth_ok=1
if [ -f "$stub_host/stubs/api-expected-token" ]; then
	want_tok=$(cat "$stub_host/stubs/api-expected-token")
	case $cfg_line in
		*"Authorization: token $want_tok"*) ;;
		*) auth_ok=0 ;;
	esac
fi
if [ "$auth_ok" -eq 0 ]; then
	[ -z "$out_file" ] || printf '{"message":"unauthorized"}\n' >"$out_file"
	printf '401'
	exit 0
fi
case "$method:$path" in
	GET:/api/v1/user)
		code=$(stub_value api-user-code 200)
		body=$(stub_value api-user-body '{"login":"forge-admin","is_admin":true}')
		[ -z "$out_file" ] || printf '%s\n' "$body" >"$out_file"
		printf '%s' "$code"
		;;
	GET:/api/v1/orgs/*/repos\?*)
		list_code=$(stub_value mirror-list-code 200)
		if [ -f "$stub_host/stubs/mirror-list-fails-after-migrate" ] &&
			[ -e "$stub_host/stubs/migrate-bodies" ]; then
			list_code=500
		fi
		[ "$list_code" = 200 ] || respond "$list_code" '[]'
		respond_page mirror-repositories
		;;
	POST:/api/v1/repos/migrate)
		cat "$data_file" >>"$stub_host/stubs/migrate-bodies"
		migrate_name=$(jq -r .repo_name "$data_file")
		output_file=$(stub_value migrate-output-file '')
		[ -z "$output_file" ] ||
			cp -- "$output_file" "$stub_host/stubs/output-at-migration"
		meet_other_migrations started-migrations "$migrate_name"
		/usr/bin/env PATH=/usr/bin:/bin sleep "$(stub_value migrate-seconds 0)"
		exec 8>>"$stub_host/stubs/migrate-lock"
		flock 8
		migrate_code=$(stub_value "migrate-code-$migrate_name" 201)
		if [ "$migrate_code" != 201 ] &&
			[ "$(stub_value migrate-lists-failed 0)" -eq 0 ]; then
			stub_value "migrate-error-$migrate_name" \
				"$(stub_value migrate-error '{"message":"failed"}')" >"$out_file"
			flock -u 8
			meet_other_migrations answered-migrations "$migrate_name"
			printf '%s' "$migrate_code"
			exit 0
		fi
		[ "$(stub_value migrate-unlisted 0)" -eq 0 ] || respond 201 '{"id":1}'
		jq -c --arg name "$migrate_name" \
			'. + [{name: $name, mirror: true, mirror_interval: "8h0m0s"}]' \
			"$stub_host/stubs/mirror-repositories" >"$stub_host/stubs/repositories.new" &&
			mv "$stub_host/stubs/repositories.new" "$stub_host/stubs/mirror-repositories"
		set_mirror_head "$migrate_name"
		respond "$migrate_code" '{"id":1}'
		;;
	POST:/api/v1/repos/mirrors/*/mirror-sync)
		sync_name=${path#/api/v1/repos/mirrors/}
		sync_name=${sync_name%/mirror-sync}
		[ "$(stub_value sync-updates-head 0)" -eq 0 ] || set_mirror_head "$sync_name"
		respond "$(stub_value sync-code 200)" ''
		;;
	GET:/api/v1/repos/mirrors/*/branches/*)
		head_code=$(stub_value mirror-head-code 200)
		[ "$head_code" = 200 ] || respond "$head_code" '{"message":"failed"}'
		head_path=${path#/api/v1/repos/mirrors/}
		respond_head mirror-heads "${head_path%%/*}:${head_path#*/branches/}" id
		;;
	GET:/api/v1/orgs/*)
		org=${path#/api/v1/orgs/}
		if [ -f "$stub_host/stubs/api-org-$org-code" ]; then
			code=$(cat "$stub_host/stubs/api-org-$org-code")
			body=$(stub_value "api-org-$org-body" '{"visibility":"private"}')
		elif [ -f "$stub_host/stubs/org-$org" ]; then
			code=200
			vis=$(cat "$stub_host/stubs/org-$org")
			body=$(printf '{"username":"%s","visibility":"%s"}' "$org" "$vis")
		else
			code=404
			body='{"message":"not found"}'
		fi
		[ -z "$out_file" ] || printf '%s\n' "$body" >"$out_file"
		printf '%s' "$code"
		;;
	POST:/api/v1/orgs)
		code=$(stub_value api-create-org-code 201)
		if [ "$code" = 201 ] && [ -n "$data_file" ]; then
			org_u=$(jq -r '.username' "$data_file")
			org_v=$(jq -r '.visibility' "$data_file")
			printf '%s\n' "$org_v" >"$stub_host/stubs/org-$org_u"
		fi
		[ -z "$out_file" ] || printf '{"id":1}\n' >"$out_file"
		printf '%s' "$code"
		;;
	PATCH:/api/v1/admin/users/*)
		if [ -f "$stub_host/stubs/api-patch-once-code" ]; then
			code=$(cat "$stub_host/stubs/api-patch-once-code")
			body=$(stub_value api-patch-once-body '{"message":"rejected"}')
			rm -f -- "$stub_host/stubs/api-patch-once-code"
		else
			code=$(stub_value api-patch-user-code 200)
			body=$(stub_value api-patch-user-body '{"ok":true}')
		fi
		[ -z "$out_file" ] || printf '%s\n' "$body" >"$out_file"
		printf '%s' "$code"
		;;
	*)
		[ -z "$out_file" ] || printf '{}\n' >"$out_file"
		printf '404'
		;;
esac
EOF
}
