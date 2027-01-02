"""Find how to push and roll a block to a place and a turn, by trying it in the game.

Usage (inside tools/py):
    python solve_blocks.py <the program> <BIGFILE.DAT> <work folder> <plan file>

The plan file names the unit where Raziel is and what to do, in order:
    start <unit>
    side <unit> x <less|more> <x>      he is in that unit there (optional)
    out <x> <y>                        he cannot stand there: a niche that the block closes (optional)
    buttons <unit> <+x> <-x> <+y> <-y> the button for each way, as the camera starts (optional)
    block <unit> <record> to <x> <y> <z> turn <z turn, or any>
    block <unit> <record> to <x> <y> <z> along <z turn>   its y axis on that line, either way
    step <unit> <record> <move|roll> <x way> <y way>    only this, with the others there
    wait <unit> <x> <y> <z> <script>       he stands there and does that: a scene ends, a lever

Every step is one short run of the game: it loads the saved game that the step before
left, puts Raziel beside the block, and moves it (pushed, pulled or to a side) or strikes
it, which rolls it. So the
game itself says which steps there are; nothing of its rules is copied here. That he can
walk to each side is NOT checked. The work folder keeps what was tried and the saved
games, `step_NN.txt`. Game data is only read.

The search takes the other blocks away. Where one must stay on its mark, to keep a door
open, write each move as a `step`.
"""
import heapq
import itertools
import json
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

SQUARE = 640
AXES = ((1, 0), (-1, 0), (0, 1), (0, -1))
# He stands this far from the middle of the block, and takes a few steps to face it.
STAND = {'move': 520, 'roll': 620}


def times(a, b):
    return tuple(tuple(sum(a[r][k] * b[k][c] for k in range(3)) for c in range(3)) for r in range(3))


def rolled(turn, axis):
    """The turn after a roll: its top goes ahead."""
    x, y = axis
    roll = ((0, 0, x), (0, 1, 0), (-x, 0, 0)) if x else ((1, 0, 0), (0, 0, y), (0, -y, 0))
    return times(roll, turn)


def turned(z):
    """A turn about the vertical, of 1024 to a quarter."""
    s, c = ((0, 1), (1, 0), (0, -1), (-1, 0))[round(z / 1024) % 4]
    return ((c, -s, 0), (s, c, 0), (0, 0, 1))


def placed_turn(angles):
    """The turn of a saved block: its angles about x, y and z."""
    x, y, z = (round(angle / 1024) % 4 for angle in angles)
    turn = turned(0)
    for part, count in ((rolled(turn, (0, -1)), x), (rolled(turn, (1, 0)), y), (turned(1024), z)):
        for _ in range(count):
            turn = times(turn, part)
    return turn


class Save:
    def __init__(self, text):
        self.lines = text.splitlines()

    def at(self, unit, slot):
        inside = False
        for index, line in enumerate(self.lines):
            if line.startswith('unit '):
                inside = line == f'unit {unit}'
            elif inside and line.startswith(f'thing {slot} '):
                return index
        raise KeyError((unit, slot))

    def place(self, block):
        return tuple(int(part) for part in self.lines[self.at(*block)].split()[2:5])

    def turn(self, block):
        return [int(part) for part in self.lines[self.at(*block)].split()[5:8]]

    def moved(self, block, place):
        lines = list(self.lines)
        index = self.at(*block)
        parts = lines[index].split()
        parts[2:5] = map(str, place)
        lines[index] = ' '.join(parts)
        return Save('\n'.join(lines))

    def text(self):
        return '\n'.join(self.lines) + '\n'


