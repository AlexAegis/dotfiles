#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=forgejo-helpers.sh
. "$(dirname -- "$0")/forgejo-helpers.sh"

cat >"$scratch/mock-server.py" <<'EOF' || exit 1
import hashlib, http.server, json, os, sys, threading

state_dir = sys.argv[1]
expected_auth = sys.argv[2]
npm_bytes = b"npm-tarball-payload-v1"
crate_bytes = b"crate-payload-v1"
npm_sha = hashlib.sha256(npm_bytes).hexdigest()
crate_sha = hashlib.sha256(crate_bytes).hexdigest()
mode_file = os.path.join(state_dir, "mode")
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
        if m == "redirect" and self.path != "/api/v1/user":
            self.send_response(302)
            self.send_header("Location", redir_url)
            self.end_headers()
            return
        if self.path == "/api/v1/user":
            self._send_json(200, {"login": "forge-admin", "is_admin": True})
        elif self.path.startswith("/api/v1/packages/packages?type=npm&page=1"):
            if m == "empty":
                self._send_json(200, [])
            elif m == "traversal":
                self._send_json(200, [{"type": "npm", "name": "../escape", "version": "1.0.0"}])
            elif m == "bad-type-rel":
                self._send_json(200, [{"type": "../escaped", "name": "demo", "version": "1.0.0"}])
            elif m == "bad-type-abs":
                self._send_json(200, [{"type": "/tmp/escaped", "name": "demo", "version": "1.0.0"}])
            elif m == "missing-name":
                self._send_json(200, [{"type": "npm", "version": "1.0.0"}])
            elif m == "null-name":
                self._send_json(200, [{"type": "npm", "name": None, "version": "1.0.0"}])
            elif m == "missing-version":
                self._send_json(200, [{"type": "npm", "name": "@priv/hello"}])
            elif m == "null-version":
                self._send_json(200, [{"type": "npm", "name": "@priv/hello", "version": None}])
            elif m == "dup":
                self._send_json(200, [
                    {"type": "npm", "name": "@priv/hello", "version": "1.0.0"},
                    {"type": "npm", "name": "@priv/hello", "version": "2.0.0"},
                ])
            elif m == "paginated":
                self._send_json(200, [
                    {"type": "npm", "name": f"@priv/p{i}", "version": "1.0.0"}
                    for i in range(50)
                ])
            else:
                self._send_json(200, [{"type": "npm", "name": "@priv/hello", "version": "1.0.0"}])
        elif self.path.startswith("/api/v1/packages/packages?type=npm&page=2"):
            if m == "paginated":
                self._send_json(200, [{"type": "npm", "name": "@priv/p50", "version": "1.0.0"}])
            else:
                self._send_json(200, [])
        elif self.path.startswith("/api/v1/packages/packages?type=cargo&page=1"):
            if m in ("empty", "traversal", "bad-type-rel", "bad-type-abs",
                     "missing-name", "null-name", "missing-version",
                     "null-version", "missing-sha", "dup", "paginated"):
                self._send_json(200, [])
            else:
                self._send_json(200, [{"type": "cargo", "name": "demo-crate", "version": "0.1.0"}])
        elif self.path.startswith("/api/v1/packages/packages?"):
            self._send_json(200, [])
        elif self.path.endswith("/files") and "/npm/" in self.path:
            if m == "missing-sha":
                self._send_json(200, [{"name": "hello-1.0.0.tgz"}])
                return
            sha = "0" * 64 if m == "bad-sha" else npm_sha
            if "p" in self.path and m == "paginated":
                idx = self.path.split("%2F")[1].split("/")[0]
                self._send_json(200, [{"name": f"{idx}.tgz", "sha256": npm_sha}])
            else:
                self._send_json(200, [{"name": "hello-1.0.0.tgz", "sha256": sha}])
        elif self.path.endswith("/cargo/demo-crate/0.1.0/files"):
            self._send_json(200, [{"name": "demo-crate-0.1.0.crate", "sha256": crate_sha}])
        elif self.path.startswith("/api/packages/packages/npm/"):
            self.send_response(200)
            self.send_header("Content-Length", str(len(npm_bytes)))
            self.end_headers()
            self.wfile.write(npm_bytes)
        elif self.path == "/api/packages/packages/cargo/api/v1/crates/demo-crate/0.1.0/download":
            self.send_response(200)
            self.send_header("Content-Length", str(len(crate_bytes)))
            self.end_headers()
            self.wfile.write(crate_bytes)
        else:
            self._send_json(404, {"message": "not found"})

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
	python3 -I "$scratch/mock-server.py" "$srv_dir" "$srv_auth" &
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

