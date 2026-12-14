#!/usr/bin/env python3
"""Compares compiled scores from the rebuilt crates with the golden score tables.

    scores_diff.py <golden directory> <now directory>

The golden directory holds one table per song (`.tsv` or `.tsv.gz`), and the now
directory the tables `baseline/tools/scores_now` wrote. Each table is one fact a
line; the two are compared line for line, a line as many times as it is there,
window by window, for the windows the now table holds. Every line on one side
only has to fall under one of the declared differences below. One that falls
under none is printed and the exit status is 1. A golden window or table that
nothing was written for is named as not compared.
"""
import collections
import gzip
import pathlib
import sys

GONE_HEAD = ("title", "meter", "root", "scale", "bars")

# Each declared difference: a name, and whether a line on one side only falls
# under it. A line is (side, fields), side being "golden" or "now".
DECLARED = [
    (
        "a score no longer carries the song's title, key, meter or bar count",
        lambda side, f: side == "golden" and f[1] == "head" and f[2] in GONE_HEAD,
    ),
    (
        "a live window carries where playback stops, and no end rule",
        lambda side, f: f[0].startswith(("live@", "take@")) and f[1:3] == ["head", "end"],
    ),
]


def lines(path):
    opener = gzip.open if path.suffix == ".gz" else open
    with opener(path, "rt") as table:
        return [line.rstrip("\n") for line in table]


def table(directory, name):
    for suffix in (".tsv", ".tsv.gz"):
        path = directory / (name + suffix)
        if path.exists():
            return lines(path)
    return None


def main():
    golden_dir, now_dir = (pathlib.Path(arg) for arg in sys.argv[1:3])
    undeclared = 0
    for now_path in sorted(now_dir.glob("*.tsv")):
        name = now_path.name.removesuffix(".tsv")
        golden = table(golden_dir, name)
        if golden is None:
            print(f"{name}: no golden table")
            undeclared += 1
            continue
        now = lines(now_path)
        windows = {line.split("\t", 1)[0] for line in now}
        unwritten = {line.split("\t", 1)[0] for line in golden} - windows
        golden = [line for line in golden if line.split("\t", 1)[0] in windows]
        left = collections.Counter(golden)
        right = collections.Counter(now)
        only = [("golden", line) for line in (left - right).elements()]
        only += [("now", line) for line in (right - left).elements()]
        counts = collections.Counter()
        loose = []
        for side, line in only:
            fields = line.split("\t")
            for reason, falls_under in DECLARED:
                if falls_under(side, fields):
                    counts[reason] += 1
                    break
            else:
                loose.append((side, line))
        same = sum((left & right).values())
        print(
            f"{name}: windows {sorted(windows)}: {same} lines the same, "
            f"{len(only) - len(loose)} differ as declared, {len(loose)} differ undeclared"
        )
        for reason, count in sorted(counts.items()):
            print(f"    {count:6d}  {reason}")
        if unwritten:
            print(f"    not compared: windows {sorted(unwritten)}")
        for side, line in loose[:40]:
            print(f"    {side:>6}: {line[:200]}")
        undeclared += len(loose)
    written = {path.name.removesuffix(".tsv") for path in now_dir.glob("*.tsv")}
    for golden_path in sorted(golden_dir.iterdir()):
        name = golden_path.name.removesuffix(".gz").removesuffix(".tsv")
        if name not in written:
            print(f"{name}: not compared, no table was written for it")
    sys.exit(1 if undeclared else 0)


main()
