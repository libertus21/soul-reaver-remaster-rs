"""List the effects that work on what their object carries (docs/notes/particles.md section 19).

Usage (inside tools/py, without -I, because it imports other scripts):
    python -B carried_effects.py <game data dir>

Every table of the `particle` object, except the flashes, has a mark for them. The
clips that start each one follow. All of them are for the Soul Reaver. Read-only.
"""
import collections
import os
import struct
import sys

from clip_effects import events
from monster_variants import containers

# Table, size of a record, where its mark is, and where that of the blade of fire is.
TABLES = {
    'emitter': (5, 0, 0x30, 0x1F, (0x0E, 2)),
    'trail': (6, 1, 0x14, 5, None),
    'glow': (7, 2, 0x18, 5, None),
    'bolt': (14, 3, 0x28, 1, (0, 1)),
    'ring': (15, 4, 0x30, 1, None),
}


def main(folder):
    for _, data in containers(os.path.join(folder, 'BIGFILE.DAT')):
        name = struct.unpack_from('<I', data, 0x24)[0]
        if data[name:name + 8].split(b'\0')[0].strip(b'_').lower() == b'particle':
            break
    tables = struct.unpack_from('<8I', data, struct.unpack_from('<I', data, 0x1C)[0])
    users = collections.defaultdict(set)
    clips = os.path.join(folder, 'OBJECT')
    for file in sorted(os.listdir(clips)):
        if not file.upper().endswith('.SRA'):
            continue
        with open(os.path.join(clips, file), 'rb') as source:
            for clip, _, kind, key, payload in events(source.read()):
                if kind == 1:
                    users[15 if payload[0] == 18 else payload[0], payload[1]].add(f'{file[:-4]} {clip}:{key} bones {payload[2]},{payload[3]}')
    for what, (kind, table, size, mark, fire) in TABLES.items():
        start = tables[table]
        end = min([other for other in tables if other > start] + [len(data)])
        for entry in range((end - start) // size):
            record = data[start + size * entry:][:size]
            if record[mark]:
                swaps = ' red and blue change places with fire' if fire and record[fire[0]] == fire[1] else ''
                print(f'{what} {entry}{swaps}: {"; ".join(sorted(users[kind, entry])) or "nobody"}')


if __name__ == '__main__':
    main(sys.argv[1])
