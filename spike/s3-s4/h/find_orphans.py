"""Find every process confined to a given session directory, from outside, without trusting anything the process can change.
sandbox_check(pid, op, PATH filter, path) asks the kernel about the policy attached to the process. A process belongs to the
session if it is sandboxed, may write <ses>/tmp and may not write <root>. Both paths must exist: the kernel resolves them."""
import ctypes, os
L = ctypes.CDLL(None); NO_REPORT = 0x40000000; PATH = 1 | NO_REPORT
def may(pid, op, path): return L.sandbox_check(ctypes.c_int(pid), op.encode(), ctypes.c_int(PATH), 0, 0, 0, 0, 0, ctypes.c_char_p(path.encode())) == 0  # variadic on arm64: arguments after the third live on the stack, so fill x3-x7
def pids():
    b = (ctypes.c_int * 30000)(); n = L.proc_listallpids(b, ctypes.sizeof(b)); return [p for p in b[:n] if p > 0]
def find(ses):
    return [p for p in pids() if p != os.getpid() and L.sandbox_check(ctypes.c_int(p), None, 0) == 1
            and may(p, 'file-write-data', ses + '/tmp') and not may(p, 'file-write-data', os.path.dirname(ses))]
