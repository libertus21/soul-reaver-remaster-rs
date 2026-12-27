"""Print how every monster model moves and attacks.

Usage:
    python monster_attacks.py <BIGFILE.DAT>   (inside tools/py)

For each variant: the turn rates, the raw combat block and its attack list. An
attack is a 32-byte record of the model, printed from +4 as signed bytes
(docs/notes/monster-combat.md section 1), and a strike from far one of 16 bytes
(section 8c). The bones it bleeds from and its hands come first. Walking speeds are not in these
records: the Rust `--actor-census` derives them from the `.SRA` clips.
Read-only.
"""
import struct
import sys

from monster_variants import SIGNATURE, containers

ATTACKS = 0x38
RANGED = 0x3C


def main(argv):
    if len(argv) != 2:
        print(__doc__)
        return 1
    for entry, region in containers(argv[1]):
        word = lambda at: struct.unpack_from('<I', region, at)[0]
        half = lambda at: struct.unpack_from('<h', region, at)[0]
        try:
            record = word(0x1C)
            if record == 0 or word(record) != SIGNATURE:
                continue
        except struct.error:
            continue
        name_at = word(0x24)
        name = region[name_at:name_at + 8].split(b'\0')[0].decode('ascii', 'replace').rstrip('_')
        attacks = word(record + ATTACKS)
        flags = word(record + 0x10)
        print(f'entry {entry} {name} flags=0x{flags:x} bleeds_from={region[record + 0x18]} wounds_at={region[record + 0x22]} '
              f'hands={region[record + 0x23]},{region[record + 0x24]}')
        used, thrown = set(), set()
        for index in range(region[record + 0x28]):
            variant = word(word(record + 0x30) + 4 * index)
            combat = word(variant + 8)
            print(f'  variant {index} turn={half(variant + 0x1C)} walk_turn={half(variant + 0x1E)} '
                  f'run_turn={half(variant + 0x20)}')
            if not combat:
                continue
            listed = struct.unpack_from(f'<{region[combat + 0x1D]}b', region, combat + 0x2C)
            used.update(listed)
            if region[combat + 0x1E] < 0x80 and word(record + RANGED):
                thrown.add(region[combat + 0x1E])
            print(f'    combat={struct.unpack_from("<14h", region, combat)} missile={region[combat + 0x1E]} '
                  f'attacks={listed} chances={struct.unpack_from("<12b", region, combat + 0x20)}')
        for index in sorted(used):
            at = attacks + 32 * index
            print(f'  attack {index} distance={half(at)} height={half(at + 2)} bytes={struct.unpack_from("<28b", region, at + 4)}')
        for index in sorted(thrown):
            at = word(record + RANGED) + 16 * index
            speed, far = struct.unpack_from('<hH', region, at)
            frame, clip, bone, damage, kind, what, _, once, chance, count = struct.unpack_from('<8BbB', region, at + 4)
            print(f'  ranged {index} speed={speed} farthest={far} thrown=({clip}, {frame}) bone={bone} damage={damage} '
                  f'kind={kind} what={what} once={once} chance={chance} chain={list(region[at + 14:at + 14 + count])}')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
