"""Lists the terrain faces that a line between two places of a level enters from the front,
there and back, 256 above, 256 below and where they are (docs/notes/path-planner.md).

Usage, inside tools/py: python -B line_between.py <BIGFILE.DAT> <unit> x,y,z x,y,z
"""
import struct
import sys

from level_params import units
from terrain_groups import groups
from unit_portals import u32


def cross(a, b, c):
    u, v = ([p[i] - a[i] for i in range(3)] for p in (b, c))
    return (u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0])


def dot(normal, p, q):
    return sum(normal[i] * (p[i] - q[i]) for i in range(3))


def faces(room):
    """Corners, flags, texture attribute and terrain group of each face."""
    head = u32(room, 0)
    count, total, vertices, first = (u32(room, head + at) for at in (0x10, 0x14, 0x1C, 0x20))
    textures = u32(room, head + 0x34)
    points = [struct.unpack_from("<3h", room, vertices + 12 * i) for i in range(count)]
    group = {face: g[:2] for g in groups(room) for face in g[2]}
    for face in range(total):
        a, b, c, flags, _, _, texture = struct.unpack_from("<3HBBHH", room, first + 12 * face)
        attribute = 0 if texture == 0xFFFF else struct.unpack_from("<H", room, textures + texture + 0xA)[0]
        yield face, (points[a], points[b], points[c]), flags, attribute, group.get(face)


def enters(p, q, corners):
    """How far along the line it goes in through the front of the face, or None."""
    normal = cross(*corners)
    start, end = dot(normal, p, corners[0]), dot(normal, q, corners[0])
    if start < 0 or end >= 0:
        return None
    a, b, c = corners
    sides = [dot(cross(p, q, x), y, p) for x, y in ((a, b), (b, c), (c, a))]
    if any(s > 0 for s in sides) and any(s < 0 for s in sides):
        return None
    return start / (start - end)


if __name__ == "__main__":
    a, b = ([int(n) for n in text.split(",")] for text in sys.argv[3:5])
    for unit, room in units(sys.argv[1]):
        if unit.lower() != sys.argv[2].lower():
            continue
        every = list(faces(room))
        for name, start, end in (("there", a, b), ("back", b, a)):
            for up in (256, -256, 0):
                p, q = ([*place[:2], place[2] + up] for place in (start, end))
                for face, corners, flags, attribute, group in every:
                    part = None if flags & 0x40 else enters(p, q, corners)
                    if part is not None:
                        at = [round(p[i] + (q[i] - p[i]) * part) for i in range(3)]
                        print(f"{name} {up:+} face {face} at {at} flags {flags:#x} texture {attribute:#x} group {group}")
