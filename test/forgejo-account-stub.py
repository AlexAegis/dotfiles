#!/usr/bin/env python3
"""Forgejo API whose accounts, teams and tokens are in a JSON file."""

import http.server
import json
import pathlib
import re
import sys
import urllib.parse

folder = pathlib.Path(sys.argv[1])
state_file = folder / "state.json"
largest_page = 50


def read_json(path, default):
    return json.loads(path.read_text()) if path.exists() else default


class Api(http.server.BaseHTTPRequestHandler):
    def log_message(self, format, *args):
        pass

    def answer(self, code, body):
        raw = b"" if body is None else json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def handle_call(self):
        url = urllib.parse.urlsplit(self.path)
        size = int(self.headers.get("Content-Length") or 0)
        body = json.loads(self.rfile.read(size)) if size else None
        call = f"{self.command} {url.path}"
        with open(folder / "requests", "a", encoding="utf-8") as log:
            log.write(f"{call}\n")
        state = read_json(state_file, {})
        fault = read_json(folder / "faults.json", {}).get(call)
        if fault == "close":
            self.close_connection = True
        elif fault:
            self.answer(fault, {"message": "fault"})
        elif url.path == "/api/healthz":
            self.answer(200, {})
        elif self.headers.get("Authorization") not in state["logins"]:
            self.answer(401, {"message": "unauthorized"})
        else:
            limit = urllib.parse.parse_qs(url.query).get("limit")
            code, content = self.route(state, call, body, limit)
            state_file.write_text(json.dumps(state))
            self.answer(code, content)

    do_GET = do_POST = do_PUT = handle_call

    def route(self, state, call, body, limit):
        if call == "GET /user":
            return 200, {"login": "octo"}
        if call == "GET /api/v1/user":
            return 200, state["users"]["forge-admin"]
        if match := re.fullmatch(r"GET /api/v1/users/([^/]+)", call):
            return self.found(state["users"].get(match[1]))
        if match := re.fullmatch(r"GET /api/v1/users/([^/]+)/tokens", call):
            tokens = [t for t in state["tokens"] if t["user"] == match[1]]
            newest_first = [
                {
                    "name": t["name"],
                    "scopes": t["scopes"],
                    "token_last_eight": t["token"][-8:],
                }
                for t in reversed(tokens)
            ]
            page_size = min(int(limit[0]), largest_page) if limit else None
            return 200, newest_first[:page_size]
        if match := re.fullmatch(r"GET /api/v1/orgs/([^/]+)", call):
            return self.found(state["orgs"].get(match[1]))
        if match := re.fullmatch(r"(GET|POST) /api/v1/orgs/packages/teams", call):
            if match[1] == "GET":
                return 200, state["teams"]
            if any(team["name"] == body["name"] for team in state["teams"]):
                return 422, {"message": "team exists"}
            team = {**body, "id": 40 + len(state["teams"]), "members": []}
            state["teams"].append(team)
            return 201, team
        if match := re.fullmatch(
            r"(GET|PUT) /api/v1/teams/(\d+)/members/([^/]+)", call
        ):
            [team] = [t for t in state["teams"] if t["id"] == int(match[2])]
            if match[1] == "PUT":
                team["members"].append(match[3])
                return 204, None
            if match[3] in team["members"]:
                return 200, state["users"][match[3]]
        return 404, {"message": "not found"}

    @staticmethod
    def found(entry):
        return (404, {"message": "not found"}) if entry is None else (200, entry)


server = http.server.HTTPServer(("127.0.0.1", 0), Api)
print(server.server_port, flush=True)
sys.stdout.close()
server.serve_forever()
