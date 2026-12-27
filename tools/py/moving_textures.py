"""List the faces of the objects whose texture moves (docs/notes/object-textures.md).

    python -B moving_textures.py <BIGFILE.DAT> [object ...]

For each model that has them: how many faces, how many frames each has, how many
frames of 1/30 s each stays, the highest texture page, and the levels that place
the object.
"""
import collections
import struct
import sys

from level_params import placed, units
from monster_variants import containers

MOVING, RECORD, ROW, PAGE = 0x20, 16, 12, 0x7FF


def word(data, at):
    return struct.unpack_from('<I', data, at)[0]


def moving(data):
    """(model, [(frames, speed)], highest page) of each model that has them."""
    count, models = struct.unpack_from('<h', data, 8)[0], word(data, 0x0C)
    for model in range(count):
        at = word(data, models + 4 * model)
        table = word(data, at + MOVING) if at else 0
        rows = [struct.unpack_from('<3I', data, table + 4 + ROW * row) for row in range(word(data, table))] if table else []
        if rows:
            pages = [word(data, first + RECORD * (frame + 1)) >> 16 & PAGE for first, frames, _ in rows for frame in range(frames)]
            yield model, [(frames, speed) for _, frames, speed in rows], max(pages, default=0)


def main(argv):
    if len(argv) < 2:
        sys.exit(__doc__)
    where = collections.defaultdict(set)
    for unit, region in units(argv[1]):
        for name, _ in placed(region):
            where[name.rstrip('_').lower()].add(unit)
    for _, data in containers(argv[1]):
        try:
            name_at = word(data, 0x24)
            name = data[name_at:name_at + 8].split(b'\0')[0].decode('ascii').rstrip('_').lower()
            found = list(moving(data)) if name else []
        except (struct.error, UnicodeDecodeError):
            continue
        if len(argv) > 2 and name not in argv[2:]:
            continue
        for model, rows, page in found:
            kinds = ', '.join(f'{faces} x {frames} frames of {speed}' for (frames, speed), faces in sorted(collections.Counter(rows).items()))
            levels = sorted(where[name])
            print(f'{name:9} model {model} page<={page:4} {kinds} | {len(levels)} levels: {" ".join(levels[:8])}')


if __name__ == '__main__':
    main(sys.argv)
