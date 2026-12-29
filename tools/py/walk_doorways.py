"""Walk Raziel straight through every doorway between level units, headless.

Usage (inside tools/py, without -I, because it imports other scripts):
    python walk_doorways.py <game exe> <BIGFILE.DAT> [part of parts] [UNIT ...]
    python walk_doorways.py game.exe BIGFILE.DAT 0 6

Each doorway is tried from both of its sides, 700 before it, so about half of the
tries start where there is no floor and do not count for much. Compare the lists
of two builds. A sixth of the doorways takes about a minute.
Read-only: the archive is opened for reading only and nothing is written.
"""
import collections
import math
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

from level_params import units
from unit_portals import CHANGE_UNIT, signal, triggers

BEFORE, BEYOND, TICKS = 700, 500, 170


def doorways(archive, only):
    """[(unit, target, where he starts, where he walks to, height)]."""
    out = []
    for unit, r in units(archive):
        if only and unit.lower() not in only:
            continue
        groups = collections.defaultdict(list)
        try:
            for offset, points in triggers(r):
                _, sid, _, _, target = signal(r, offset)
                if sid == CHANGE_UNIT:
                    groups[target].append(points)
        except Exception:  # not a unit that can be read
            continue
        for target, faces in groups.items():
            points = [p for face in faces for p in face]
            a, b, c = max(faces, key=lambda f: math.dist(f[0], f[1]) * math.dist(f[0], f[2]))
            u, v = [b[i] - a[i] for i in range(3)], [c[i] - a[i] for i in range(3)]
            normal = (u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2])
            length = math.hypot(*normal)
            if not length:
                continue
            middle = [(min(p[i] for p in points) + max(p[i] for p in points)) / 2 for i in (0, 1)]
            for side in (1 / length, -1 / length):
                start = [int(middle[i] + side * normal[i] * BEFORE) for i in (0, 1)]
                end = [int(middle[i] - side * normal[i] * BEYOND) for i in (0, 1)]
                out.append((unit.lower(), target, start, end, min(p[2] for p in points) + 40))
    return out


def walk(exe, archive, doorway):
    unit, _, start, end, height = doorway
    command = [exe, "--play", "--headless", "--bigfile", archive, "--unit", unit,
               "--player-pos", "%d,%d,%d" % (*start, height), "--input-script", "%d/%d:%d" % (*end, TICKS)]
    try:
        return "warp from=" in subprocess.run(command, capture_output=True, text=True, timeout=60).stdout
    except subprocess.TimeoutExpired:
        return False


def main():
    exe, archive, *rest = sys.argv[1:]
    part, parts = (int(rest[0]), int(rest[1])) if len(rest) > 1 and re.fullmatch(r"\d+", rest[0]) else (0, 1)
    only = [name.lower() for name in rest if not name.isdigit()]
    tries = doorways(archive, only)[part::parts]
    with ThreadPoolExecutor(8) as pool:
        crossed = list(pool.map(lambda doorway: walk(exe, archive, doorway), tries))
    for (unit, target, start, _, _), done in zip(tries, crossed):
        print(unit, target, "from %d,%d" % tuple(start), "crossed" if done else "-")
    print("tries", len(tries), "crossed", sum(crossed))


if __name__ == "__main__":
    main()
