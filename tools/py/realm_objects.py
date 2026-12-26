"""Which models are only there in one realm, and which are in both
(`docs/notes/particles.md` §18): the flags in the header of every object.

    python -B realm_objects.py <BIGFILE.DAT>
"""

import struct
import sys

from monster_variants import containers

ONE_REALM, SPECTRAL, BOTH = 0x2000000, 8, 0x80000


def models(path):
    """The name of each model with its header flags and its class flags."""
    found = {}
    for _, data in containers(path):
        if len(data) < 0x30:
            continue
        flags, name_at, kind = (struct.unpack_from("<I", data, at)[0] for at in (0, 0x24, 0x2C))
        name = data[name_at:name_at + 8].split(b"\0")[0]
        if name and all(48 <= letter < 123 for letter in name):
            found[name.decode().rstrip("_")] = (flags, kind)
    return found


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    found = models(sys.argv[1])
    of = [(name, bool(flags & SPECTRAL)) for name, (flags, kind) in sorted(found.items()) if kind & ONE_REALM]
    both = [name for name, (flags, _) in sorted(found.items()) if flags & BOTH]
    print(f"{len(found)} models")
    for title, names in (
        ("material, or as each one is born", [name for name, spectral in of if not spectral]),
        ("spectral", [name for name, spectral in of if spectral]),
        ("in both", both),
    ):
        print(f"{title} ({len(names)}): {' '.join(names)}")


if __name__ == "__main__":
    main()
