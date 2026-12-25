"""List the vertex objects of the units: parts whose vertices move or change colour.

Usage (inside tools/py, without -I, because it imports another script):
    python vertex_objects.py <BIGFILE.DAT> [unit ...]

Prints how many units have them and how many there are of each kind of flags. With
units it also prints each object: its flags, its frames by table, how many vertices it
has, and its first vertices (docs/notes/vmo-table.md). Read-only.
"""
import collections
import struct
import sys

from level_params import units

RECORD = 0x3C


def u32(data, at):
    return struct.unpack_from('<I', data, at)[0]


def objects(region):
    """Yield (name, flags, group, frames of each table, vertices, between)."""
    count, first = u32(region, 0x08), u32(region, 0x0C)
    for at in range(first, first + count * RECORD, RECORD):
        flags, group = struct.unpack_from('<Hh', region, at)
        tables, pointers = u32(region, at + 0x1C), u32(region, at + 0x20)
        frames = [struct.unpack_from('<i', region, u32(region, pointers + 4 * table))[0] for table in range(tables)]
        size = '<2h' if flags & 4 else '<5h'
        vertices = [struct.unpack_from(size, region, u32(region, at + 0x2C) + struct.calcsize(size) * vertex)
                    for vertex in range(u32(region, at + 0x28))]
        name = region[u32(region, at + 0x38):][:16].split(b'\0')[0].decode('ascii', 'replace')
        yield name, flags, group, frames, vertices, u32(region, at + 0x30)


def main(argv):
    if len(argv) < 2:
        print(__doc__)
        return 1
    wanted = {name.lower() for name in argv[2:]}
    flags, have, failed = collections.Counter(), 0, 0
    for name, region in units(argv[1]):
        try:
            found = list(objects(region))
        except (struct.error, IndexError, MemoryError):
            failed += 1
            continue
        have += bool(found)
        flags.update(entry[1] for entry in found)
        if name.lower() in wanted:
            for entry in found:
                print('%s %s flags=0x%X group=%d frames=%s vertices=%d between=%d first=%s'
                      % (name, entry[0], entry[1], entry[2], entry[3], len(entry[4]), entry[5], entry[4][:3]))
    print('%d units have %d vertex objects, %d units failed' % (have, sum(flags.values()), failed))
    for value, count in flags.most_common():
        print('flags 0x%X: %d' % (value, count))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
