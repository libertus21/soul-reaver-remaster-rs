"""List the textures of the rooms that move (docs/notes/room-textures.md, 5.3).

    python -B moving_room_textures.py <BIGFILE.DAT> [unit ...]

For each one: its place and page, how many frames it has, how many frames of
1/30 s each stays, the pages it shows, and how many texture records and faces
it moves. A record that is not in the place it should be in is reported.
"""
import collections
import struct
import sys

from level_params import units

ROOM, FACES, FACE_LIST, MOVING, RECORDS, END, MOVED = 0, 0x14, 0x20, 0x28, 0x34, 0x38, 0x54
RECORD, FACE, FRAME, PAGE = 12, 12, 8, 0x1FFF


def word(data, at):
    return struct.unpack_from('<I', data, at)[0]


def moving(data):
    """(place, frames, stay, pages, records, faces, misplaced) of each one."""
    room = word(data, ROOM)
    table = word(data, room + MOVING)
    if not table:
        return
    start, end, at = word(data, room + RECORDS), word(data, room + END), word(data, room + MOVED) + 4
    faces = word(data, room + FACE_LIST)
    users = collections.Counter(struct.unpack_from('<H', data, faces + FACE * face + 10)[0] for face in range(word(data, room + FACES)))
    for row in range(word(data, table)):
        entry = word(data, table + 4 + 4 * row)
        x, y, width, height, page = struct.unpack_from('<5h', data, entry)
        frames, stay = struct.unpack_from('<2I', data, entry + 0x18)
        pages = {struct.unpack_from('<h', data, entry + 0x20 + FRAME * frame + 4)[0] for frame in range(frames)}
        count = word(data, at)
        records = struct.unpack_from(f'<{count}I', data, at + 4)
        at += 4 + 4 * count
        wrong = 0
        for record in records:
            u0, v0, shown, u1, v1, _, u2, v2, _ = struct.unpack_from('<2BH2BH2BH', data, start + RECORD * record)
            inside = all(x <= u < x + width for u in (u0, u1, u2)) and all(y <= v < y + height for v in (v0, v1, v2))
            wrong += not (inside and shown & PAGE == page and start + RECORD * record < end)
        yield (page, x, y), frames, stay, sorted(pages), count, sum(users[RECORD * record] for record in records), wrong


def main(argv):
    if len(argv) < 2:
        sys.exit(__doc__)
    levels = total = 0
    for unit, region in units(argv[1]):
        if len(argv) > 2 and unit not in argv[2:]:
            continue
        try:
            found = list(moving(region))
        except struct.error:
            continue
        levels += bool(found)
        total += len(found)
        for (page, x, y), frames, stay, pages, records, faces, wrong in found:
            print(f'{unit:9} {page}:{x},{y} {frames} frames of {stay} from {pages}: {records} records, {faces} faces' + (f', {wrong} MISPLACED' if wrong else ''))
    print(f'{total} textures in {levels} levels')


if __name__ == '__main__':
    main(sys.argv)
