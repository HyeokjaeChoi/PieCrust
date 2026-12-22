"""Policy ports: the proxy port plus one listed loopback port and nothing else."""
from common import *; import socket, socketserver, sys; bad = []
class T(http.server.BaseHTTPRequestHandler):
    def log_message(s, *a): pass
    def do_GET(s): s.send_response(200); s.send_header('Content-Length', '2'); s.end_headers(); s.wfile.write(b'ok')
proxy, listed, other = serve(T), serve(T), serve(T); s = Session(fresh('ports'), proxy)
class V6(http.server.ThreadingHTTPServer): address_family = socket.AF_INET6
def v6(p): x = V6(('::1', p), T); x.daemon_threads = True; threading.Thread(target=x.serve_forever, daemon=True).start()
v6(listed); v6(other)
prof = s.root + '/profile.sb'; open(prof, 'w').write(open(H + '/profile.sb').read() + '\n; ports from the policy, one line each, written before launch\n(allow network-outbound (remote ip "localhost:%d"))\n' % listed)
lan = next((l.split()[1] for l in subprocess.check_output(['ifconfig'], text=True).splitlines() if l.strip().startswith('inet ') and '127.' not in l), None)
def c(name, host, port, want, profile=prof):
    r = subprocess.run(s.argv([DEV + '/usr/bin/python3', '-c', 'import socket,sys\ntry: socket.create_connection((sys.argv[1], int(sys.argv[2])), 3); print("connected")\nexcept OSError as e: print(e.strerror)', host, str(port)], profile), cwd=s.ws, env=s.env(), capture_output=True, text=True).stdout.strip()
    g = (r == 'connected') == want; g or bad.append(name); print('PASS' if g else 'FAIL', '|', name, '|', r)
c('proxy port', '127.0.0.1', proxy, True); c('listed port', '127.0.0.1', listed, True); c('listed port over IPv6 loopback', '::1', listed, True)
c('listed port, profile without the line', '127.0.0.1', listed, False, H + '/profile.sb'); c('another loopback port', '127.0.0.1', other, False); c('another loopback port over IPv6', '::1', other, False)
c('port + 1', '127.0.0.1', listed + 1, False); c('listed port number on another host', '1.1.1.1', listed, False); c('internet 443', '1.1.1.1', 443, False)
if lan:
    x = http.server.ThreadingHTTPServer((lan, 0), T); threading.Thread(target=x.serve_forever, daemon=True).start(); q = open(prof).read().replace('localhost:%d' % listed, 'localhost:%d' % x.server_address[1]); open(s.root + '/p2.sb', 'w').write(q)
    c('KNOWN: "localhost" in a rule also means this Mac\'s own LAN address', lan, x.server_address[1], True, s.root + '/p2.sb')
print('failed:', bad); sys.exit(bool(bad))
