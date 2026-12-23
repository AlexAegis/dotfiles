#!/usr/bin/env python3
"""Answer each request with its path, host and forwarded protocol."""

import http.server
import sys


class EchoHandler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        text = "{} {} {}\n".format(
            self.path, self.headers["Host"], self.headers["X-Forwarded-Proto"]
        ).encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Length", str(len(text)))
        self.end_headers()
        self.wfile.write(text)

    def log_message(self, *args):
        pass


server = http.server.HTTPServer(("127.0.0.1", int(sys.argv[1])), EchoHandler)
server.serve_forever()
