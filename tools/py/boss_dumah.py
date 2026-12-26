"""Dumah's data: his numbers, clips and spheres, and the marks of the levels where
he fights.

    cd tools/py
    python -B boss_dumah.py <BIGFILE.DAT>

Reads the game files, writes nothing. See docs/notes/dumah.md.
"""
import struct
import sys

from boss_melchiah import word
from boss_zephon import spheres
from level_params import units
from monster_variants import containers

KIND = 0x10202
NAMES = ("notices within", "stamps from", "stamps up to", "patience on the circle", "turn on the circle",
         "drains within", "reach of the errand", "stamp frame", "stamp holds", "between stamps",
         "blow holds", "bone of his light", "bone of his light", "mark of his ghost", "squeeze", "drain", "wait before a stamp")
LEVELS = ("nightb3", "nighta4")


def dumah(path):
    for _, data in containers(path):
        try:
            record = word(data, 0x1C)
            if word(data, record + 0x10) == KIND and data[word(data, 0x24):][:8] == b"roninbss":
                return data, record
        except (struct.error, IndexError):
            continue
    sys.exit("no roninbss in this archive")


def main(path):
    data, record = dumah(path)
    for name, value in zip(NAMES, struct.unpack_from("<17h", data, word(data, record + 4))):
        print(f"{name}: {value}")
    print("clips:", list(struct.unpack_from("<9b", data, word(data, record + 8))))
    for bone, kind, middle, radius in spheres(data):
        print(f"sphere: bone {bone} id {kind} at {middle} radius {radius}")
    for name, unit in units(path):
        if name.lower() in LEVELS:
            count, at = word(unit, 0xE0), word(unit, 0xE4)
            marks = [struct.unpack_from("<3hH", unit, at + 8 * index) for index in range(count)]
            print(f"{name}:", [(hex(mark[3]), mark[:3]) for mark in marks])


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
