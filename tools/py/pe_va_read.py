"""Print 8-byte words of a PE32+ image (the game module) at a virtual address.

Usage:
    python -I pe_va_read.py <module.dll> <hex-va> [count]

Maps the address through the section table and prints `va word` lines. Used
to read pointer tables a decompiler shows as a single symbol (for example a
table of (entry, process) function pairs). Read-only. The Rust equivalent is
`--pe-read`. Addresses are given on the command line and never committed.
"""
import struct
import sys


def sections(image):
    pe = struct.unpack_from('<I', image, 0x3C)[0]
    if image[pe:pe + 4] != b'PE\0\0':
        raise ValueError('not a PE image')
    count = struct.unpack_from('<H', image, pe + 6)[0]
    optional = struct.unpack_from('<H', image, pe + 20)[0]
    base = struct.unpack_from('<Q', image, pe + 24 + 24)[0]
    table = pe + 24 + optional
    rows = []
    for index in range(count):
        _, virtual_size, virtual_address, raw_size, raw = struct.unpack_from('<8sIIII', image, table + 40 * index)
        rows.append((virtual_address, virtual_size, raw, raw_size))
    return base, rows


def offset(base, rows, va):
    relative = va - base
    for virtual_address, virtual_size, raw, raw_size in rows:
        inside = relative - virtual_address
        if 0 <= inside < max(virtual_size, raw_size) and inside < raw_size:
            return raw + inside
    return None


def main(argv):
    if len(argv) not in (3, 4):
        print(__doc__)
        return 1
    with open(argv[1], 'rb') as module:
        image = module.read()
    base, rows = sections(image)
    va = int(argv[2], 16)
    count = int(argv[3]) if len(argv) == 4 else 16
    for index in range(count):
        at = va + 8 * index
        where = offset(base, rows, at)
        if where is None or where + 8 > len(image):
            print('%#x unmapped' % at)
        else:
            print('%#x %#x' % (at, struct.unpack_from('<Q', image, where)[0]))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
