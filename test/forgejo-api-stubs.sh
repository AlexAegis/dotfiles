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
		-H | --header | --max-time | --noproxy | --write-out) shift 2 ;;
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
[ "$(stub_value api-transport-status 0)" -eq 0 ] || exit 28
cfg_line=
[ "$has_config" -ne 1 ] || cfg_line=$(cat)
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
