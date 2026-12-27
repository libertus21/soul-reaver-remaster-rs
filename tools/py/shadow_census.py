"""List who has a shadow, and between which two bones (docs/notes/shadows.md).

    python -B shadow_census.py <BIGFILE.DAT>

For each monster model: the bones of its record, how many bones it has, and
whether the flag that gives it a shadow is set. Then the other objects with it.
"""
import struct
import sys

from monster_variants import SIGNATURE, containers

SHADOW, FEET = 0x200, 0x20


def main(argv):
    if len(argv) != 2:
        sys.exit(__doc__)
    others = []
    for _, data in containers(argv[1]):
        try:
            word = lambda at: struct.unpack_from('<I', data, at)[0]
            name = data[word(0x24):word(0x24) + 8].split(b'\0')[0].decode('ascii').rstrip('_').lower()
            if not name or not name.isalnum():
                continue
            has, record, bones = bool(word(0) & SHADOW), word(0x1C), word(word(word(0x0C)) + 0x18)
            monster = record != 0 and word(record) == SIGNATURE
        except (struct.error, UnicodeDecodeError, IndexError):
            continue
        if monster:
            print(f'{name:9} {"shadow" if has else "none  "} bones {data[record + FEET]:3} {data[record + FEET + 1]:3} of {bones}')
        elif has:
            others.append(name)
    print('others with the flag:', ' '.join(others))


if __name__ == '__main__':
    main(sys.argv)
