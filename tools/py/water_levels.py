"""Print the water surface height of every unit that has water.

Usage:
    python -I water_levels.py <BIGFILE.DAT> [--all]

The unit header word at +0x38 is the water height (docs/notes/water.md).
When it is 0 and the unit's flags (+0xCC) have bit 1, all of it is water
(32767). Else the game works it out on load: the first face of the room
record whose attribute byte (+6) has bit 0x08 and whose three corners are
at one height gives it, plus the z of the first terrain group's global
offset (group +0x0C, three i16). A unit with neither has no water.
Read-only: the archive is opened for reading only and nothing is written.
"""
import struct
import sys

from level_params import units

WATER_LEVEL = 0x38
FLAGS, ALL_WATER = 0xCC, 1
ROOM_VERTEX_COUNT, ROOM_FACE_COUNT = 0x10, 0x14
ROOM_VERTEX_OFFSET, ROOM_FACE_OFFSET = 0x1C, 0x20
ROOM_GROUPS = 0x44
GROUP_OFFSET_Z = 0x0C + 4
FACE_STRIDE, VERTEX_STRIDE = 12, 12
FACE_ATTRIBUTES, WATER_FACE = 6, 0x08


def water(region):
    """(stored height, computed height or None, water faces, group z)."""
    stored = struct.unpack_from('<i', region, WATER_LEVEL)[0]
    room = struct.unpack_from('<I', region, 0)[0]
    if room == 0 or room + 0x48 > len(region):
        return stored, None, 0, 0
    vertices, faces = struct.unpack_from('<II', region, room + ROOM_VERTEX_COUNT)
    vertex_at, face_at = struct.unpack_from('<II', region, room + ROOM_VERTEX_OFFSET)
    groups, group_at = struct.unpack_from('<II', region, room + ROOM_GROUPS)
    if vertex_at + VERTEX_STRIDE * vertices > len(region):
        return stored, None, 0, 0
    group_z = 0
    if groups and group_at + GROUP_OFFSET_Z + 2 <= len(region):
        group_z = struct.unpack_from('<h', region, group_at + GROUP_OFFSET_Z)[0]
    computed, count = None, 0
    for index in range(faces):
        at = face_at + FACE_STRIDE * index
        if at + FACE_STRIDE > len(region):
            break
        if not region[at + FACE_ATTRIBUTES] & WATER_FACE:
            continue
        count += 1
        corners = struct.unpack_from('<HHH', region, at)
        if max(corners) >= vertices:
            continue
        heights = {struct.unpack_from('<h', region, vertex_at + VERTEX_STRIDE * c + 4)[0] for c in corners}
        if computed is None and len(heights) == 1:
            computed = heights.pop() + group_z
    if struct.unpack_from('<I', region, FLAGS)[0] & ALL_WATER:
        computed = 0x7FFF
    return stored, computed, count, group_z


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    show_all = '--all' in sys.argv[2:]
    with_water = 0
    for name, region in units(sys.argv[1]):
        stored, computed, count, group_z = water(region)
        height = stored if stored != 0 else computed
        if height is None and not show_all:
            continue
        with_water += height is not None
        print(f'{name:12} height={height} stored={stored} computed={computed} faces={count} group_z={group_z}')
    print(f'units with water: {with_water}')


if __name__ == '__main__':
    main()
