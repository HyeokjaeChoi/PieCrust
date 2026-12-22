"""Copy a 64-bit Windows exe with another main-thread stack reserve.

usage: python stack.py in.exe out.exe MIB
"""
import struct, sys

data = bytearray(open(sys.argv[1], "rb").read())
# PE header offset, then the 24-byte signature and file header, then SizeOfStackReserve.
field = struct.unpack_from("<I", data, 0x3C)[0] + 24 + 72
print(f"{sys.argv[1]}: stack reserve {struct.unpack_from('<Q', data, field)[0] >> 20} MiB -> {sys.argv[3]} MiB")
struct.pack_into("<Q", data, field, int(sys.argv[3]) << 20)
open(sys.argv[2], "wb").write(data)
