"""Count what the event scripts of the levels read and do, by object.

Usage (inside tools/py, without -I, because it imports another script):
    python event_attributes.py <BIGFILE.DAT> [unit]

Walks the scripts of every unit (docs/notes/event-script.md, event-decode.md).
For each attribute it prints how often it is read in a condition, set to a value
or applied, in how many units, and the objects it is used on most. With a unit
it prints that unit's scripts as text instead, with the unit before what is
of another one (`gasrm1:event 1`), and where each of several objects of one name
is and how it is turned, by the number they have in the text (`marker#4205`); `or` ends a slot that has no
action, which runs the next one there is. Read-only.
"""
import collections
import struct
import sys

from level_params import placed, units

SCRIPTS = 0xDC
RECORD_ID = 0x14
RECORD_TURN = 0x18
KINDS = {1: 'Instance', 2: 'SubList', 3: 'Event', 4: 'TGroup', 5: 'Ins1', 6: 'Signal', 7: 'VmObject'}
INLINE = {('Instance', 0x7E): 1, ('Game', 0x31): 1, ('Game', 0x4A): 2, ('Game', 0x5A): 2, ('Game', 0xA2): 4,
          ('Spline', 0x1F): 2, ('Camera', 0x5D): 2, ('Camera', 0x69): 1, ('Event', 3): 1, ('TGroup', 0x2C): 2,
          ('TGroup', 0x2E): 2, ('TGroup', 0x2D): 1, ('TGroup', 0x2F): 1,
          ('Sound', 0x7F): 2, ('Sound', 0x80): 2, ('Place', 0x17): 1, ('Place', 0x18): 2, ('Place', 0x19): 3}
PARTS = {('Game', 0x42): 'Camera', ('Instance', 0x0C): 'Spline', ('Instance', 0x1D): 'Animate',
         ('Instance', 5): 'Place', ('Instance', 0x21): 'AnimateTexture', ('Instance', 0x7E): 'Sound'}
COMPARE = {4: '==', 0x17: '!=', 0x20: '&'}
MATH = {0xD: '+', 0xE: '-', 0xF: '*', 0x10: '/', 0x13: '>', 0x14: '>=', 0x15: '<', 0x16: '<=', 0x18: '%'}


UNIT_ID = 0x3E * 4


class Scripts:
    def __init__(self, region, units={}):
        """`units` gives the names of the units by their ids."""
        self.region = region
        self.units = units
        self.names = {}
        for name, record in placed(region):
            self.names[struct.unpack_from('<I', region, record + RECORD_ID)[0]] = name
        self.shared = {}
        if units:
            count = collections.Counter(self.names.values())
            for name, record in placed(region):
                number = struct.unpack_from('<I', region, record + RECORD_ID)[0]
                if count[name] > 1:
                    self.names[number] = '%s#%d' % (name, number)
                    self.shared[self.names[number]] = struct.unpack_from('<7h', region, record + RECORD_TURN)

    def word(self, at):
        return struct.unpack_from('<I', self.region, at)[0]

    def half(self, at):
        return struct.unpack_from('<h', self.region, at)[0]

    def signals(self):
        """Yield (control, id, [(condition record, action record)], object table)."""
        table = self.word(SCRIPTS)
        for index in range(self.word(table) if table else 0):
            signal = self.word(table + 4 + 4 * index)
            conditions, actions = self.word(signal + 0x14), self.word(signal + 0x18)
            slots = [(conditions and self.word(conditions + 4 * slot), actions and self.word(actions + 4 * slot))
                     for slot in range(self.region[signal + 4])]
            yield self.half(signal), self.half(signal + 2), slots, self.word(signal + 0x10)

    def thing(self, table, index):
        """The kind and the name of an object that a script names."""
        at = self.word(table + 4 * index)
        kind = KINDS.get(self.half(at), '?')
        if kind == 'Instance':
            return kind, self.names.get(self.word(at + 8), 'object %d' % self.word(at + 8))
        unit = self.units.get(self.word(at + 4), '')
        if kind == 'Ins1':
            return kind, 'unit %s' % (unit or index)
        other = '%s:' % unit if unit and self.word(at + 4) != self.word(UNIT_ID) else ''
        if kind in ('Event', 'Signal'):
            return kind, '%s%s %d' % (other, kind.lower(), self.half(at + 2))
        if kind == 'TGroup':
            return kind, '%sgroup %d' % (other, self.half(at + 2))
        if kind == 'VmObject':
            return kind, 'vertices %s' % self.region[at + 8:at + 24].split(b'\0')[0].decode('ascii', 'replace')
        if kind == 'SubList':
            name = self.word(at + 8)
            return kind, 'any %s' % self.region[name:name + 16].split(b'\0')[0].split(b'?')[0].decode('ascii', 'replace')
        return kind, '%s %d' % (kind.lower(), index)

    def run(self, record, table):
        """Yield (what, kind, object, attribute, text) for every use of an attribute."""
        at, left = self.word(record + 4), self.word(record) & 0xFFFF
        end, stack = at + 2 * left, []
        while at < end:
            op = self.half(at)
            at += 2
            if op in (1, 2, 0xC, 0x1E):
                value = self.half(at)
                at += 2
            if op == 1:
                kind, name = self.thing(table, value)
                stack.append((kind, name, None, name))
            elif op == 0xC:
                stack.append(('Number', '', None, str(value)))
            elif op == 0x1E:
                stack.append(('List', 'list', None, 'list %d' % value))
            elif op == 0x1C:
                stack.append(('Game', 'game', None, 'game'))
            elif op == 0x1D:
                stack.append(('Instance', 'player', None, 'player'))
            elif op == 2:
                kind, name, before, text = stack.pop() if stack else ('?', '?', None, '?')
                count = INLINE.get((kind, value), 0)
                extra = ','.join(str(self.half(at + 2 * index)) for index in range(count))
                at += 2 * count
                text = '%s.%02X%s' % (text, value, '(%s)' % extra if extra else '')
                part = PARTS.get((kind, value))
                stack.append((part, name, None, text) if part else (kind, name, value, text))
            elif op == 3 and len(stack) > 1:
                value, target = stack.pop(), stack.pop()
                yield 'set', target[0], target[1], target[2], '%s = %s' % (target[3], value[3])
                if value[2] is not None:
                    yield 'read', value[0], value[1], value[2], None
            elif (op in COMPARE or op in MATH) and len(stack) > 1:
                right, left_side = stack.pop(), stack.pop()
                for side in (left_side, right):
                    if side[2] is not None:
                        yield 'read', side[0], side[1], side[2], None
                sign = COMPARE.get(op) or MATH.get(op)
                stack.append(('Number', '', None, '(%s %s %s)' % (left_side[3], sign, right[3])))
            elif op in (5, 6, 8, 0xB, 0x19, 0x1A, 0x1B) and stack:
                kind, name, attribute, text = stack.pop()
                yield ('test' if attribute is None else 'do'), kind, name, attribute, text
            elif op in (7, 9, 0xA):
                for kind, name, attribute, text in stack:
                    yield ('test' if attribute is None else 'do'), kind, name, attribute, text
                return


