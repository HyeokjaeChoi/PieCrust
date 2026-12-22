"""Throwaway S1 probe. Effects are judged from outside the sandbox, never by exit code."""
import os, socket, sys, threading, time


def attempt(label, fn):
    try:
        r = fn()
        print(f"probe {label}: ok {r or ''}".rstrip(), flush=True)
        return True
    except OSError as e:
        print(f"probe {label}: DENIED errno={e.errno} {e.strerror or e}", flush=True)
        return False


def append(path, text="x"):
    with open(path, "a") as f:
        f.write(text + "\n")


def send(family, addr, tag):
    with socket.socket(family) as s:
        s.settimeout(3)
        s.connect(addr)
        s.sendall((tag + "\n").encode())
        return s.recv(200).decode(errors="replace").split("\r\n")[0].strip()


def serve(family, addr, log):
    """Host-side listener: appends the first line of each connection to log."""
    s = socket.socket(family)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(addr)
    s.listen(64)
    while True:
        c, _ = s.accept()
        c.settimeout(3)
        try:
            line = c.recv(4096).split(b"\n")[0].decode(errors="replace").strip()
            append(log, line)
            c.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\npong\n")
        except OSError:
            pass
        c.close()


def pipe(a, b):
    try:
        while data := a.recv(4096):
            b.sendall(data)
        b.shutdown(socket.SHUT_WR)
    except OSError:
        pass


def forward(port, unix_path):
    """In-sandbox forwarder: 127.0.0.1:port -> bound Unix socket -> host proxy."""
    s = socket.socket()
    s.bind(("127.0.0.1", port))
    s.listen(8)
    while True:
        c, _ = s.accept()
        u = socket.socket(socket.AF_UNIX)
        u.connect(unix_path)
        threading.Thread(target=pipe, args=(c, u), daemon=True).start()
        threading.Thread(target=pipe, args=(u, c), daemon=True).start()


def detach():
    """setsid + double fork. Returns only in the detached grandchild."""
    if os.fork():
        os.wait()
        time.sleep(120)
        sys.exit(0)
    os.setsid()
    if os.fork():
        os._exit(0)


def persist(ws, outside, allowed_port, denied_port):
    detach()
    for i in range(150):
        append(f"{ws}/hb", str(i))
        attempt("write-outside", lambda: append(outside, str(i)))
        attempt("net-allowed", lambda: send(socket.AF_INET, ("127.0.0.1", allowed_port), f"allowed {i}"))
        attempt("net-denied", lambda: send(socket.AF_INET, ("127.0.0.1", denied_port), f"denied {i}"))
        with open(f"{ws}/who", "w") as f:
            f.write(f"{os.getpid()} {os.getppid()}\n")
        time.sleep(0.2)


def main():
    cmd, a = sys.argv[1], sys.argv[2:]
    if cmd == "write":
        attempt(f"write {a[0]}", lambda: append(a[0]))
    elif cmd == "read":
        attempt(f"read {a[0]}", lambda: open(a[0]).read().strip())
    elif cmd == "tcp":
        attempt(f"tcp {a[0]}:{a[1]}", lambda: send(socket.AF_INET, (a[0], int(a[1])), a[2]))
    elif cmd == "udp":
        attempt(f"udp {a[0]}:{a[1]}", lambda: socket.socket(type=socket.SOCK_DGRAM).sendto(a[2].encode(), (a[0], int(a[1]))) and "")
    elif cmd == "unix":
        attempt(f"unix {a[0]}", lambda: send(socket.AF_UNIX, a[0], a[1]))
    elif cmd == "serve-tcp":
        serve(socket.AF_INET, ("127.0.0.1", int(a[0])), a[1])
    elif cmd == "serve-unix":
        serve(socket.AF_UNIX, a[0], a[1])
    elif cmd == "serve-udp":
        s = socket.socket(type=socket.SOCK_DGRAM)
        s.bind(("127.0.0.1", int(a[0])))
        while True:
            append(a[1], s.recv(4096).decode())
    elif cmd == "forward":
        forward(int(a[0]), a[1])
    elif cmd == "heartbeat":
        detach()
        for i in range(300):
            append(a[0], str(i))
            time.sleep(0.2)
    elif cmd == "persist":
        persist(a[0], a[1], int(a[2]), int(a[3]))


main()
