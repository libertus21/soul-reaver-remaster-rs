"""Print the heights of the floors of a level, seen from above.

Usage (inside tools/py):
    python floor_map.py <BIGFILE.DAT> <unit> <step> [--spectral] [--move <group>=<height>]... [--box <x0> <x1> <y0> <y1>] [--places]

One column for each <step> units of x, one row for each of y, north at the top. A place
shows its two highest floors, `2220/-320`, and `.` where there is none. Floors are the
faces that lie flatter than 60 degrees; those of an open group and of the walls that are
only for blocks are left out. The marks of a single face that let him through are NOT
looked at, so a floor here may be a picture. --spectral moves the vertices as that realm
does, and --move puts a terrain group higher, as a script does. --places lists instead each
patch of floor that he can stand on (less than 45 degrees) by its lowest and highest
corner, the lowest first. Game data is only read.
"""
import argparse
import struct

from level_params import units
from terrain_groups import FACE, groups, u32

OPEN, FOR_BLOCKS = 0x2, 0x100
STANDS = 0xB50 / 0x1000


def vertices(region, room, spectral):
    at = u32(region, room + 0x1C)
    moved, record = {}, u32(region, room + 0x3C) if spectral else 0
    while record and struct.unpack_from('<h', region, record + 6)[0] >= 0:
        *delta, vertex = struct.unpack_from('<4h', region, record)
        moved[vertex] = delta
        record += 14

    def place(vertex):
        home = struct.unpack_from('<3h', region, at + 12 * vertex)
        return [a + b for a, b in zip(home, moved.get(vertex, (0, 0, 0)))]
    return place


def floors(region, spectral, lifted):
    room = u32(region, 0)
    place, first = vertices(region, room, spectral), u32(region, room + 0x20)
    group_of, skipped = {}, set()
    for number, flags, faces in groups(region):
        group_of.update(dict.fromkeys(faces, number))
        if flags & (OPEN | FOR_BLOCKS):
            skipped.add(number)
    for face in range(u32(region, room + 0x14)):
        group = group_of.get(face)
        if group in skipped:
            continue
        a, b, c = (place(vertex) for vertex in struct.unpack_from('<3H', region, first + FACE * face))
        for corner in (a, b, c):
            corner[2] += lifted.get(group, 0)
        u, v = [q - p for p, q in zip(a, b)], [q - p for p, q in zip(a, c)]
        normal = (u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0])
        if normal[2] > 0 and 4 * normal[2] ** 2 > sum(part * part for part in normal):
            yield (a, b, c), normal


def heights(faces, x, y):
    found = set()
    for corners, normal in faces:
        a, b, c = corners
        if all((q[0] - p[0]) * (y - p[1]) >= (q[1] - p[1]) * (x - p[0]) for p, q in ((a, b), (b, c), (c, a))):
            found.add(round(a[2] - ((x - a[0]) * normal[0] + (y - a[1]) * normal[1]) / normal[2]))
    return sorted(found, reverse=True)


def places(faces):
    patches = []
    for corners, normal in faces:
        if normal[2] < STANDS * sum(part * part for part in normal) ** 0.5:
            continue
        patch = {tuple(corner) for corner in corners}
        for other in [other for other in patches if other & patch]:
            patch |= other
            patches.remove(other)
        patches.append(patch)
    for patch in sorted(patches, key=lambda patch: min(corner[2] for corner in patch)):
        low, high = ([pick(corner[axis] for corner in patch) for axis in range(3)] for pick in (min, max))
        print(*low, 'to', *high)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('data')
    parser.add_argument('unit')
    parser.add_argument('step', type=int)
    parser.add_argument('--spectral', action='store_true')
    parser.add_argument('--move', action='append', default=[])
    parser.add_argument('--box', type=int, nargs=4)
    parser.add_argument('--places', action='store_true')
    args = parser.parse_args()
    lifted = {int(group): int(height) for group, height in (move.split('=') for move in args.move)}
    region = next(region for name, region in units(args.data) if name.lower() == args.unit.lower())
    faces = list(floors(region, args.spectral, lifted))
    if args.places:
        return places(faces)
    sides = [[corner[axis] for corners, _ in faces for corner in corners] for axis in (0, 1)]
    x0, x1, y0, y1 = args.box or [end(side) for side in sides for end in (min, max)]
    columns = range(x0 + args.step // 2, x1, args.step)
    print('y\\x'.rjust(6), *(str(x).rjust(10) for x in columns))
    for y in range(y1 - args.step // 2, y0, -args.step):
        cells = ('/'.join(map(str, heights(faces, x, y)[:2])) or '.' for x in columns)
        print(str(y).rjust(6), *(cell.rjust(10) for cell in cells))


if __name__ == '__main__':
    main()
