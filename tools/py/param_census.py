"""Census of the per-instance parameter lists over the whole archive.

Usage:
    python -I param_census.py <BIGFILE.DAT>

For every command: uses, the names that carry it and the most common argument
lists, plus how many lists fail to terminate (0 on the shipped archive). This
is the script that established the list encoding; the Rust equivalent is
`--param-census`. Read-only.
"""
import collections
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from level_params import params, placed, units  # noqa: E402


def main(argv):
    if len(argv) != 2:
        print(__doc__)
        return 1
    kinds = collections.Counter()
    uses = collections.Counter()
    names = collections.defaultdict(set)
    values = collections.defaultdict(collections.Counter)
    for _, region in units(argv[1]):
        for name, record in placed(region):
            decoded = params(region, record)
            if decoded is None:
                kinds['unterminated'] += 1
                continue
            kinds['list' if decoded else 'null'] += 1
            for command, args in decoded:
                uses[command] += 1
                names[command].add(name.lower())
                values[command][args] += 1
    print('records null=%d list=%d unterminated=%d' % (kinds['null'], kinds['list'], kinds['unterminated']))
    for command in sorted(uses):
        top = ' '.join('[%s]x%d' % (','.join(map(str, a)), n) for a, n in values[command].most_common(8))
        print('command %d uses=%d names=%s values=%s' % (command, uses[command], ','.join(sorted(names[command])), top))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
