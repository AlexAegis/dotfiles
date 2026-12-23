#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=traefik-helpers.sh
. "$(dirname -- "$0")/traefik-helpers.sh"

traefik_binary=$(command -v traefik) || {
	if [ -n "${CI:-}" ]; then
		printf 'FAIL: traefik binary missing (required in CI)\n'
		exit 1
	fi
	printf 'skipped: no traefik binary\n'
	exit 0
}

traefik_pid=
backend_pid=

stop_process() {
	[ -n "$1" ] || return 0
	kill "$1" 2>/dev/null
	wait "$1" 2>/dev/null
}

trap 'trap "" HUP INT TERM; stop_process "$traefik_pid"; stop_process "$backend_pid"; rm -rf -- "${scratch:?}"' EXIT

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
		--configfile "$host/traefik.yml" >"$host/traefik.log" 2>&1 &
	traefik_pid=$!
	wait_for_port "$https_port" || {
		cat "$host/traefik.log"
		exit 1
	}
}

start_backend() {
	python3 -I "$repo_root/test/traefik-backend.py" "$backend_port" &
	backend_pid=$!
	wait_for_port "$backend_port" || exit 1
}

store_certificate() {
	cat >"$host_root/etc/traefik/acme.json" <<JSON || exit 1
{
  "letsencrypt": {
    "Account": null,
    "Certificates": [
      {
        "domain": { "main": "*.$test_domain" },
        "certificate": "$(base64 -w 0 "$host/certificate-$1.txt")",
        "key": "$(base64 -w 0 "$host/key-$1.txt")",
        "Store": "default"
      }
    ]
  }
}
JSON
	chmod 600 "$host_root/etc/traefik/acme.json" || exit 1
}

expect_fault() {
	expectation=$1
	wanted_fault=$2
	shift 2
	fault_tries=50
	until
		fault_status=0
		"$@" >"$command_output" 2>&1 || fault_status=$?
		[ "$fault_status" -eq 1 ] && output_has "$wanted_fault"
	do
		fault_tries=$((fault_tries - 1))
		if [ "$fault_tries" -eq 0 ]; then
			fail "$expectation (status $fault_status)"
			sed 's/^/    /' "$command_output"
			return
		fi
		sleep 0.1
	done
	pass "$expectation"
}

log_has_certificate_error() {
	log_tries=50
	until grep -qiE '(error|unable).*certificate' "$host/traefik.log"; do
		log_tries=$((log_tries - 1))
		[ "$log_tries" -gt 0 ] || return 1
		sleep 0.1
	done
}

log_names_file() {
	reload_tries=100
	until grep -qF -- "/$1" "$host/traefik.log"; do
		reload_tries=$((reload_tries - 1))
		[ "$reload_tries" -gt 0 ] || return 1
		sleep 0.1
	done
}

trusted_route() {
	run_in_host env "CURL_CA_BUNDLE=$host/certificate-60.txt" \
		"AEGIS_TRAEFIK_TEST_PORT=$https_port" \
		AEGIS_TRAEFIK_TEST_WAIT_SECONDS=20 \
		"$host_root/usr/local/bin/aegis-route" "$@"
}

ask() {
	curl -q --silent --noproxy '*' --max-time 10 \
		--cacert "$host/certificate-60.txt" --path-as-is \
		--connect-to "$1:443:127.0.0.1:$https_port" "https://$1$2"
}

expect_answer() {
	answer_tries=50
	until
		answer=$(ask "$2" "$3")
		[ "$answer" = "$4" ]
	do
		answer_tries=$((answer_tries - 1))
		[ "$answer_tries" -gt 0 ] || break
		sleep 0.1
	done
	expect "$1 (answer: $answer)" test "$answer" = "$4"
}

test_missing_certificate() {
	expect_fault 'check fails without a certificate' \
		"no certificate for *.$test_domain" trusted_route check
	expect 'check names the command for the errors' output_has \
		'sudo journalctl --unit=traefik.service'
	expect 'check searches the log since the last start' logged \
		'journalctl --unit=traefik.service --invocation=0 --grep=(error|unable).*certificate --lines=1 --output=cat --quiet'
	expect 'Traefik logs a failed request as check searches it' \
		log_has_certificate_error
	expect 'the log has no color codes' test -z \
		"$(tr -cd '\033' <"$host/traefik.log")"

	set_stub certificate-error "Unable to obtain ACME certificate for domains error=\"result (KO) used url [https://www.duckdns.org/update?clear=false&domains=a.duckdns.org&token=$test_token&txt=x]\""
	wait_start=$(date +%s)
	expect_status 1 'check --wait fails for a reported error' \
		trusted_route check --wait
	expect 'check --wait does not wait after a reported error' test \
		"$(($(date +%s) - wait_start))" -lt 10
	expect 'check prints the reported error' output_has 'result (KO)'
	expect 'check hides the token in the error' output_lacks "$test_token"
	expect 'check names the command for a retry' output_has \
		'Retry: sudo systemctl restart traefik.service'
	set_stub certificate-error ''

	(sleep 1 && serve_certificate 60) &
	expect_status 0 'check --wait succeeds when the certificate comes' \
		trusted_route check --wait
	expect 'check prints the end of the certificate' output_has \
		"Certificate for *.$test_domain: valid until "
}

