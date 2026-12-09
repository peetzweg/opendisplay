#!/usr/bin/env python3
"""Static server for this directory, 127.0.0.1 only.

    python3 -I serve.py --port P
"""
import argparse
import functools
import http.server
import os


class Handler(http.server.SimpleHTTPRequestHandler):
    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def log_message(self, fmt, *args):
        pass


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--port", type=int, required=True)
    a = p.parse_args()
    here = os.path.dirname(os.path.abspath(__file__))
    h = functools.partial(Handler, directory=here)
    with http.server.ThreadingHTTPServer(("127.0.0.1", a.port), h) as s:
        print(f"[serve] http://127.0.0.1:{a.port}/ -> {here}", flush=True)
        s.serve_forever()


if __name__ == "__main__":
    main()
