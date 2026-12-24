#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

cat >"$scratch/mock-crate-server.py" <<'EOF' || exit 1
import hashlib, http.server, json, os, struct, sys, threading

state_dir = sys.argv[1]
expected_auth = sys.argv[2]
mode_file = os.path.join(state_dir, "mode")
uploads_file = os.path.join(state_dir, "uploads.json")
redir_hits_file = os.path.join(state_dir, "redirect-hits")

def mode():
    if os.path.exists(mode_file):
        return open(mode_file, encoding="utf-8").read().strip()
    return "ok"

class RedirTarget(http.server.BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        pass
    def do_GET(self):
        with open(redir_hits_file, "a", encoding="utf-8") as f:
            f.write(f"GET {self.path} {self.headers.get('Authorization', '')}\n")
        self.send_response(200)
        self.end_headers()
    def do_PUT(self):
        with open(redir_hits_file, "a", encoding="utf-8") as f:
            f.write(f"PUT {self.path} {self.headers.get('Authorization', '')}\n")
        self.send_response(200)
        self.end_headers()

redir_server = http.server.HTTPServer(("127.0.0.1", 0), RedirTarget)
threading.Thread(target=redir_server.serve_forever, daemon=True).start()
redir_url = f"http://127.0.0.1:{redir_server.server_port}/stolen"

class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        pass

    def _send_json(self, code, obj):
        raw = json.dumps(obj).encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def do_GET(self):
        auth = self.headers.get("Authorization", "")
        if auth != expected_auth:
            self._send_json(401, {"message": "unauthorized"})
            return
        m = mode()
        if m == "redirect":
            self.send_response(302)
            self.send_header("Location", redir_url)
            self.end_headers()
            return
        if self.path == "/index/config.json":
            if m == "bad-config-json":
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b"not-json")
                return
            if m == "missing-api":
                self._send_json(200, {"dl": "http://127.0.0.1/dl"})
                return
            port = self.server.server_port
            self._send_json(200, {"api": f"http://127.0.0.1:{port}/cargo-api"})
        else:
            self._send_json(404, {"message": "not found"})

    def do_PUT(self):
        auth = self.headers.get("Authorization", "")
        if auth != expected_auth:
            self._send_json(401, {"message": "unauthorized"})
            return
        m = mode()
        if m == "put-redirect":
            self.send_response(302)
            self.send_header("Location", redir_url)
            self.end_headers()
            return
        if m == "put-500":
            self._send_json(500, {"errors": [{"detail": "server error"}]})
            return
        if m == "put-200-errors":
            self._send_json(200, {"errors": [{"detail": "crate rejected"}]})
            return
        if self.path != "/cargo-api/api/v1/crates/new":
            self._send_json(404, {"message": "not found"})
            return
        length = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(length)
        meta_len = struct.unpack("<I", body[:4])[0]
        meta = json.loads(body[4:4 + meta_len].decode("utf-8"))
        crate_len = struct.unpack("<I", body[4 + meta_len:8 + meta_len])[0]
        crate_raw = body[8 + meta_len:8 + meta_len + crate_len]
        record = {
            "meta": meta,
            "crate_sha256": hashlib.sha256(crate_raw).hexdigest(),
            "crate_len": len(crate_raw),
        }
        with open(uploads_file, "w", encoding="utf-8") as f:
            json.dump(record, f)
        if m == "put-200-warnings":
            self._send_json(200, {"warnings": {"invalid_categories": ["demo"]}})
            return
        self._send_json(200, {"warnings": {}})

server = http.server.HTTPServer(("127.0.0.1", 0), Handler)
with open(os.path.join(state_dir, "port"), "w", encoding="utf-8") as f:
    f.write(str(server.server_port))
server.serve_forever()
EOF

server_pid=
stop_mock_server() {
	[ -n "$server_pid" ] || return 0
	kill "$server_pid" 2>/dev/null || true
	wait "$server_pid" 2>/dev/null || true
	server_pid=
}
trap 'trap "" HUP INT TERM; stop_mock_server; rm -rf -- "${scratch:?}"' EXIT

start_mock_server() {
	srv_dir=$1
	srv_auth=$2
	mkdir -p "$srv_dir" || exit 1
	python3 -I "$scratch/mock-crate-server.py" "$srv_dir" "$srv_auth" &
	server_pid=$!
	wait_count=0
	while [ ! -s "$srv_dir/port" ]; do
		kill -0 "$server_pid" 2>/dev/null || exit 1
		wait_count=$((wait_count + 1))
		[ "$wait_count" -lt 50 ] || exit 1
		sleep 0.1
	done
	mock_port=$(cat "$srv_dir/port")
}

