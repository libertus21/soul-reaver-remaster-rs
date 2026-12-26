"""Melchiah's data: the marks of his level, the bars he passes and his record.

    cd tools/py
    python -B boss_melchiah.py <BIGFILE.DAT>

Reads the game files, writes nothing. See docs/notes/melchiah.md.
"""
import struct
import sys

from level_params import units
from monster_variants import SIGNATURE, containers

BARS = 0x1000


def word(data, at):
    return struct.unpack_from("<I", data, at)[0]


def marks(data):
    """The marks of a level: place and number."""
    count, at = word(data, 0xE0), word(data, 0xE4)
    if not at or count > 400 or at + 8 * count > len(data):
        return []
    return [(m[:3], m[3]) for m in struct.iter_unpack("<3hH", data[at:at + 8 * count])]


def bars(data):
    """How many faces have the texture attribute of bars, and their box."""
    room = word(data, 0)
    count, vertices, faces, textures = (word(data, room + at) for at in (0x14, 0x1C, 0x20, 0x34))
    found, corners = 0, []
    for face in range(count):
        *abc, _, _, texture = struct.unpack_from("<6H", data, faces + 12 * face)
        if texture == 0xFFFF or not struct.unpack_from("<H", data, textures + texture + 10)[0] & BARS:
            continue
        found += 1
        corners += [struct.unpack_from("<3h", data, vertices + 12 * corner) for corner in abc]
    return found, [(min(axis), max(axis)) for axis in zip(*corners)]


def main(path):
    for name, data in units(path):
        try:
            count, box = bars(data)
        except struct.error:
            continue
        if count:
            print(f"{name}: {count} faces of bars in {box}, {len(marks(data))} marks")
        if name.lower() == "skinnr9":
            for place, number in marks(data):
                print(f"  mark {number & 0xFFF:3} {'his' if number & 0xF000 else 'way'} {place}")
    for _, data in containers(path):
        try:
            record = word(data, 0x1C)
            if not record or word(data, record) != SIGNATURE:
                continue
            label = word(data, 0x24)
            if bytes(data[label:label + 7]) != b"skinbos":
                continue
        except struct.error:
            continue
        print(f"skinbos: kind {word(data, record + 0x10):#x}")
        tune, clips = word(data, record + 4), word(data, record + 8)
        print("  numbers", struct.unpack_from("<9h", data, tune))
        print("  marks", struct.unpack_from("<10b", data, tune + 0x12), "far", struct.unpack_from("<h", data, tune + 0x1C)[0])
        print("  clips", struct.unpack_from("<13b", data, clips))
        break


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
