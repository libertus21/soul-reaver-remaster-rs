"""How much of the game is done, from the list of docs/state.md.

    python -B tools/py/progress.py            print the table
    python -B tools/py/progress.py --write    put it in README.md
    python -B tools/py/progress.py --check    fail when README.md is behind

It reads this repository only, never the game.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
BEGIN, END = "<!-- progress -->", "<!-- /progress -->"


def areas(text):
    """The marks of each heading that has any."""
    found = []
    for line in text.splitlines():
        if line.startswith("## "):
            found.append((line[3:], []))
        elif mark := re.match(r"- \[([x~ ])\] ", line):
            found[-1][1].append(mark[1])
    return [area for area in found if area[1]]


def percent(marks):
    """Playable and 1:1, both rounded down."""
    whole, part = marks.count("x"), marks.count("~")
    return (2 * whole + part) * 50 // len(marks), whole * 100 // len(marks)


def bar(value):
    return "█" * (value // 10) + "░" * (10 - value // 10)


def table(found):
    every = [mark for _, marks in found for mark in marks]
    playable, same = percent(every)
    rows = [
        f"**Playable: {playable}%** `{bar(playable)}` · **1:1 with the original: {same}%** `{bar(same)}`",
        "",
        "| Part | Playable | | 1:1 | Done · with differences · missing |",
        "|---|---|---:|---:|---|",
    ]
    for name, marks in found:
        playable, same = percent(marks)
        anchor = re.sub(r"[^a-z0-9 -]", "", name.lower()).replace(" ", "-")
        counts = " · ".join(str(marks.count(mark)) for mark in "x~ ")
        rows.append(f"| [{name}](docs/state.md#{anchor}) | `{bar(playable)}` | {playable}% | {same}% | {counts} |")
    counts = " · ".join(str(every.count(mark)) for mark in "x~ ")
    rows.append(f"| **All {len(every)} lines** | | **{percent(every)[0]}%** | **{percent(every)[1]}%** | {counts} |")
    return "\n".join(rows)


def main():
    made = table(areas((ROOT / "docs/state.md").read_text(encoding="utf-8")))
    readme = ROOT / "README.md"
    if "--write" not in sys.argv and "--check" not in sys.argv:
        sys.stdout.reconfigure(encoding="utf-8")
        print(made)
        return
    old = readme.read_bytes().decode("utf-8")
    line = "\r\n" if "\r\n" in old else "\n"
    before, rest = old.split(BEGIN)
    after = rest.split(END)[1]
    new = before + line.join([BEGIN, *made.split("\n"), END]) + after
    if "--write" in sys.argv:
        readme.write_bytes(new.encode("utf-8"))
    elif new != old:
        sys.exit("README.md is behind docs/state.md: run it with --write")


main()
