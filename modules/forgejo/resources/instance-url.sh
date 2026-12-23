# shellcheck shell=sh

aegis_forgejo_url_host() {
	url_authority=${1#*://}
	printf '%s\n' "${url_authority%:*}"
}

aegis_forgejo_url_fault() {
	url_label='[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?'
	url_host=$(aegis_forgejo_url_host "$1")
	case $1 in
		"https://$url_host" | "http://$url_host:$2")
			if [ "${#url_host}" -le 253 ] &&
				aegis_forgejo_matches "$url_host" "$url_label(\.$url_label)*" &&
				! aegis_forgejo_matches "$url_host" '[0-9.]+'; then
				return 0
			fi
			;;
	esac
	printf 'must be https://<host> or http://<host>:%s, with a lowercase host name\n' \
		"$2"
}

aegis_forgejo_instance_host() {
	aegis_forgejo_url_host "$(aegis_forgejo_instance_value INSTANCE_URL)"
}

aegis_forgejo_instance_uses_https() {
	case $(aegis_forgejo_instance_value INSTANCE_URL) in
		https://*) return 0 ;;
		*) return 1 ;;
	esac
}
