"""Zephon's data: his numbers, those of his legs, the egg, the sting and the
faces of his lair that it comes out of.

    cd tools/py
    python -B boss_zephon.py <BIGFILE.DAT>

Reads the game files, writes nothing. See docs/notes/zephon.md.
"""
import struct
import sys

from boss_melchiah import word
from level_params import units
from monster_variants import SIGNATURE, containers

NAMES = ("walboss", "walbosb", "walbose", "walbosc")
STINGS = 0x100
SPHERE = 0x14


def named(path):
    found = {}
    for _, data in containers(path):
        try:
            at = word(data, 0x24)
            name = bytes(data[at:at + 8]).split(b"\0")[0].decode("latin1").rstrip("_").lower()
        except struct.error:
            continue
        if name in NAMES:
            found.setdefault(name, data)
        if len(found) == len(NAMES):
            break
    return found


def spheres(data):
    """The bone, the id (8 takes blows, 9 strikes), the middle and the radius."""
    model = word(data, word(data, 0x0C))
    for bone in range(word(data, model + 0x18)):
        shapes = word(data, word(data, model + 0x1C) + 0x18 * bone + 0x14)
        if shapes:
            for number in range(word(data, shapes + 8)):
                at = word(data, shapes + 12) + SPHERE * number
                yield bone, data[at + 4], struct.unpack_from("<3h", data, at + 8), struct.unpack_from("<h", data, at + 14)[0]


def attacks(data, record, count):
    start = word(data, record + 0x38)
    for number in range(count):
        one = data[start + 0x20 * number:][:0x20]
        distance, = struct.unpack_from("<h", one, 0)
        clips = list(one[0x1B:0x1B + one[0x0E]])
        print(f"  attack {number}: from {distance}, damage {one[7]}, bone {one[8]}, opens {one[0x0A]}:{one[9]}, closes {one[0x0C]}:{one[0x0B]}, clips {clips}")


def main(path):
    for name, data in units(path):
        if name.lower() != "cathy55":
            continue
        room = word(data, 0)
        faces, count, textures = word(data, room + 0x20), word(data, room + 0x14), word(data, room + 0x34)
        points, stings = word(data, room + 0x1C), []
        for face in range(count):
            *corners, _, _, texture = struct.unpack_from("<6H", data, faces + 12 * face)
            if texture != 0xFFFF and struct.unpack_from("<H", data, textures + texture + 10)[0] & STINGS:
                stings += [struct.unpack_from("<3h", data, points + 12 * corner) for corner in corners]
        ends = [(min(axis), max(axis)) for axis in zip(*stings)]
        print(f"cathy55: {len(stings) // 3} faces sting, x y z {ends}")
    models = named(path)
    for name in NAMES:
        data = models[name]
        record = word(data, 0x1C)
        print(name, "spheres", list(spheres(data)))
        if word(data, record) != SIGNATURE:
            damage, = struct.unpack_from("<i", data, record + 8)
            push, frames = struct.unpack_from("<hb", data, record + 0x10)
            print(f"  damage {damage:#x}, push {push} in {frames}, class {data[record + 0x14]}")
            continue
        tune, clips = word(data, record + 4), word(data, record + 8)
        print(f"  kind {word(data, record + 0x10):#x}")
        if name == "walboss":
            print("  egg bone, frames, lives", list(data[tune:tune + 4]))
            print("  numbers", struct.unpack_from("<12h", data, tune + 4))
            print("  attacks: most, least, health", [struct.unpack_from("<3h", data, tune + 0x1C + 6 * at) for at in range(7)])
            print("  clips", struct.unpack_from("<6b", data, clips))
            attacks(data, record, 7)
        else:
            print("  numbers", struct.unpack_from("<8h", data, tune))
            print("  attacks: most, least", [struct.unpack_from("<2h", data, tune + 0x10 + 4 * at) for at in range(2)])
            attacks(data, record, 2)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
