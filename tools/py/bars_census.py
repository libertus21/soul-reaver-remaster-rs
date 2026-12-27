"""List the bars that Raziel can go through with the first ability.

Usage (inside tools/py, without -I, because it imports other scripts):
    python -B bars_census.py <BIGFILE.DAT> [unit]

A face is of bars when its texture record has the attribute 0x1000 (docs/notes/bars.md).
Prints for each unit how many it has, and with a unit each upright plane of them: a point
of it, its normal and its faces. Read-only.
"""
import math
import struct
import sys

from level_params import units
from unit_portals import u32

FACE, TEXTURE_START, ATTRIBUTES, BARS = 12, 0x34, 10, 0x1000


def bars(region):
    """The corners of each face of bars."""
    room = u32(region, 0)
    count, faces, points_at, face_at = (u32(region, room + at) for at in (0x10, 0x14, 0x1C, 0x20))
    textures = u32(region, room + TEXTURE_START)
    for face in range(faces):
        a, b, c = struct.unpack_from('<3H', region, face_at + FACE * face)
        texture = struct.unpack_from('<H', region, face_at + FACE * face + 10)[0]
        if texture == 0xFFFF or max(a, b, c) >= count:
            continue
        if struct.unpack_from('<H', region, textures + texture + ATTRIBUTES)[0] & BARS:
            yield [struct.unpack_from('<3h', region, points_at + 12 * index) for index in (a, b, c)]


def plane(corners):
    a, b, c = corners
    u, v = [b[i] - a[i] for i in range(3)], [c[i] - a[i] for i in range(3)]
    normal = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
    size = math.sqrt(sum(part * part for part in normal)) or 1
    return [part / size for part in normal]


def main(argv):
    if len(argv) not in (2, 3):
        print(__doc__)
        return 1
    found = 0
    for unit, region in units(argv[1]):
        if len(argv) == 3 and unit.lower() != argv[2].lower():
            continue
        try:
            faces = list(bars(region))
        except struct.error:
            continue  # a piece of an archive that is no level
        if not faces:
            continue
        found += 1
        planes = {}
        for face in faces:
            normal = plane(face)
            if abs(normal[2]) < 0.3:
                key = tuple(round(part, 1) for part in normal), round(sum(n * p for n, p in zip(normal, face[0])) / 32)
                planes.setdefault(key, []).append(face)
        print('%s %d faces, %d upright planes' % (unit, len(faces), len(planes)))
        if len(argv) == 3:
            for (normal, _), group in sorted(planes.items(), key=lambda pair: -len(pair[1])):
                points = [point for face in group for point in face]
                low, high = ([edge(point[axis] for point in points) for axis in range(3)] for edge in (min, max))
                print('  normal %s from %s to %s, %d faces' % (normal, low, high, len(group)))
    print('%d units' % found)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
