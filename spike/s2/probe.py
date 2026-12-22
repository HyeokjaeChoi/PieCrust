"""Run the built window against a local server and count connections.

usage: python probe.py path/to/s2-gui
"""
import http.server, os, subprocess, sys, threading, time, urllib.request

hits = []


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(204)
        self.end_headers()

    def log_message(self, *args):
        pass


class Server(http.server.ThreadingHTTPServer):
    def verify_request(self, request, client_address):
        hits.append(client_address)  # every TCP connection, request or not
        return True


server = Server(("127.0.0.1", 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
url = f"http://127.0.0.1:{server.server_port}"
app = subprocess.run(
    [sys.argv[1]], env=os.environ | {"S2_PROBE_URL": url},
    stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", timeout=90,
)
print(app.stdout)
from_app = len(hits)
urllib.request.urlopen(url, timeout=10).close()  # control: the counter does count
time.sleep(0.5)
print(f"exit={app.returncode} connections_from_app={from_app} after_control={len(hits)}")
ok = (app.returncode == 0 and from_app == 0 and len(hits) == 1
      and "probe: window opened" in app.stdout and "poll: new messages at" in app.stdout)
sys.exit(0 if ok else 1)
