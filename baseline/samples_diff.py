#!/usr/bin/env python3
"""Compares what the rebuilt audio codec does with the golden samples table.

    samples_diff.py <golden.tsv> <now.tsv> <sample-cases.tsv>

Both tables hold one fact per line: what it is about, the kind of fact, its
fields. Every line that differs, or is in one table alone, has to fall under
one of the declared differences below. A difference that falls under none is
printed and the exit status is 1.
"""
import collections
import math
import sys


def facts(path):
    table = collections.OrderedDict()
    for line in open(path, encoding="utf-8").read().split("\n"):
        if not line:
            continue
        fields = line.split("\t")
        key = tuple(fields[:3]) if fields[1].endswith("-slice") else tuple(fields[:2])
        table[key] = fields
    return table


def cases(path):
    """Each made-up sample's key and tuning, as the case table gives them."""
    stated = {}
    for line in open(path, encoding="utf-8").read().split("\n"):
        if line and not line.startswith("#"):
            fields = line.split("\t")
            stated["case:" + fields[0]] = (fields[2], fields[4], float(fields[5]))
    return stated


def none_for_all(fields):
    swap = {"keys=0..127": "keys=-", "velocities=0..127": "velocities=-"}
    return [swap.get(field, field) for field in fields]


def far_from_its_key(case):
    """Stated with a key and tuned more than half a semitone from it."""
    _, root, fine = case
    return root != "-" and math.isfinite(fine) and abs(fine) > 50.0


def whole_semitone(case):
    _, root, fine = case
    return root != "-" and math.isfinite(fine) and abs(fine) >= 100.0


def unfine(fields):
    return [f for f in fields if not f.startswith("fine=")]


# Each declared difference: a name, and whether a differing fact falls under it.
# about and kind name the fact; old and new are its fields in each table, None
# where a table does not have it; case is the made-up sample it is about, if any.
DECLARED = [
    (
        "a WAV is written at any rate a sample is read at (4 kHz to 8 kHz was refused)",
        lambda about, kind, old, new, case: case is not None
        and 4000 <= int(case[0]) < 8000
        and (old is None or old[2:] == ["refused"]),
    ),
    (
        "a file that gives every key, or every velocity, states none",
        lambda about, kind, old, new, case: kind.endswith("-stated")
        and old is not None
        and new is not None
        and none_for_all(old) == new,
    ),
    (
        "tuned more than half a semitone from its key, a sample is given in `inst` as the key it is nearest",
        lambda about, kind, old, new, case: kind in ("encoded", "restated")
        and case is not None
        and far_from_its_key(case)
        and old is not None
        and new is not None
        and old[2] == new[2],
    ),
    (
        "a sample a whole semitone from its key reads back as the next key (it read back half a semitone past it)",
        lambda about, kind, old, new, case: kind.endswith("-stated")
        and case is not None
        and whole_semitone(case)
        and old is not None
        and new is not None
        and unfine(none_for_all(old)) == unfine(new)
        and "fine=0.0" in new
        and ("fine=50.0" in old or "fine=-50.0" in old),
    ),
    (
        "a file is restated with each chunk where it was, so a `smpl` before the audio stays there (it was moved after it)",
        lambda about, kind, old, new, case: kind in ("restated", "restated-as")
        and about.startswith("file:")
        and old is not None
        and new is not None
        and old[2] == new[2],
    ),
]


def main():
    golden, now, stated = facts(sys.argv[1]), facts(sys.argv[2]), cases(sys.argv[3])
    same, counts, loose = 0, collections.Counter(), []
    for key in list(golden) + [key for key in now if key not in golden]:
        old, new = golden.get(key), now.get(key)
        if old == new:
            same += 1
            continue
        about, kind = key[0], key[1]
        for reason, falls_under in DECLARED:
            if falls_under(about, kind, old, new, stated.get(about)):
                counts[reason] += 1
                break
        else:
            loose.append((old, new))
    declared = sum(counts.values())
    print(
        f"{len(golden)} golden facts, {len(now)} now: {same} the same, "
        f"{declared} differ as declared, {len(loose)} differ undeclared"
    )
    for reason, count in sorted(counts.items()):
        print(f"    {count:6d}  {reason}")
    for old, new in loose[:60]:
        print("    golden:", "\t".join(old)[:200] if old else "-")
        print("       now:", "\t".join(new)[:200] if new else "-")
    sys.exit(1 if loose else 0)


main()