class Game:
    def __init__(self, exe, data, folder, start, sides, buttons):
        self.exe, self.data, self.folder, self.start, self.sides = exe, data, folder, start, sides
        self.buttons, self.runs, self.names = buttons, 0, itertools.count()

    def run(self, unit, at, script, save=None):
        self.runs += 1
        name = os.path.join(self.folder, f'run_{next(self.names)}')
        ticks = sum(int(part.split(':')[1]) for part in script.split(','))
        command = [self.exe, '--play', '--headless', '--ticks', str(ticks), '--bigfile', self.data, '--unit', unit,
                   '--player-pos', ' ' + ','.join(map(str, at)), '--input-script', script, '--write-save', name + '_out.txt']
        if save:
            with open(name + '_in.txt', 'w', newline='\n') as file:
                file.write(save.text())
            command += ['--load-save', name + '_in.txt']
        try:
            out = subprocess.run(command, capture_output=True, text=True, errors='replace', timeout=60, stdin=subprocess.DEVNULL).stdout
            with open(name + '_out.txt') as file:
                after = Save(file.read())
        finally:
            for end in ('_in.txt', '_out.txt'):
                if os.path.exists(name + end):
                    os.remove(name + end)
        moved = [line for line in out.splitlines() if line.startswith('movement ')]
        end = moved[0].split(' end=')[1].split()[0] if moved else '0,0,0'
        return after, tuple(int(part) for part in end.split(',')), out

    def unit(self, x):
        return next((unit for unit, less, edge in self.sides if (x < edge) == less), self.start)

    def step(self, save, block, kind, axis):
        """One step of the block along `axis`, and the side he does it from, or None."""
        x, y, z = save.place(block)
        ahead, behind = axis, (-axis[0], -axis[1])
        across = [(axis[1], axis[0]), (-axis[1], -axis[0])]
        for side in [behind] + ([ahead] + across if kind == 'move' else []):
            at = (x + side[0] * STAND[kind], y + side[1] * STAND[kind], z + 5)
            if any(max(abs(at[0] - out[0]), abs(at[1] - out[1])) < SQUARE // 2 for out in self.outs):
                continue
            unit = self.unit(at[0])
            ways = self.buttons.get(unit)
            # Without buttons he goes toward a point of the level, whatever the camera does.
            face, way = (ways[to] if ways else f'{at[0] + 3000 * to[0]}/{at[1] + 3000 * to[1]}' for to in ((-side[0], -side[1]), axis))
            hands = f'action:130,action+{way}:12,action:110' if kind == 'move' else 'action:4,wait:148'
            after, _, _ = self.run(unit, at, f'wait:20,{face}:16,wait:6,{hands},wait:70', save)
            # A blow from too near only pushes: then it has not turned.
            if after.place(block) != (x, y, z) and (kind == 'move' or after.turn(block) != save.turn(block)):
                return after, side
        return None

def wanted(how, turn):
    """Whether a turn is the one of a plan's line."""
    if turn == 'any':
        return lambda now: True
    goal = turned(int(turn))
    if how == 'turn':
        return lambda now: now == goal
    return lambda now: all(abs(row[1]) == abs(want[1]) for row, want in zip(now, goal))


def solve(game, save, block, goal, turn, tried, banned, pool):
    """The steps to `goal`, with a turn for which `turn` is true. `tried` keeps where each step ends when no other block is
    near, and `banned` has those that another block stops."""
    base = save.place(block)
    alone = save
    for other in game.blocks:
        if other != block:
            alone = alone.moved(other, (alone.place(other)[0], 90000, 0))

    def far(at):
        return (abs(at[0] - goal[0]) + abs(at[1] - goal[1])) // SQUARE

    def edges(at):
        ways = {f'{at} {kind} {axis}': (kind, axis) for kind in ('move', 'roll') for axis in AXES}
        missing = [name for name in ways if name not in tried]
        here = alone.moved(block, at)
        for name, after in zip(missing, pool.map(lambda name: game.step(here, block, *ways[name]), missing)):
            tried[name] = after and after[0].place(block)
        return [(*way, tuple(tried[name])) for name, way in ways.items() if tried[name] and (at, *way) not in banned]

    start = (base, placed_turn(save.turn(block)))
    best, queue, known = {start: 0}, [(far(base), 0, start, [])], {}
    while queue:
        _, cost, (at, now), steps = heapq.heappop(queue)
        if all(abs(a - b) <= 2 for a, b in zip(at, goal)) and turn(now):
            return steps
        if cost > best[at, now]:
            continue
        if at not in known:
            known[at] = edges(at)
        for kind, axis, to in known[at]:
            then = (to, rolled(now, axis) if kind == 'roll' else now)
            if cost + 1 < best.get(then, 1 << 30):
                best[then] = cost + 1
                heapq.heappush(queue, (cost + 1 + far(to), cost + 1, then, steps + [(kind, axis, to)]))
    print(f'  no way: {len(known)} places seen', sorted(known))
    return None


def write(folder, number, save, line):
    with open(os.path.join(folder, f'step_{number:02}.txt'), 'w', newline='\n') as file:
        file.write(save.text())
    print(f'  {number:3} {line}', flush=True)


def carry_out(game, save, block, steps, folder, count):
    """Do the steps one after another: the game then, how many were done, and the one
    that did not work."""
    first, done = save, []
    for kind, axis, to in steps:
        at = save.place(block)
        after, side = game.step(save, block, kind, axis) or (None, None)
        if after is None or after.place(block) != to:
            return first, 0, (at, kind, axis)
        save = after
        done.append((save, f'{kind} {axis} from {side} -> {to} turned {save.turn(block)}'))
    for number, (after, line) in enumerate(done, count + 1):
        write(folder, number, after, line)
    return save, len(done), None


def main(argv):
    if len(argv) != 5:
        sys.exit(__doc__)
    exe, data, folder, plan = argv[1:]
    lines = [line.split() for line in open(plan) if line.strip()]
    start = next(line[1] for line in lines if line[0] == 'start')
    sides = [(line[1], line[3] == 'less', int(line[4])) for line in lines if line[0] == 'side']
    blocks = [((line[1], int(line[2])), line) for line in lines if line[0] in ('block', 'step', 'wait')]
    buttons = {line[1]: dict(zip(AXES, line[2:6])) for line in lines if line[0] == 'buttons'}
    game = Game(exe, data, folder, start, sides, buttons)
    game.outs = [tuple(map(int, line[1:3])) for line in lines if line[0] == 'out']
    game.blocks = sorted({block for block, line in blocks if line[0] != 'wait'})
    notes = os.path.join(folder, 'tried.json')
    tried = json.load(open(notes)) if os.path.exists(notes) else {}
    first = os.path.join(folder, 'step_00.txt')
    save = Save(open(first).read())
    count = 0
    with ThreadPoolExecutor(6) as pool:
        for block, line in blocks:
            if line[0] == 'wait':
                save, end, _ = game.run(line[1], line[2:5], line[5], save)
                count += 1
                write(folder, count, save, f'{line[5]} -> {end}')
                continue
            print(block, save.place(block), '->', *line[3:], flush=True)
            if line[0] == 'step':
                kind, axis = line[3], (int(line[4]), int(line[5]))
                after, side = game.step(save, block, kind, axis) or sys.exit('it does not move')
                save, count = after, count + 1
                write(folder, count, save, f'{kind} {axis} from {side} -> {save.place(block)} turned {save.turn(block)}')
                continue
            goal, turn = tuple(map(int, line[4:7])), wanted(line[7], line[8])
            banned = set()
            while True:
                try:
                    steps = solve(game, save, block, goal, turn, tried, banned, pool)
                finally:
                    with open(notes, 'w') as file:
                        json.dump(tried, file)
                if steps is None:
                    sys.exit(f'{block}: no way found')
                save, done, wrong = carry_out(game, save, block, steps, folder, count)
                count += done
                if wrong is None:
                    break
                print('  stopped by something:', wrong, flush=True)
                banned.add(wrong)
    print(f'done: {count} steps, {game.runs} runs')


if __name__ == '__main__':
    main(sys.argv)
