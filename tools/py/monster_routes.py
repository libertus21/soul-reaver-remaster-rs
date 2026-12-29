"""Lists the monsters placed to walk about (behaviour 2) or to go round by marks (behaviour 3): docs/notes/monster-wander.md.

Usage, inside tools/py: python -B monster_routes.py <BIGFILE.DAT>

Each line has the unit, the monster, where it stands, its behaviour, how far it goes (command 4) and its
route (command 10), with a "?" after each mark that the level lacks.
"""
import struct
import sys

from level_marks import marks
from level_params import params, placed, units

POSITION = 0x20


def walkers(region):
    known = {number for *_, number in marks(region)}
    for name, record in placed(region):
        commands = dict(params(region, record) or [])
        behaviour = commands.get(1, (None,))[0]
        if behaviour in (2, 3):
            route = commands.get(10, ()) if behaviour == 3 else ()
            named = [f"{mark}{'' if mark in known else '?'}" for mark in route]
            yield name, struct.unpack_from("<3h", region, record + POSITION), behaviour, commands.get(4, (0,))[0], named


if __name__ == "__main__":
    for unit, region in units(sys.argv[1]):
        for name, at, behaviour, far, route in walkers(region):
            print(unit, name, *at, f"behaviour={behaviour} far={far} route={','.join(route) or '-'}")
