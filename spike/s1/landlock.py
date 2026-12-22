"""landlock.py WORKSPACE TCP_PORT -- cmd...: confine this process with Landlock, then exec cmd."""
import ctypes, os, sys

libc = ctypes.CDLL(None, use_errno=True)


class Ruleset(ctypes.Structure):
    _fields_ = [("fs", ctypes.c_uint64), ("net", ctypes.c_uint64)]


class PathBeneath(ctypes.Structure):
    _pack_ = 1
    _layout_ = "ms"
    _fields_ = [("access", ctypes.c_uint64), ("fd", ctypes.c_int32)]


class NetPort(ctypes.Structure):
    _fields_ = [("access", ctypes.c_uint64), ("port", ctypes.c_uint64)]


def sc(*args):
    r = libc.syscall(*args)
    if r < 0:
        sys.exit(f"landlock syscall {args[0]} errno={ctypes.get_errno()}")
    return r


ws, port, cmd = sys.argv[1], int(sys.argv[2]), sys.argv[4:]
abi = sc(444, None, 0, 1)
if abi < 4:
    sys.exit(f"landlock abi {abi} has no TCP rules")
FS_ALL = (1 << (16 if abi >= 5 else 15)) - 1
FS_RX = 1 | 4 | 8  # execute, read file, read dir
attr = Ruleset(FS_ALL, 3)  # net: bind + connect TCP
rs = sc(444, ctypes.byref(attr), ctypes.sizeof(attr), 0)
src = os.path.dirname(os.path.abspath(__file__))
for path, access in [("/usr", FS_RX), ("/etc", FS_RX), (src, FS_RX), ("/proc", FS_RX), (ws, FS_ALL), ("/dev/null", 2 | 4)]:
    rule = PathBeneath(access, os.open(path, os.O_PATH))
    sc(445, rs, 1, ctypes.byref(rule), 0)
rule = NetPort(2, port)
sc(445, rs, 2, ctypes.byref(rule), 0)
libc.prctl(38, 1, 0, 0, 0)  # PR_SET_NO_NEW_PRIVS
sc(446, rs, 0)
os.execv(cmd[0], cmd)
