"""Linux probes, usable inside and outside. OK and exit 0 when the thing worked, NO and exit 1 when it did not."""
import ctypes, os, socket, sys, fcntl
L = ctypes.CDLL(None, use_errno=True); err = lambda: os.strerror(ctypes.get_errno())
def out(ok, s): print('OK' if ok else 'NO', s); sys.exit(0 if ok else 1)
def go(f, msg):
    try: f(); out(1, msg)
    except OSError as e: out(0, e)
def tcp(h, p): go(lambda: socket.create_connection((h, int(p)), 4).close(), 'connected')
def udp(h, p):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.settimeout(3)
    def f(): s.sendto(b'\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07example\x03com\x00\x00\x01\x00\x01', (h, int(p))); s.recv(512)
    go(f, 'reply')
def dns(h): go(lambda: socket.getaddrinfo(h, 443), 'resolved')
def unix(p): go(lambda: socket.socket(socket.AF_UNIX).connect('\0' + p[1:] if p[0] == '@' else p), 'connected')
def vsock(): go(lambda: socket.socket(40, socket.SOCK_STREAM), 'AF_VSOCK socket created')
def bind(p):
    def f(): s = socket.socket(); s.bind(('127.0.0.1', int(p))); s.listen(1)
    go(f, 'listening')
def key(desc):   # a key in the session keyring this process inherited
    k = L.syscall(250, 10, -3, b'user', desc.encode(), 0)
    if k < 0: out(0, err())
    b = ctypes.create_string_buffer(100); n = L.syscall(250, 11, k, b, 100); out(n > 0, 'read a %d byte key' % n if n > 0 else err())
def uring(): b = ctypes.create_string_buffer(120); r = L.syscall(425, 4, b); out(r >= 0, 'ring created' if r >= 0 else err())
def userns(): r = L.unshare(0x10000000); out(r == 0, 'nested user namespace' if r == 0 else err())
def env(needle):  # any visible process whose environment holds the needle
    for p in filter(str.isdigit, os.listdir('/proc')):
        try:
            if int(p) != os.getpid() and needle.encode() in open('/proc/%s/environ' % p, 'rb').read(): out(1, 'found in a process')
        except OSError: pass
    out(0, 'not found in %d visible processes' % len([p for p in os.listdir('/proc') if p.isdigit()]))
def tty(): go(lambda: os.close(os.open('/dev/tty', os.O_RDWR)), 'opened')
def mount(): r = L.mount(b'none', b'/tmp', b'tmpfs', 0, None); out(r == 0, 'mounted' if r == 0 else err())
globals()[sys.argv[1]](*sys.argv[2:])
