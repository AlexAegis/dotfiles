# shellcheck shell=sh
# shellcheck disable=SC2034

: "${host:=}" "${host_root:=}" "${host_routes:=}" "${https_port:=}"
: "${test_domain:=}" "${traefik_binary:=}"

test_token=01234567-89ab-cdef-0123-456789abcdef

stop_process() {
	[ -n "$1" ] || return 0
	kill "$1" 2>/dev/null
	wait "$1" 2>/dev/null
}

wait_for_port() {
	port_tries=100
	until [ "$port_tries" -eq 0 ]; do
		port_status=0
		curl -q --silent --noproxy '*' --output /dev/null \
			"http://127.0.0.1:$1/" || port_status=$?
		[ "$port_status" -eq 7 ] || return 0
		port_tries=$((port_tries - 1))
		sleep 0.1
	done
	return 1
}

make_certificate() {
	openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
		-days "$1" -subj "/CN=*.$test_domain" \
		-addext "subjectAltName=DNS:*.$test_domain" \
		-keyout "$host/key-$1.txt" -out "$host/certificate-$1.txt" \
		2>/dev/null || exit 1
}

serve_certificate() {
	cat >"$host_routes/_certificate.new" <<YAML || exit 1
tls:
  certificates:
    - certFile: $host/certificate-$1.txt
      keyFile: $host/key-$1.txt
YAML
	mv -f -- "$host_routes/_certificate.new" "$host_routes/_certificate.yml"
}

write_test_settings() {
	sed -e "s|127\.0\.0\.1:443|127.0.0.1:$https_port|" \
		-e "s|/etc/traefik/|$host_root/etc/traefik/|" \
		-e 's|^\( *\)storage:|\1caServer: https://127.0.0.1:1/\n&|' \
		-e 's|^providers:|&\n  providersThrottleDuration: 100ms|' \
		"$host_root/etc/traefik/traefik.yml" >"$host/traefik.yml" || exit 1
	settings_count=$(grep -cE "caServer: https://127\.0\.0\.1:1/|127\.0\.0\.1:$https_port|$host_root/etc/traefik/(acme.json|routes)|providersThrottleDuration" \
		"$host/traefik.yml")
	[ "$settings_count" -eq 5 ] || {
		printf 'FAIL: test settings are not complete\n'
		exit 1
	}
}

start_traefik() {
	DUCKDNS_TOKEN=$test_token "$traefik_binary" \
		--configfile "$host/${1:-traefik}.yml" >"$host/${1:-traefik}.log" 2>&1 &
	traefik_pid=$!
	wait_for_port "${2:-$https_port}" || {
		cat "$host/${1:-traefik}.log"
		exit 1
	}
}