test_export_tool_and_command() {
	make_host export-cmd
	mkdir -p "$host/backup" "$host/srv" || exit 1
	api_tok="${stub_secret}-export-tok"
	start_mock_server "$host/srv" "token $api_tok"
	rm -f -- "$host_bin/curl"

	write_instance_env "INSTANCE_URL=http://forge.test:$mock_port" "HTTP_PORT=$mock_port" \
		ADMIN_NAME=forge-admin ADMIN_EMAIL=admin@mail.test \
		PACKAGE_OWNER=packages MIRROR_OWNER=mirrors "BACKUP_DIR=$host/backup"
	aegis_forgejo configure >/dev/null || exit 1
	mkdir -p "$host_root/etc/credstore.encrypted" || exit 1
	chmod 700 "$host_root/etc/credstore.encrypted" || exit 1
	printf 'ENC:forgejo-api:%s\n' "$api_tok" \
		>"$host_root/etc/credstore.encrypted/aegis-forgejo-api"
	chmod 400 "$host_root/etc/credstore.encrypted/aegis-forgejo-api" || exit 1

	expect_status 0 'aegis-forgejo export downloads npm and cargo packages' \
		aegis_forgejo export "$host/exported"
	expect 'export wrote npm tarball' test \
		"$(cat "$host/exported/npm/@priv/hello/hello-1.0.0.tgz")" = \
		npm-tarball-payload-v1
	expect 'export wrote cargo crate' test \
		"$(cat "$host/exported/cargo/demo-crate-0.1.0.crate")" = \
		crate-payload-v1
	expect 'export wrote manifest.json with two entries' test \
		"$(jq 'length' "$host/exported/manifest.json")" -eq 2

	mkdir -p "$host/stale-creds" || exit 1
	printf 'stale-unit-token\n' >"$host/stale-creds/forgejo-api"
	expect_status 0 'export ignores stale CREDENTIALS_DIRECTORY' \
		run_in_host env "CREDENTIALS_DIRECTORY=$host/stale-creds" \
		"$host_root/usr/local/bin/aegis-forgejo" export "$host/exported-stale"

	printf 'bad-sha\n' >"$host/srv/mode"
	expect_status 1 'export fails on checksum mismatch' \
		aegis_forgejo export "$host/exported-badsha"
	expect 'checksum mismatch reports error' output_has 'Checksum mismatch'

	printf 'traversal\n' >"$host/srv/mode"
	expect_status 1 'export refuses path traversal package name' \
		aegis_forgejo export "$host/exported-trav"
	expect 'path traversal error mentions unsafe package path' \
		output_has 'Unsafe package path component'
	expect 'path traversal writes no escaped file' test \
		! -e "$host/exported-trav/escape"

	printf 'bad-type-rel\n' >"$host/srv/mode"
	expect_status 1 'export refuses relative traversal in package type' \
		aegis_forgejo export "$host/exported-reltype"
	expect 'relative bad package type writes nothing outside output dir' \
		test ! -e "$host/escaped"

	printf 'bad-type-abs\n' >"$host/srv/mode"
	expect_status 1 'export refuses absolute path in package type' \
		aegis_forgejo export "$host/exported-abstype"

	for bad_meta in missing-name null-name missing-version null-version; do
		printf '%s\n' "$bad_meta" >"$host/srv/mode"
		expect_status 1 "export rejects $bad_meta without Python traceback" \
			aegis_forgejo export "$host/exported-$bad_meta"
		expect "$bad_meta prints diagnostic" output_has 'Invalid package metadata'
		expect "$bad_meta prints no traceback" output_lacks 'Traceback'
	done

	printf 'missing-sha\n' >"$host/srv/mode"
	expect_status 1 'export rejects missing file sha256 without Python traceback' \
		aegis_forgejo export "$host/exported-nosha"
	expect 'missing-sha prints diagnostic' output_has 'Missing file sha256'
	expect 'missing-sha prints no traceback' output_lacks 'Traceback'

	printf 'dup\n' >"$host/srv/mode"
	expect_status 1 'export refuses duplicate destination path' \
		aegis_forgejo export "$host/exported-dup"
	expect 'duplicate export reports duplicate path error' \
		output_has 'Duplicate export path'

	printf 'redirect\n' >"$host/srv/mode"
	rm -f -- "$host/srv/redirect-hits"
	expect_status 1 'export refuses HTTP 302 redirect' \
		aegis_forgejo export "$host/exported-redir"
	expect 'redirect refusal reports HTTP 302' output_has 'Refused HTTP 302'
	expect 'export redirect target received zero requests' \
		test ! -e "$host/srv/redirect-hits"

	printf 'paginated\n' >"$host/srv/mode"
	expect_status 0 'export paginates past 50-item page boundary' \
		aegis_forgejo export "$host/exported-pages"
	expect 'paginated export records all 51 packages' test \
		"$(jq 'length' "$host/exported-pages/manifest.json")" -eq 51

	printf 'ok\n' >"$host/srv/mode"
	mkdir -p "$host/outside" "$host/sym-npm" "$host/sym-mid/npm" \
		"$host/sym-leaf/npm/@priv/hello" "$host/sym-man" || exit 1
	ln -s "$host/outside" "$host/sym-out" || exit 1
	expect_status 1 'export refuses symlink output directory itself' \
		aegis_forgejo export "$host/sym-out"
	expect 'symlink output dir writes nothing to target' \
		test -z "$(find "$host/outside" -mindepth 1)"

	ln -s "$host/outside" "$host/sym-npm/npm" || exit 1
	expect_status 1 'export refuses pre-existing symlink type dir' \
		aegis_forgejo export "$host/sym-npm"
	expect 'symlink type dir writes nothing to target' \
		test -z "$(find "$host/outside" -mindepth 1)"

	ln -s "$host/outside" "$host/sym-mid/npm/@priv" || exit 1
	expect_status 1 'export refuses pre-existing symlink intermediate dir' \
		aegis_forgejo export "$host/sym-mid"
	expect 'symlink intermediate dir writes nothing to target' \
		test -z "$(find "$host/outside" -mindepth 1)"

	printf 'keep-victim\n' >"$host/victim.txt"
	ln -s "$host/victim.txt" \
		"$host/sym-leaf/npm/@priv/hello/hello-1.0.0.tgz" || exit 1
	expect_status 1 'export refuses pre-existing symlink destination file' \
		aegis_forgejo export "$host/sym-leaf"
	expect 'symlink leaf refusal leaves victim untouched' test \
		"$(cat "$host/victim.txt")" = keep-victim

	ln -s "$host/victim.txt" "$host/sym-man/manifest.json" || exit 1
	expect_status 1 'export refuses pre-existing symlink manifest.json' \
		aegis_forgejo export "$host/sym-man"
	expect 'symlink manifest refusal leaves victim file untouched' test \
		"$(cat "$host/victim.txt")" = keep-victim

	printf 'empty\n' >"$host/srv/mode"
	expect_status 0 'export handles empty registry cleanly' \
		aegis_forgejo export "$host/exported-empty"
	expect 'empty export writes empty JSON array manifest' test \
		"$(jq 'length' "$host/exported-empty/manifest.json")" -eq 0

	printf 'ok\n' >"$host/srv/mode"
	printf '%s\n' "$api_tok" >"$host/tok-file"
	printf 'line1\nline2\n' >"$host/bad-tok"
	expect_status 1 'export.py rejects non-HTTP base URL' \
		python3 -I "$forgejo_resources/export.py" \
		--token-file "$host/tok-file" file:///etc packages "$host/out-file"
	expect_status 1 'export.py rejects multi-line token' \
		python3 -I "$forgejo_resources/export.py" \
		--token-file "$host/bad-tok" "http://127.0.0.1:$mock_port" \
		packages "$host/out-badtok"
	expect_status 1 'export.py rejects empty token on stdin' \
		python3 -I "$forgejo_resources/export.py" \
		"http://127.0.0.1:$mock_port" packages "$host/out-empty" </dev/null
	expect_status 0 'export.py reads token from --token-file' \
		python3 -I "$forgejo_resources/export.py" \
		--token-file "$host/tok-file" \
		"http://127.0.0.1:$mock_port" packages "$host/exported-tf"
	expect 'export.py --token-file wrote manifest.json' test \
		"$(jq 'length' "$host/exported-tf/manifest.json")" -eq 2
	expect_status 0 'export.py reads token from stdin with --token-file -' \
		python3 -I "$forgejo_resources/export.py" \
		--token-file - \
		"http://127.0.0.1:$mock_port" packages "$host/exported-dash" \
		<"$host/tok-file"
	expect 'export.py --token-file - wrote manifest.json' test \
		"$(jq 'length' "$host/exported-dash/manifest.json")" -eq 2
	stop_mock_server
}

test_export_tool_and_command
finish_tests
