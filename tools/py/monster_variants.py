"""Decode every monster model's attribute record and its variant records.

Usage:
    python -I monster_variants.py <BIGFILE.DAT> [--dump]

Scans every archive entry for an object container whose +0x1C pointer leads to
the monster signature 0xACE00065, then prints the record fields and one line
per variant (docs/notes/monster-params.md section 6). The file keeps the
original 32-bit layout; the runtime widens pointers, so runtime offsets map
back by removing 4 bytes per preceding pointer. `--dump` adds a hex dump of
the record and each variant, which is how the layout was found.
The Rust equivalent is the `variant` lines of `--actor-census`. Read-only.
"""
import struct
import sys

SIGNATURE = 0xACE00065


def containers(path):
    """Yield (entry index, data region) for every entry with a relocation header."""
    with open(path, 'rb') as archive:
        count = struct.unpack('<I', archive.read(4))[0]
        index = archive.read(16 * count)
        for entry in range(count):
            _, length, offset, _ = struct.unpack_from('<III4s', index, 16 * entry)
            archive.seek(offset)
            data = archive.read(length)
            if len(data) < 8:
                continue
            relocations = struct.unpack_from('<I', data, 0)[0]
            if relocations > 30000:
                continue
            base = 4 * ((relocations + 512) & ~511)
            if base + 0x40 <= len(data):
                yield entry, data[base:]


def hexdump(region, start, length):
    for row in range(start, min(start + length, len(region) - 15), 16):
        words = struct.unpack_from('<4I', region, row)
        print('    +%04x %s' % (row - start, ' '.join('%08x' % w for w in words)))


def main(argv):
    if len(argv) not in (2, 3):
        print(__doc__)
        return 1
    dump = len(argv) == 3 and argv[2] == '--dump'
    for entry, region in containers(argv[1]):
        try:
            record = struct.unpack_from('<I', region, 0x1C)[0]
            if record == 0 or struct.unpack_from('<I', region, record)[0] != SIGNATURE:
                continue
            flags = struct.unpack_from('<I', region, record + 0x10)[0]
            default_variant = region[record + 0x16]
            variants = region[record + 0x28]
            array = struct.unpack_from('<I', region, record + 0x30)[0]
        except (struct.error, IndexError):
            continue
        print('entry %d flags=0x%x default_variant=%d variants=%d' % (entry, flags, default_variant, variants))
        if dump:
            hexdump(region, record, 0x40)
        for index in range(variants):
            at = struct.unpack_from('<I', region, array + 4 * index)[0]
            h16 = lambda offset: struct.unpack_from('<h', region, at + offset)[0]
            print('  variant %d scale=%d sense=%d close=%d turn=%d distance_a=%d distance_b=%d '
                  'behaviour=%d,%d spectral=%d collision=%d' % (
                      index, h16(0x14), h16(0x18), h16(0x1A), h16(0x1C), h16(0x30), h16(0x32),
                      region[at + 0x34], region[at + 0x35], region[at + 0x37], region[at + 0x26]))
            if dump:
                hexdump(region, at, 0x50)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
