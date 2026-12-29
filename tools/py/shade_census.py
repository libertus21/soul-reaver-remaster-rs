"""Count the faces of each room that are in the shade (docs/notes/object-lighting.md).

Usage (inside tools/py, without -I, because it imports another script):
    python shade_census.py <BIGFILE.DAT> [bit]

Whoever comes down on one of them gets half the light of the level. For each
level with any: how many there are, how many are floors, and the middle of one
wide floor, to stand on it. With `bit`, such as 0x100 (docs/notes/monster-burrow.md),
the faces that have that bit of the texture record instead. Read-only.
"""
import struct
import sys

from level_params import units

SHADED, FLOOR, WIDE = 0x4000, 0.6, 60000


def cross(points):
    a, b = ([points[k][i] - points[0][i] for i in range(3)] for k in (1, 2))
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]


def census(region, bit=SHADED):
    word = lambda at: struct.unpack_from('<I', region, at)[0]
    room = word(0)
    corners, first = word(room + 0x1C), word(room + 0x20)
    records, end = word(room + 0x34), word(room + 0x38)
    faces = floors = 0
    place = None
    for at in range(first, first + 12 * word(room + 0x14), 12):
        texture = struct.unpack_from('<H', region, at + 10)[0]
        if texture == 0xFFFF or texture % 12 or records + texture >= end:
            continue
        if not struct.unpack_from('<H', region, records + texture + 10)[0] & bit:
            continue
        faces += 1
        points = [struct.unpack_from('<3h', region, corners + 12 * i) for i in struct.unpack_from('<3H', region, at)]
        way = cross(points)
        size = sum(part * part for part in way) ** 0.5
        if size and way[2] / size > FLOOR:
            floors += 1
            if size > WIDE and place is None:
                place = [sum(point[i] for point in points) // 3 for i in range(3)]
    return faces, floors, place


def main(archive, bit=SHADED):
    for name, region in units(archive):
        try:
            faces, floors, place = census(region, bit)
        except struct.error:
            continue
        if faces:
            print(f'{name:9} faces {faces:5} floors {floors:4} one at {place}')


if __name__ == '__main__':
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    main(sys.argv[1], *(int(bit, 0) for bit in sys.argv[2:]))
