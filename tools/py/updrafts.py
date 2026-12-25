#!/usr/bin/env python3
"""The columns of rising air (`updraft`): the records of the model, and where the
levels place them (docs/notes/player-physics.md section 5h).

Usage, inside tools/py and without -I: python -B updrafts.py <BIGFILE.DAT>
"""
import struct
import sys

from monster_variants import containers
from roam_levels import placed, units

RECORD = 0x14
WHICH = 0x13


def model(path):
    for _, data in containers(path):
        if len(data) >= 0x28:
            name = struct.unpack_from("<I", data, 0x24)[0]
            if data[name:name + 8] == b"updraft_":
                return data
    sys.exit("no updraft model")


def records(data):
    at = struct.unpack_from("<I", data, 0x1C)[0]
    while at + RECORD <= len(data):
        words = struct.unpack_from("<10H", data, at)
        if words[1:3] != (4, 0xB00B):
            return
        yield words[4:9]
        at += RECORD


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    kinds = list(records(model(sys.argv[1])))
    print("record push radius sideways fastest height")
    for index, words in enumerate(kinds):
        print(index, *words)
    for unit, data in units(sys.argv[1]):
        for name, at in placed(data):
            if not name.lower().startswith("updraft"):
                continue
            place = struct.unpack_from("<3h", data, at + 0x20)
            params = struct.unpack_from("<I", data, at + 0x30)[0]
            command, count, value = struct.unpack_from("<HHi", data, params) if params else (0, 0, 0)
            which = value if command == WHICH and count else 0
            print(f"{unit} {place} record {which}: {kinds[which] if which < len(kinds) else 'none'}")


if __name__ == "__main__":
    main()