test_crate_publish_tool() {
	make_host publish-tool
	mkdir -p "$host/srv" "$host/crate-src/greeter-0.2.0" "$host/no-toml/empty" \
		"$host/sym-toml/sym-0.1.0" "$host/no-pkg/nopkg-0.1.0" \
		"$host/no-name/noname-0.1.0" "$host/no-ver/nover-0.1.0" \
		"$host/bad-utf8/bad-0.1.0" || exit 1
	pub_auth="Bearer ${stub_secret}-pub"
	start_mock_server "$host/srv" "$pub_auth"

	cat >"$host/crate-src/greeter-0.2.0/Cargo.toml" <<'EOF' || exit 1
[package]
name = "greeter"
version = "0.2.0"
edition = "2021"
description = "Demo crate"
license = "MIT"

[dependencies]
hello = { version = "0.1", registry-index = "sparse+http://old.test:3300/api/packages/old/cargo/" }
serde = "1.0"
other = { version = "0.3", registry-index = "https://other.example/index/" }
EOF
	tar -czf "$host/greeter-0.2.0.crate" -C "$host/crate-src" greeter-0.2.0 ||
		exit 1
	tar -czf "$host/no-toml.crate" -C "$host/no-toml" empty || exit 1
	ln -s /etc/hosts "$host/sym-toml/sym-0.1.0/Cargo.toml" || exit 1
	tar -czf "$host/sym-toml.crate" -C "$host/sym-toml" sym-0.1.0 || exit 1
	printf '[dependencies]\n' >"$host/no-pkg/nopkg-0.1.0/Cargo.toml"
	tar -czf "$host/no-pkg.crate" -C "$host/no-pkg" nopkg-0.1.0 || exit 1
	printf '[package]\nversion = "0.1.0"\n' >"$host/no-name/noname-0.1.0/Cargo.toml"
	tar -czf "$host/no-name.crate" -C "$host/no-name" noname-0.1.0 || exit 1
	printf '[package]\nname = "onlyname"\n' >"$host/no-ver/nover-0.1.0/Cargo.toml"
	tar -czf "$host/no-ver.crate" -C "$host/no-ver" nover-0.1.0 || exit 1
	python3 -I -c 'import pathlib, sys; pathlib.Path(sys.argv[1]).write_bytes(b"\xff\xfe[package]\n")' \
		"$host/bad-utf8/bad-0.1.0/Cargo.toml" || exit 1
	tar -czf "$host/bad-utf8.crate" -C "$host/bad-utf8" bad-0.1.0 || exit 1

	expected_sha=$(sha256sum "$host/greeter-0.2.0.crate" | awk '{print $1}')
	printf '%s\n' "$pub_auth" >"$host/auth-file"

	expect_status 0 'crate-publish.py uploads crate using --token-file' \
		python3 -I "$forgejo_resources/crate-publish.py" \
		--token-file "$host/auth-file" \
		"http://127.0.0.1:$mock_port/index" \
		'http://old.test:3300/api/packages/old/cargo/' \
		"$host/greeter-0.2.0.crate"

	upload_json=$host/srv/uploads.json
	expect 'uploaded crate wire bytes match .crate file SHA-256' test \
		"$(jq -r '.crate_sha256' "$upload_json")" = "$expected_sha"
	expect 'old-index dependency maps to null target registry' test \
		"$(jq -r '.meta.deps[] | select(.name == "hello") | .registry' "$upload_json")" = null
	expect 'default dependency maps to crates.io index' test \
		"$(jq -r '.meta.deps[] | select(.name == "serde") | .registry' "$upload_json")" = \
		'https://github.com/rust-lang/crates.io-index'
	expect 'unrelated registry index is preserved' test \
		"$(jq -r '.meta.deps[] | select(.name == "other") | .registry' "$upload_json")" = \
		'https://other.example/index/'

	closed_proxy=http://127.0.0.1:1
	expect_status 0 'crate-publish.py sends no token through a proxy for this machine' \
		env "http_proxy=$closed_proxy" "HTTP_PROXY=$closed_proxy" \
		no_proxy= NO_PROXY= python3 -I "$forgejo_resources/crate-publish.py" \
		--token-file "$host/auth-file" "http://127.1:$mock_port/index" \
		'http://old.test:3300/api/packages/old/cargo/' \
		"$host/greeter-0.2.0.crate"

	expect_status 0 'crate-publish.py reads authorization from stdin' \
		python3 -I "$forgejo_resources/crate-publish.py" \
		"http://127.0.0.1:$mock_port/index" \
		'http://old.test:3300/api/packages/old/cargo/' \
		"$host/greeter-0.2.0.crate" <"$host/auth-file"
	expect_status 0 'crate-publish.py reads authorization from stdin with --token-file -' \
		python3 -I "$forgejo_resources/crate-publish.py" \
		--token-file - \
		"http://127.0.0.1:$mock_port/index" \
		'http://old.test:3300/api/packages/old/cargo/' \
		"$host/greeter-0.2.0.crate" <"$host/auth-file"

	for bad_crate in no-toml.crate sym-toml.crate no-pkg.crate \
		no-name.crate no-ver.crate bad-utf8.crate; do
		rm -f -- "$upload_json"
		expect_status 1 "crate-publish.py rejects $bad_crate cleanly" \
			python3 -I "$forgejo_resources/crate-publish.py" \
			--token-file "$host/auth-file" \
			"http://127.0.0.1:$mock_port/index" \
			'http://old.test:3300/api/packages/old/cargo/' "$host/$bad_crate"
		expect "$bad_crate produces no Python traceback" output_lacks 'Traceback'
		expect "$bad_crate sends no upload" test ! -e "$upload_json"
	done

	printf 'put-200-errors\n' >"$host/srv/mode"
	expect_status 1 'crate-publish.py rejects HTTP 200 response with errors array' \
		python3 -I "$forgejo_resources/crate-publish.py" \
		--token-file "$host/auth-file" \
		"http://127.0.0.1:$mock_port/index" \
		'http://old.test:3300/api/packages/old/cargo/' \
		"$host/greeter-0.2.0.crate"
	expect 'HTTP 200 errors prints rejection detail' output_has 'crate rejected'
	expect 'HTTP 200 errors prints no traceback' output_lacks 'Traceback'

	printf 'put-200-warnings\n' >"$host/srv/mode"
	expect_status 0 'crate-publish.py accepts HTTP 200 response with warnings only' \
		python3 -I "$forgejo_resources/crate-publish.py" \
		--token-file "$host/auth-file" \
		"http://127.0.0.1:$mock_port/index" \
		'http://old.test:3300/api/packages/old/cargo/' \
		"$host/greeter-0.2.0.crate"

	printf 'redirect\n' >"$host/srv/mode"
	rm -f -- "$host/srv/redirect-hits"
	expect_status 1 'crate-publish.py refuses HTTP 302 redirect on config.json' \
		python3 -I "$forgejo_resources/crate-publish.py" \
		--token-file "$host/auth-file" \
		"http://127.0.0.1:$mock_port/index" \
		'http://old.test:3300/api/packages/old/cargo/' \
		"$host/greeter-0.2.0.crate"
	expect 'config.json redirect refusal reports HTTP 302' \
		output_has 'Refused HTTP 302'
	expect 'config.json redirect target received zero requests' \
		test ! -e "$host/srv/redirect-hits"

	printf 'put-redirect\n' >"$host/srv/mode"
	rm -f -- "$host/srv/redirect-hits"
	expect_status 1 'crate-publish.py refuses HTTP 302 redirect on upload' \
		python3 -I "$forgejo_resources/crate-publish.py" \
		--token-file "$host/auth-file" \
		"http://127.0.0.1:$mock_port/index" \
		'http://old.test:3300/api/packages/old/cargo/' \
		"$host/greeter-0.2.0.crate"
	expect 'upload redirect refusal reports HTTP 302' \
		output_has 'Refused HTTP 302'
	expect 'upload redirect target received zero requests' \
		test ! -e "$host/srv/redirect-hits"

	printf 'bad-config-json\n' >"$host/srv/mode"
	expect_status 1 'crate-publish.py rejects invalid config.json' \
		python3 -I "$forgejo_resources/crate-publish.py" \
		--token-file "$host/auth-file" \
		"http://127.0.0.1:$mock_port/index" \
		'http://old.test:3300/api/packages/old/cargo/' \
		"$host/greeter-0.2.0.crate"

	printf 'missing-api\n' >"$host/srv/mode"
	expect_status 1 'crate-publish.py rejects config.json without api URL' \
		python3 -I "$forgejo_resources/crate-publish.py" \
		--token-file "$host/auth-file" \
		"http://127.0.0.1:$mock_port/index" \
		'http://old.test:3300/api/packages/old/cargo/' \
		"$host/greeter-0.2.0.crate"

	printf 'put-500\n' >"$host/srv/mode"
	expect_status 1 'crate-publish.py fails cleanly on HTTP 500 upload error' \
		python3 -I "$forgejo_resources/crate-publish.py" \
		--token-file "$host/auth-file" \
		"http://127.0.0.1:$mock_port/index" \
		'http://old.test:3300/api/packages/old/cargo/' \
		"$host/greeter-0.2.0.crate"
	stop_mock_server
}

test_crate_publish_tool
finish_tests
