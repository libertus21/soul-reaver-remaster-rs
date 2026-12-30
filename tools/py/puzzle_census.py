"""List what the scripts of each level wait for from the player, and what they open.

Usage (inside tools/py, without -I, because it imports another script):
    python puzzle_census.py <BIGFILE.DAT> [folder]

A line for each level whose scripts ask about a thing that he works (a block on a mark,
a dial he runs around, a crank, a door, something he strikes) and answer with a change
(a group of the terrain, a clip, a path, a break or an object that shows). With a
folder it also writes there the scripts of every level as text, `<unit>.txt`, as
event_attributes.py prints them. Read-only for the game.
"""
import collections
import contextlib
import io
import os
import struct
import sys

from event_attributes import UNIT_ID, Scripts, listing, units

GONE = ('player', 'game', 'list')


def asked(scripts):
    """The things of the conditions, and what the actions that go with one change."""
    things, changes = collections.Counter(), collections.Counter()
    for _, _, slots, table in scripts.signals():
        for condition, action in slots:
            if not condition or not action:
                continue
            names = set()
            for _, kind, name, attribute, _ in scripts.run(condition, table):
                if kind in ('Instance', 'SubList') and name not in GONE and attribute is not None:
                    names.add('%s.%02X' % (name.split('#')[0], attribute))
            if not names:
                continue
            things.update(names)
            for what, kind, name, attribute, _ in scripts.run(action, table):
                if attribute is not None and kind in ('TGroup', 'Instance', 'Animate', 'Spline') and name not in GONE:
                    changes['%s.%02X' % (name.split('#')[0], attribute)] += 1
    return things, changes


def main(argv):
    if len(argv) not in (2, 3):
        print(__doc__)
        return 1
    every = list(units(argv[1]))
    ids = {struct.unpack_from('<I', region, UNIT_ID)[0]: name for name, region in every if len(region) >= UNIT_ID + 4}
    for name, region in every:
        try:
            scripts = Scripts(region, ids)
            things, changes = asked(scripts)
            if len(argv) == 3:
                text = io.StringIO()
                with contextlib.redirect_stdout(text):
                    listing(scripts)
                with open(os.path.join(argv[2], name.lower() + '.txt'), 'w') as file:
                    file.write(text.getvalue())
        except (struct.error, IndexError):
            continue
        if things and changes:
            print('%-9s %s -> %s' % (name.lower(), ' '.join(sorted(things)), ' '.join(sorted(changes))))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
