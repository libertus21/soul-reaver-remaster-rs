#!/usr/bin/env python3
"""List the placed objects that stop Raziel with a shape of their own.

    python solid_objects.py <BIGFILE.DAT>

A bone's shapes are faces and boxes (docs/notes/object-paths.md). For each object
that has some and that a level places: its header flags, how many faces and boxes,
the bones they belong to, its clips, the family of its tuning, how many are placed,
how many of those have a path, and the first levels. Only reads. Run it inside
tools/py without -I, because it imports other scripts.
"""
import collections
import struct
import sys

from monster_variants import containers
from roam_levels import placed, units

PHYSICAL = 0xB00B


def shapes(data):
    word = lambda at: struct.unpack_from("<I", data, at)[0]
    at = word(0x24)
    name = data[at:at + 8].split(b"\0")[0].decode("latin1").rstrip("_").lower()
    model, faces, boxes, bones = word(word(0x0C)), 0, 0, []
    for bone in range(word(model + 0x18)):
        shape = word(word(model + 0x1C) + 24 * bone + 0x14)
        if shape:
            counts = struct.unpack_from("<6I", data, shape)
            if counts[0] or counts[4]:
                faces, boxes = faces + counts[0], boxes + counts[4]
                bones.append(bone)
    tuning = word(0x1C)
    family = "-"
    if tuning:
        _, kind, mark, _ = struct.unpack_from("<4H", data, tuning)
        family = str(kind) if mark == PHYSICAL else "other"
    clips = struct.unpack_from("<h", data, 0x0A)[0]
    return name, (word(0x2C), word(0), faces, boxes, bones, clips, family)


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    found = {}
    for _, data in containers(sys.argv[1]):
        try:
            name, facts = shapes(data)
        except (struct.error, UnicodeDecodeError):
            continue
        found.setdefault(name, facts)
    count, path, levels = collections.Counter(), collections.Counter(), collections.defaultdict(list)
    for unit, data in units(sys.argv[1]):
        for name, at in placed(data):
            name = name.lower().rstrip("_")
            count[name] += 1
            path[name] += struct.unpack_from("<I", data, at + 0x38)[0] != 0
            if unit not in levels[name]:
                levels[name].append(unit)
    for name, (model, header, faces, boxes, bones, clips, family) in sorted(found.items()):
        if (faces or boxes) and count[name]:
            print(f"{name:9} header={header:#x} model={model:#x} faces={faces} boxes={boxes} bones={bones} "
                  f"clips={clips} family={family} placed={count[name]} on_path={path[name]} {levels[name][:3]}")


if __name__ == "__main__":
    main()
