"""Rahab's data: his numbers, clips, attack, shot and spheres, and the marks of
his lair that Raziel can stand on.

    cd tools/py
    python -B boss_rahab.py <BIGFILE.DAT>

Reads the game files, writes nothing. See docs/notes/rahab.md.
"""
import struct
import sys

from boss_melchiah import word
from boss_zephon import spheres
from level_params import units
from monster_variants import containers

KIND = 0x10082
NAMES = ("aimed", "speed at first", "speed once he swims", "fastest", "gain", "mark within",
         "lets it stand", "aims before a shot", "not used")
PERCH = 0x1000


def rahab(path):
    for _, data in containers(path):
        try:
            record = word(data, 0x1C)
            if word(data, record + 0x10) == KIND and data[word(data, 0x24):][:8] == b"alukabss":
                return data, record
        except (struct.error, IndexError):
            continue
    sys.exit("no alukabss in this archive")


def main(path):
    data, record = rahab(path)
    for name, value in zip(NAMES, struct.unpack_from("<9h", data, word(data, record + 4))):
        print(f"{name}: {value}")
    print("clips:", list(struct.unpack_from("<4b", data, word(data, record + 8))))
    shot = word(data, record + 0x3C)
    speed, _, frame = struct.unpack_from("<3h", data, shot)
    print(f"shot: speed {speed} frame {frame} bone {data[shot + 6]} row {data[shot + 9]} clip {data[shot + 14]}")
    for bone, kind, middle, radius in spheres(data):
        print(f"sphere: bone {bone} id {kind} at {middle} radius {radius}")
    for name, unit in units(path):
        if name.lower() == "aluka6":
            count, at = word(unit, 0xE0), word(unit, 0xE4)
            marks = [struct.unpack_from("<3hH", unit, at + 8 * index) for index in range(count)]
            print("marks:", [mark[:3] for mark in marks if mark[3] & PERCH])


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
