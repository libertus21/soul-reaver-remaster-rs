"""Counts the marks of every level (docs/notes/path-planner.md): how many, and by the high bits of their number.

Usage, inside tools/py: python -B level_marks.py <BIGFILE.DAT>
"""
import collections
import struct
import sys

from level_params import units
from unit_portals import u32


def marks(room):
    count, at = u32(room, 0xE0), u32(room, 0xE4)
    if not count or not at or count > 1000:
        return []
    try:
        return [struct.unpack_from("<3hH", room, at + 8 * i) for i in range(count)]
    except struct.error:
        return []


if __name__ == "__main__":
    kinds, per = collections.Counter(), {}
    for unit, room in units(sys.argv[1]):
        found = marks(room)
        if found:
            per[unit] = len(found)
            kinds.update(mark[3] & 0xF000 for mark in found)
    print(f"{sum(per.values())} marks in {len(per)} levels")
    for bits, count in kinds.most_common():
        print(f"  {bits:#06x}: {count}")
    for unit, count in sorted(per.items(), key=lambda item: -item[1]):
        print(f"  {unit}: {count}")
