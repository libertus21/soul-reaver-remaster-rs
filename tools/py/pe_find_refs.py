"""Find the data that points at a virtual address or at a string in a PE32+ image.

Usage:
    python -I pe_find_refs.py <module.dll> va <hex-va> [context]
    python -I pe_find_refs.py <module.dll> string <text> [context]

`va` lists every aligned-or-not 8-byte word equal to the address, with
`context` words before and after (default 2). `string` first finds the
NUL-terminated text, then does the same for each place it is stored. This is
how a registry of (key, table pointer) pairs is found from one table: search
for the table's address and read the words around each hit. Read-only;
addresses are given on the command line and never committed
(docs/tools/reverse-engineering.md).
"""
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from pe_va_read import offset, sections  # noqa: E402


def virtual(base, rows, file_offset):
    for virtual_address, _, raw, raw_size in rows:
        if raw <= file_offset < raw + raw_size:
            return base + virtual_address + file_offset - raw
    return None


def hits(image, needle):
    found = []
    at = image.find(needle)
    while at != -1:
        found.append(at)
        at = image.find(needle, at + 1)
    return found


def show_refs(image, base, rows, va, context):
    for hit in hits(image, struct.pack('<Q', va)):
        where = virtual(base, rows, hit)
        print('ref %#x at %#x' % (va, where or 0))
        for k in range(-context, context + 1):
            at = hit + 8 * k
            if 0 <= at and at + 8 <= len(image):
                word = struct.unpack_from('<Q', image, at)[0]
                print('   %+d %#x' % (k, word))


def main(argv):
    if len(argv) not in (4, 5) or argv[2] not in ('va', 'string'):
        print(__doc__)
        return 1
    with open(argv[1], 'rb') as module:
        image = module.read()
    base, rows = sections(image)
    context = int(argv[4]) if len(argv) == 5 else 2
    if argv[2] == 'va':
        targets = [int(argv[3], 16)]
    else:
        targets = [virtual(base, rows, at) for at in hits(image, argv[3].encode('latin1') + b'\0')]
        for target in targets:
            print('string %r at %#x' % (argv[3], target or 0))
    for target in targets:
        if target is not None and offset(base, rows, target) is not None:
            show_refs(image, base, rows, target, context)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
