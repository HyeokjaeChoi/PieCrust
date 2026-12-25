# PYTHONPATH=<this dir>: TCP listen()/accept() served by connections dialed to the proxy.
# The listening fd is swapped for one end of a socketpair, so select/kqueue (socketserver, asyncio) see "readable".
import collections, errno, os, random, secrets, socket, threading
from urllib.parse import unquote, urlsplit


def _install(at, token):
    owner, bound, live = secrets.token_hex(16), {}, {}
    real = {n: getattr(socket.socket, n) for n in ("bind", "accept", "listen", "getsockname", "_real_close")}

    def dial(port):
        conn = socket.socket()
        conn.connect(("127.0.0.1", at))
        conn.sendall(f"GET /serve/{port} HTTP/1.1\r\nHost: 127.0.0.1:{at}\r\nx-api-key: {token}\r\n"
                     f"x-piecrust-owner: {owner}\r\nConnection: Upgrade\r\nUpgrade: piecrust-serve\r\n\r\n".encode())
        return conn

    def head(conn):  # one response head and not a byte more
        data = b""
        while not data.endswith(b"\r\n\r\n"):
            byte = conn.recv(1)
            if not byte:
                return 0
            data += byte
        return int(data[9:12])

    def waiter(state, conn):
        while conn is not None:
            try:
                if head(conn) != 101:  # ponytail: a lost proxy is not retried
                    return
                state["ready"].append(conn)
                state["bell"].send(b"x")
                state["waiting"].discard(conn)
                conn = None if state["closed"] else dial(state["port"])
                if conn is not None:
                    state["waiting"].add(conn)
                    if head(conn) != 100:
                        return
            except OSError:
                return

    def bind(sock, address):
        if sock.family not in (socket.AF_INET, socket.AF_INET6) or sock.type != socket.SOCK_STREAM:
            return real["bind"](sock, address)
        bound[sock.fileno()] = (address[0], address[1] or random.randrange(49152, 65536)) + ((0, 0) if sock.family == socket.AF_INET6 else ())

    def listen(sock, *backlog):
        fd = sock.fileno()
        if fd not in bound:
            return real["listen"](sock, *backlog)
        if fd in live:
            return
        port = bound[fd][1]
        state = {"port": port, "ready": collections.deque(), "waiting": set(), "closed": False}
        first = dial(port)
        status = head(first)
        if status != 100:
            first.close()
            raise OSError(errno.EADDRINUSE if status == 409 else errno.EACCES, os.strerror(errno.EADDRINUSE if status == 409 else errno.EACCES))
        bell, ear = socket.socketpair()
        os.dup2(ear.fileno(), fd)
        ear.close()
        sock.settimeout(sock.gettimeout())  # carry the blocking mode over to the new fd
        state["bell"] = bell
        live[fd] = state
        for i in range(4):
            conn = first if i == 0 else dial(port)
            if i and head(conn) != 100:
                break
            state["waiting"].add(conn)
            threading.Thread(target=waiter, args=(state, conn), daemon=True).start()

    def accept(sock):
        state = live.get(sock.fileno())
        if state is None:
            return real["accept"](sock)
        sock.recv(1)  # honours the socket's timeout and non-blocking mode
        return state["ready"].popleft(), ("127.0.0.1", 0)

    def getsockname(sock):
        return bound.get(sock.fileno()) or real["getsockname"](sock)

    def close(sock, *args):
        fd = sock.fileno()
        bound.pop(fd, None)
        state = live.pop(fd, None)
        if state:
            state["closed"] = True
            for conn in list(state["waiting"]):
                try:
                    conn.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass
                conn.close()
        real["_real_close"](sock, *args)

    socket.socket.bind, socket.socket.listen, socket.socket.accept = bind, listen, accept
    socket.socket.getsockname, socket.socket._real_close = getsockname, close


_proxy = urlsplit(os.environ.get("HTTPS_PROXY") or os.environ.get("https_proxy") or "")
if _proxy.hostname == "127.0.0.1" and _proxy.password:
    _install(_proxy.port, unquote(_proxy.password))