def is_or(slots, slot):
    """Whether the slot only asks, and an action of a later one answers."""
    condition, action = slots[slot]
    return bool(condition and not action and any(later for _, later in slots[slot + 1:]))


def listing(scripts):
    for name, numbers in sorted(scripts.shared.items()):
        print('%s at %d,%d,%d turned %d,%d,%d' % ((name,) + numbers[4:] + numbers[:3]))
    for control, number, slots, table in scripts.signals():
        print('signal %d control %d' % (number, control))
        for slot, (condition, action) in enumerate(slots):
            for label, record in (('if', condition), ('do', action)):
                if record:
                    for _, _, _, _, text in scripts.run(record, table):
                        if text:
                            print('  %d %s %s' % (slot, label, text))
            if is_or(slots, slot):
                print('  %d or' % slot)


def main(argv):
    if len(argv) not in (2, 3):
        print(__doc__)
        return 1
    uses, where, objects = collections.Counter(), collections.defaultdict(set), collections.defaultdict(collections.Counter)
    failed = total = ors = 0
    with_ors = set()
    every = list(units(argv[1]))
    ids = {struct.unpack_from('<I', region, UNIT_ID)[0]: name for name, region in every if len(region) >= UNIT_ID + 4}
    for name, region in every:
        if len(argv) == 3 and name.lower() != argv[2].lower():
            continue
        scripts = Scripts(region, ids if len(argv) == 3 else {})
        try:
            if len(argv) == 3:
                listing(scripts)
                return 0
            for _, _, slots, table in scripts.signals():
                for slot, (condition, action) in enumerate(slots):
                    if is_or(slots, slot):
                        ors += 1
                        with_ors.add(name)
                    for is_condition, record in ((True, condition), (False, action)):
                        if not record:
                            continue
                        total += 1
                        for what, kind, thing, attribute, _ in scripts.run(record, table):
                            if attribute is None:
                                continue
                            key = kind, attribute
                            uses[key, 'read' if what == 'do' and is_condition else what] += 1
                            where[key].add(name)
                            objects[key][thing] += 1
        except (struct.error, IndexError):
            failed += 1
    print('%d records, %d units failed' % (total, failed))
    print('%d slots without an action before one that has it, in %d units' % (ors, len(with_ors)))
    print('%-16s %5s %5s %5s %5s  used on' % ('attribute', 'read', 'set', 'do', 'units'))
    for key in sorted(where, key=lambda key: -len(where[key])):
        counts = [uses[key, what] for what in ('read', 'set', 'do')]
        top = ', '.join('%s %d' % item for item in objects[key].most_common(7))
        print('%-16s %5d %5d %5d %5d  %s' % (('%s.%02X' % key,) + tuple(counts) + (len(where[key]), top)))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
