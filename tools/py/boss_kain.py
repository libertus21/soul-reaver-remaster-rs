"""Kain's data: the marks of his two levels, his numbers, clips, attacks and lights.

    cd tools/py
    python -B boss_kain.py <BIGFILE.DAT>

Reads the game files, writes nothing. See docs/notes/kain.md.
"""
import struct
import sys

from boss_melchiah import marks, word
from level_params import units
from monster_variants import SIGNATURE, containers

ATTACKS = 5
BOLTS = (3, 0x28)


def named(path):
    """The containers of his model and of the shared effects, by name."""
    found = {}
    for _, data in containers(path):
        try:
            at = word(data, 0x24)
            name = bytes(data[at:at + 8]).split(b"\0")[0].decode("latin1").rstrip("_").lower()
        except struct.error:
            continue
        if name in ("kain", "particle"):
            found.setdefault(name, data)
        if len(found) == 2:
            break
    return found


def main(path):
    for name, data in units(path):
        if name.lower() in ("pillars1", "chrono1"):
            for place, number in marks(data):
                print(f"{name} mark {number & 0xFFF:3} {place}")
    models = named(path)
    data, common = models["kain"], models["particle"]
    record = word(data, 0x1C)
    assert word(data, record) == SIGNATURE
    tune, clips = word(data, record + 4), word(data, record + 8)
    print(f"kind {word(data, record + 0x10):#x}, hand bone {data[record + 0x24]}")
    print("numbers", struct.unpack_from("<9h", data, tune))
    print("charges", struct.unpack_from("<6h", data, tune + 0x12))
    print("clips", struct.unpack_from("<10b", data, clips))
    attacks = word(data, record + 0x38)
    for number in range(ATTACKS):
        one = data[attacks + 0x20 * number:][:0x20]
        print(f"attack {number}: damage {one[7]}, bone {one[8]}, after {one[9]}, clips {list(one[0x1B:0x1B + one[0x0E]])}")
    table, size = BOLTS
    bolts = word(common, word(common, 0x1C) + 4 * table)
    for number in range(4):
        kind, entry = data[word(data, 0x38) + 4 * number:][:2]
        bolt = common[bolts + size * entry:][:size]
        halves = struct.unpack_from("<2h", bolt, 0x18)
        print(f"light {number}: effect {kind}, entry {entry}, half widths {halves}, colours {tuple(bolt[0x24:0x27])} {tuple(bolt[0x20:0x23])}")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
