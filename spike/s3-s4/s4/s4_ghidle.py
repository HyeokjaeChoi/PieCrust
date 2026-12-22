"""S4: if the proxy opened the upload to GitHub first and then waited for the person, how long would GitHub wait? Sends commands for the spike ref but no pack, so nothing can be created."""
from boundary import *; cred = github_cred()
c = ssl.create_default_context().wrap_socket(socket.create_connection(('github.com', 443)), server_hostname='github.com'); n = '1' * 40
body = pkt(('%s %s refs/heads/spike/s4-push-target\0 report-status side-band-64k agent=git/2.54.0' % (Z, n)).encode()) + b'0000'
c.sendall(('POST /HyeokjaeChoi/PieCrust.git/git-receive-pack HTTP/1.1\r\nHost: github.com\r\nUser-Agent: git/2.54.0\r\nContent-Type: application/x-git-receive-pack-request\r\nAuthorization: %s\r\nContent-Length: 100000\r\n\r\n' % cred()).encode() + body)
t = time.time(); c.settimeout(1500)
try: d = c.recv(4096); print('GitHub after %.0f s:' % (time.time() - t), d[:200] or 'closed the connection')
except OSError as e: print('after %.0f s:' % (time.time() - t), repr(e))