test_routes() {
	start_backend
	expect_status 0 'set adds a route' trusted_route set notes "$backend_port"
	expect_status 0 'check --wait succeeds for a new route' \
		trusted_route check --wait notes
	expect 'check names the answer of the route' output_has \
		"Answer from https://notes.$test_domain"
	expect_answer 'a route needs no restart and keeps an encoded slash' \
		"notes.$test_domain" '/@scope%2Fname?a=%2F' \
		"/@scope%2Fname?a=%2F notes.$test_domain https"
	for yaml_word in 5000 null on 1e3; do
		trusted_route set "$yaml_word" "$backend_port" >/dev/null || exit 1
		expect_answer "the route name $yaml_word works" \
			"$yaml_word.$test_domain" / "/ $yaml_word.$test_domain https"
	done
	expect_answer 'an unknown name has no page' "other.$test_domain" / \
		'404 page not found'
	outside_status=0
	curl -q --silent --insecure --noproxy '*' --max-time 10 \
		--connect-to "example.test:443:127.0.0.1:$https_port" \
		https://example.test/ >/dev/null || outside_status=$?
	expect 'a name outside the certificate gets no connection' test \
		"$outside_status" -eq 35

	stop_process "$traefik_pid"
	start_traefik
	expect_answer 'a route is there after a restart' "notes.$test_domain" / \
		"/ notes.$test_domain https"

	stop_process "$backend_pid"
	backend_pid=
	expect_fault 'check fails for a stopped service' \
		"no answer from 127.0.0.1:$backend_port for notes.$test_domain" \
		trusted_route check notes
	expect_status 0 'check of the certificate needs no service' \
		trusted_route check
	trusted_route remove notes >/dev/null || exit 1
	expect_answer 'a removed route has no page' "notes.$test_domain" / \
		'404 page not found'

	printf 'http: [\n' >"$host_routes/_broken.yml"
	trusted_route set late "$backend_port" >/dev/null 2>&1 || exit 1
	mv -- "$host_routes/_broken.yml" "$host_routes/_renamed.yml" || exit 1
	expect 'Traefik reads the routes again after the new route' \
		log_names_file _renamed.yml
	expect_status 1 'check fails for a route that Traefik did not load' \
		trusted_route check late
	expect 'check names the route that is not loaded' output_has \
		'Traefik did not load route late'
	rm -f -- "$host_routes/_renamed.yml"
}

test_bad_certificate() {
	expect_fault 'check fails for an untrusted certificate' \
		"certificate for *.$test_domain is not trusted" run_in_host \
		env "AEGIS_TRAEFIK_TEST_PORT=$https_port" \
		"$host_root/usr/local/bin/aegis-route" check

	stop_process "$traefik_pid"
	serve_certificate 10
	start_traefik
	expect_fault 'check fails for a certificate that ends soon' \
		"certificate for *.$test_domain ends in less than 14 days: " \
		run_in_host env "CURL_CA_BUNDLE=$host/certificate-10.txt" \
		"AEGIS_TRAEFIK_TEST_PORT=$https_port" \
		"$host_root/usr/local/bin/aegis-route" check

	stop_process "$traefik_pid"
	rm -f -- "$host_routes/_certificate.yml"
	store_certificate 60
	start_traefik
	expect_status 0 'Traefik serves a stored certificate' \
		trusted_route check --wait
	expect 'Traefik logs no certificate error with a stored certificate' \
		test -z "$(grep -iE '(error|unable).*certificate' "$host/traefik.log")"

	stop_process "$traefik_pid"
	store_certificate 10
	start_traefik
	expect 'Traefik logs a failed renewal as check searches it' \
		log_has_certificate_error

	stop_process "$traefik_pid"
	store_certificate 60
	printf 'http: [\n' >"$host_routes/_broken.yml"
	start_traefik
	expect_fault 'check fails when a file stops the loading of all routes' \
		"Traefik did not load $host_routes" trusted_route check
}

test_watchdog() {
	stop_process "$traefik_pid"
	traefik_pid=
	watchdog_status=0
	watchdog_count=$(cd "$host" && DUCKDNS_TOKEN=$test_token python3 -I \
		"$repo_root/test/traefik-watchdog.py" notify.sock 4 \
		"$traefik_binary" --configfile "$host/traefik.yml") ||
		watchdog_status=$?
	if [ "$watchdog_status" -eq 77 ] && [ -z "${CI:-}" ]; then
		printf 'skipped: no Unix sockets here for the watchdog test\n'
		return
	fi
	expect "Traefik answers the watchdog of systemd (${watchdog_count:-0} times)" \
		test "${watchdog_count:-0}" -ge 4
}

make_host binary
run_step 1.root.sh || exit 1
https_port=$(pick_free_port) || exit 1
backend_port=$(pick_free_port) || exit 1
make_certificate 60
make_certificate 10
write_test_settings
start_traefik
test_missing_certificate
test_routes
test_bad_certificate
test_watchdog
finish_tests
