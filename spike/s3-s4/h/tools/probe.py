"""Probes usable inside and outside. Prints OK ... when the thing worked, NO ... when it did not."""
import ctypes, os, socket, struct, sys
L = ctypes.CDLL(None, use_errno=True)
def out(ok, s): print('OK' if ok else 'NO', s); sys.exit(0 if ok else 1)
def tcp(h, p):
    try: socket.create_connection((h, int(p)), 5).close(); out(1, 'connected')
    except OSError as e: out(0, e)
def udp(h, p):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.settimeout(3)
    try:
        s.sendto(b'\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07example\x03com\x00\x00\x01\x00\x01', (h, int(p))); out(1, 'reply %d bytes' % len(s.recv(512)))
    except OSError as e: out(0, e)
def dns(h):
    try: out(1, 'resolved %d' % len(socket.getaddrinfo(h, 443)))
    except OSError as e: out(0, e)
def unix(p):
    s = socket.socket(socket.AF_UNIX)
    try: s.connect(p); out(1, 'connected')
    except OSError as e: out(0, e)
def bind(p):
    s = socket.socket()
    try: s.bind(('127.0.0.1', int(p))); s.listen(1); out(1, 'listening')
    except OSError as e: out(0, e)
def ubind(p):
    s = socket.socket(socket.AF_UNIX)
    try: s.bind(p); s.listen(1); out(1, 'listening')
    except OSError as e: out(0, e)
def env(pid, needle):   # sysctl KERN_PROCARGS2: argv and environment of another process of the same user
    m = (ctypes.c_int * 3)(1, 49, int(pid)); b = ctypes.create_string_buffer(1 << 20); n = ctypes.c_size_t(1 << 20)
    r = L.sysctl(m, 3, b, ctypes.byref(n), None, 0); out(r == 0 and needle.encode() in b.raw[:n.value], os.strerror(ctypes.get_errno()) if r else 'read %d bytes' % n.value)
def pids():   # can it list processes at all?
    b = (ctypes.c_int * 20000)(); n = L.proc_listallpids(b, ctypes.sizeof(b)); out(n > 5, '%d pids' % n)
def pidpath(pid):
    b = ctypes.create_string_buffer(4096); n = L.proc_pidpath(int(pid), b, 4096); out(n > 0, os.strerror(ctypes.get_errno()) if n <= 0 else 'path read')
def mach(*names):
    bp = ctypes.c_uint.in_dll(L, 'bootstrap_port'); r = []
    for n in names:
        p = ctypes.c_uint(); r.append((n, L.bootstrap_look_up(bp, n.encode(), ctypes.byref(p))))
    out(any(k == 0 for _, k in r), ' '.join('%s=%s' % (n, 'found' if k == 0 else k) for n, k in r))
def ae(bundle):  # may this process send Apple Events to the app? never prompts
    A = ctypes.CDLL('/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices')
    class D(ctypes.Structure): _pack_ = 2; _fields_ = [('t', ctypes.c_uint32), ('h', ctypes.c_void_p)]
    d = D(); b = bundle.encode(); A.AECreateDesc(struct.unpack('>I', b'bund')[0], b, len(b), ctypes.byref(d)); w = struct.unpack('>I', b'****')[0]
    A.AEDeterminePermissionToAutomateTarget.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_bool]
    r = A.AEDeterminePermissionToAutomateTarget(ctypes.byref(d), w, w, False)
    out(r in (0, -1744), '%d (0 allowed, -1744 user would be asked, -1743 refused, -600 cannot see the app)' % r)
globals()[sys.argv[1]](*sys.argv[2:])
