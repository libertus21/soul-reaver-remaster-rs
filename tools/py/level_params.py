"""Print every placed object's per-instance parameter list, unit by unit.

Usage:
    python -I level_params.py <BIGFILE.DAT> <unit[,unit...] | *> [--names a,b,...]

The placed record's +0x30 pointer holds a list of
`u16 command, u16 count, count x i32`, ended by command 0
(docs/notes/monster-params.md). Read-only: the archive is opened for reading
only and nothing is written. The Rust equivalent is `--level-objects`.
"""
import struct
import sys

ROOM_OBJECT_COUNT = 0x08
ROOM_OBJECT_OFFSET = 0x0C
RECORD_SIZE = 0x4C
PARAMS_POINTER = 0x30
MAX_COMMANDS = 64
MAX_ARGS = 32


def units(path):
    """Yield (unit name, data region) for every archive entry that parses as a unit."""
    with open(path, 'rb') as archive:
        count = struct.unpack('<I', archive.read(4))[0]
        index = archive.read(16 * count)
        for entry in range(count):
            _, length, offset, _ = struct.unpack_from('<III4s', index, 16 * entry)
            archive.seek(offset)
            data = archive.read(length)
            if len(data) < 8:
                continue
            relocations = struct.unpack_from('<I', data, 0)[0]
            if relocations > 30000:
                continue
            base = 4 * ((relocations + 512) & ~511)
            region = data[base:]
            if len(region) < 0x100:
                continue
            try:
                name_at = struct.unpack_from('<I', region, 0x98)[0]
                name = region[name_at:name_at + 16].split(b'\0')[0].decode('ascii')
            except (struct.error, UnicodeDecodeError):
                continue
            if name.isalnum():
                yield name, region


def placed(region):
    """Yield (object name, record offset) for the unit's placed records."""
    try:
        room = struct.unpack_from('<I', region, 0)[0]
        count = struct.unpack_from('<I', region, room + ROOM_OBJECT_COUNT)[0]
        array = struct.unpack_from('<I', region, room + ROOM_OBJECT_OFFSET)[0]
    except struct.error:
        return
    if room == 0 or count > 2000 or array + RECORD_SIZE * count > len(region):
        return
    for index in range(count):
        record = array + RECORD_SIZE * index
        yield region[record:record + 12].split(b'\0')[0].decode('latin1'), record


def params(region, record):
    """The decoded list, [] for a null pointer, None when it does not terminate."""
    cursor = struct.unpack_from('<I', region, record + PARAMS_POINTER)[0]
    if cursor == 0:
        return []
    commands = []
    for _ in range(MAX_COMMANDS + 1):
        if cursor + 4 > len(region):
            return None
        command, count = struct.unpack_from('<HH', region, cursor)
        if command == 0:
            return commands
        if count > MAX_ARGS or cursor + 4 + 4 * count > len(region):
            return None
        commands.append((command, struct.unpack_from('<%di' % count, region, cursor + 4)))
        cursor += 4 + 4 * count
    return None


def main(argv):
    if len(argv) < 3:
        print(__doc__)
        return 1
    wanted = set(argv[2].split(','))
    names = None
    if len(argv) == 5 and argv[3] == '--names':
        names = {name.lower() for name in argv[4].split(',')}
    for unit, region in units(argv[1]):
        if wanted != {'*'} and unit not in wanted:
            continue
        for name, record in placed(region):
            if names is not None and name.lower() not in names:
                continue
            decoded = params(region, record)
            if decoded is None:
                text = 'UNTERMINATED'
            else:
                text = ' '.join('%d:%s' % (c, ','.join(map(str, a))) for c, a in decoded)
            print(unit, name, text)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
