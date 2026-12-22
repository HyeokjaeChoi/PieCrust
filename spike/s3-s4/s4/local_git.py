"""Local upstream: git http-backend behind a required credential. Streams bodies to a file so large packs work."""
from boundary import *
CRED = 'Basic ' + base64.b64encode(b'x-access-token:LOCAL').decode()
def backend(root):
    class U(http.server.BaseHTTPRequestHandler):
        protocol_version = 'HTTP/1.1'; seen = []; last = b''; headers = {}
        def log_message(s, *a): pass
        def h(s):
            U.seen.append((s.command, s.path)); s.close_connection = True
            with tempfile.TemporaryFile() as f:
                if s.command == 'POST':
                    bd = Body(s, MAX_PACK)
                    while d := bd.read(1 << 16): f.write(d)
                n = f.tell(); f.seek(0); U.last = f.read(20000); f.seek(0); U.headers = dict(s.headers)
                if s.headers.get('Authorization') != CRED: s.send_response(401); s.send_header('Content-Length', '0'); s.end_headers(); return
                p, _, q = s.path.partition('?')
                e = dict(PATH=os.environ['PATH'], GIT_PROJECT_ROOT=root, GIT_HTTP_EXPORT_ALL='1', PATH_INFO=p, QUERY_STRING=q, REQUEST_METHOD=s.command, CONTENT_TYPE=s.headers.get('Content-Type', ''), CONTENT_LENGTH=str(n), REMOTE_USER='x', GIT_CONFIG_NOSYSTEM='1', HOME='/nonexistent', GIT_PROTOCOL=s.headers.get('Git-Protocol', ''))
                pr = subprocess.Popen(['git', 'http-backend'], stdin=f, stdout=subprocess.PIPE, env=e); st = 200; hs = []
                while (l := pr.stdout.readline().strip()):
                    k, _, v = l.decode().partition(': ')
                    if k == 'Status': st = int(v[:3])
                    else: hs.append((k, v))
                s.send_response(st); [s.send_header(*x) for x in hs]; s.send_header('Transfer-Encoding', 'chunked'); s.end_headers()
                while d := pr.stdout.read1(65536): s.wfile.write(b'%x\r\n%s\r\n' % (len(d), d))
                s.wfile.write(b'0\r\n\r\n')
        do_GET = do_POST = h
    os.makedirs(root + '/acme', exist_ok=True)
    subprocess.run(['git', 'init', '-q', '--bare', '-b', 'main', root + '/acme/repo.git'], check=True)
    for k, v in (('http.receivepack', 'true'), ('receive.advertisePushOptions', 'true')): subprocess.run(['git', '-C', root + '/acme/repo.git', 'config', k, v], check=True)
    return serve(U), U
