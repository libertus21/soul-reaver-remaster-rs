"""What the marks of blows on each monster's skin depend on.

Usage:
    python wound_marks.py <BIGFILE.DAT>    (from tools/py)

For every monster model: its flags, the colour that a mark takes the skin to in
each variant (+0x3F of the variant), the health and what it regains, and the
bone that the first vertex of the model belongs to, because the colour of that
vertex tints the whole body (docs/notes/particles.md section 16). Read-only.
"""
import struct
import sys

from monster_variants import SIGNATURE, containers


def first_bone(region):
    """The bone that has vertex 0, or None."""
    model = struct.unpack_from('<I', region, struct.unpack_from('<I', region, 0x0C)[0])[0]
    bones = struct.unpack_from('<i', region, model + 0x18)[0]
    table = struct.unpack_from('<I', region, model + 0x1C)[0]
    for bone in range(bones):
        first, last = struct.unpack_from('<hh', region, table + 24 * bone + 8)
        if first == 0 and last != -1:
            return bone
    return None


def main(argv):
    if len(argv) != 2:
        print(__doc__)
        return 1
    for entry, region in containers(argv[1]):
        try:
            record = struct.unpack_from('<I', region, 0x1C)[0]
            if record == 0 or struct.unpack_from('<I', region, record)[0] != SIGNATURE:
                continue
            flags = struct.unpack_from('<I', region, record + 0x10)[0]
            count = region[record + 0x28]
            array = struct.unpack_from('<I', region, record + 0x30)[0]
            name = struct.unpack_from('<I', region, 0x24)[0]
            name = region[name:name + 8].split(b'\0')[0].decode('ascii', 'replace')
        except (struct.error, IndexError):
            continue
        shown = []
        for index in range(count):
            at = struct.unpack_from('<I', region, array + 4 * index)[0]
            combat = struct.unpack_from('<I', region, at + 8)[0]
            health, regain = (region[combat + 0x1C], struct.unpack_from('<h', region, combat + 4)[0]) if combat else (0, 0)
            shown.append('%s health=%d regain=%d' % (region[at + 0x3F:at + 0x42].hex(' '), health, regain))
        print('%-8s flags=0x%x first=%s | %s' % (name, flags, first_bone(region), ' | '.join(shown)))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
