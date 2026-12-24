#!/usr/bin/env python3
"""npm registry that records its requests and uploads in a folder."""

import base64
import hashlib
import http.server
import json
import pathlib
import sys
import urllib.parse

folder = pathlib.Path(sys.argv[1])
token = pathlib.Path(sys.argv[2]).read_text(encoding="ascii").strip()
root = "/api/packages/packages/npm/"
packages = {}


def add_line(name, line):
    with open(folder / name, "a", encoding="utf-8") as log:
        log.write(f"{line}\n")


def mode():
    try:
        return (folder / "mode").read_text(encoding="ascii").strip()
    except FileNotFoundError:
        return "ok"


class Registry(http.server.BaseHTTPRequestHandler):
    def log_message(self, format, *args):
        pass

    def answer(self, code, body):
        raw = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def is_refused(self):
        path = urllib.parse.unquote(self.path)
        add_line("requests", f"{self.command} {path}")
        if self.headers.get("Authorization") != f"Bearer {token}":
            self.answer(401, {"error": "no token"})
        elif not path.startswith(root):
            self.answer(404, {"error": "no such registry"})
        elif mode() == "redirect":
            self.send_response(302)
            self.send_header("Location", self.path)
            self.end_headers()
        else:
            self.package = path.removeprefix(root)
            return False
        return True

    def do_GET(self):
        if self.is_refused():
            return
        if self.package not in packages:
            self.answer(404, {"error": "no such package"})
            return
        self.answer(200, packages[self.package])

    def do_PUT(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.is_refused():
            return
        if mode() == "drop":
            self.close_connection = True
            return
        if mode() == "echo":
            self.answer(403, {"error": self.headers["Authorization"]})
            return
        known = packages.setdefault(
            self.package, {"name": self.package, "versions": {}, "dist-tags": {}}
        )
        [(version, manifest)] = body["versions"].items()
        if version in known["versions"]:
            self.answer(409, {"error": "version exists"})
            return
        [attachment] = body["_attachments"].values()
        archive = base64.b64decode(attachment["data"])
        if mode() == "swap":
            archive += b"\0"
        digest = base64.b64encode(hashlib.sha512(archive).digest()).decode()
        manifest["dist"]["integrity"] = f"sha512-{digest}"
        known["versions"][version] = manifest
        known["dist-tags"].update(body["dist-tags"])
        file_name = f"{self.package.split('/')[1]}-{version}.tgz"
        (folder / file_name).write_bytes(archive)
        [dist_tag] = body["dist-tags"]
        add_line("uploads", f"{self.package} {version} {dist_tag}")
        self.answer(201, {})


server = http.server.ThreadingHTTPServer(
    ("127.0.0.1", int(sys.argv[3])), Registry
)
print(server.server_port, flush=True)
sys.stdout.close()
server.serve_forever()
