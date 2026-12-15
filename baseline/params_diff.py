#!/usr/bin/env python3
"""Compares the rebuilt crates' answers with the golden parameter table.

    params_diff.py <golden.tsv> <now.tsv>

Both files hold one answer per line, in the same order: family, parameter,
operation, input, output. Every line that differs has to fall under one of the
declared differences below. A difference that falls under none is printed and
the exit status is 1.
"""
import collections
import math
import sys


def number(text):
    try:
        return float(text.split(" ")[0])
    except ValueError:
        return None


def span(facts, key):
    low, high = facts[key]["range"].split("..=")
    return float(low), float(high)


WRITES = ("format", "compact", "format_normalized")
READS = ("parse", "parse_value")
PERCENT_CABLES = ("pitch_cv", "trig_in", "filter.cv")
GONE_FACTS = {
    "module": "which strip a rack parameter is drawn on belongs to the view",
    "unit": "the unit is a value with behaviour, not a tag to match on",
    "frame_based": "markers are their own family",
    "division": "the LFO division is a listed scale like any other",
    "taper": "the scale is part of the specification",
    "clearable": "PENDING: a capability of the address, decided in the model",
    "multiplicative_mod": "PENDING: a capability of the address, decided in the model",
    "automatable": "PENDING: for a mixer address, decided in the model",
}

# Each declared difference: a name, and whether a differing line falls under it.
# r = (family, parameter, operation, input, old, new); the first match wins.
DECLARED = [
    (
        "pending: the family is rebuilt with the model",
        lambda r, f: r[5] == "PENDING",
    ),
    (
        "markers are their own family, measured against a loaded sample",
        lambda r, f: r[0].startswith("module@"),
    ),
    (
        "a fact the rebuilt crates no longer keep",
        lambda r, f: r[2] == "fact"
        and r[5] == "GONE"
        and r[3] in GONE_FACTS
        and (r[3] != "automatable" or r[0] == "address"),
    ),
    (
        "a hint describes the unit; it no longer repeats the range in prose",
        lambda r, f: r[2] == "fact" and r[3] == "hint",
    ),
    (
        "both refuse",
        lambda r, f: r[4].startswith("ERR") and r[5].startswith("ERR"),
    ),
    (
        "a value or position that is not a finite number rests where the parameter rests",
        lambda r, f: r[2] in ("normalize", "denormalize", "format_normalized")
        and r[3] == "NaN",
    ),
    (
        "how a value no parameter can hold is written (not finite, or outside the range)",
        lambda r, f: r[2] in ("format", "compact")
        and (
            math.isnan(number(r[3]))
            or not span(f, r[:2])[0] <= number(r[3]) <= span(f, r[:2])[1]
        ),
    ),
    (
        "a whole number of semitones is written without a decimal",
        lambda r, f: r[:2] == ("module", "coarse_tune")
        and r[2] in WRITES
        and r[4].replace(".0 st", " st") == r[5],
    ),
    (
        "a length in steps reads a note fraction wherever it is typed (a gate refused 1/4)",
        lambda r, f: r[0] == "node"
        and r[1] == "notes_gate"
        and r[2] in READS
        and "/" in r[3]
        and r[4].startswith("ERR")
        and number(r[5]) is not None,
    ),
    (
        "steps are written with one decimal from ten up",
        lambda r, f: r[:2] == ("effect", "time")
        and r[2] in WRITES
        and r[4].endswith(" steps")
        and r[5].endswith(" steps"),
    ),
    (
        "a time of a second or more is written in seconds",
        lambda r, f: r[0] == "effect"
        and r[2] in WRITES
        and r[4].endswith(" ms")
        and r[5].endswith(" s"),
    ),
    (
        "a signed percentage writes zero as 0%",
        lambda r, f: r[2] in WRITES and r[4] == "+0%" and r[5] == "0%",
    ),
    (
        "a percentage to either side reads center and off as zero",
        lambda r, f: r[2] in READS
        and r[3] in ('"center"', '"off"')
        and r[4].startswith("ERR")
        and number(r[5]) in (0.0, 0.5),
    ),
    (
        "a bare whole number is a percentage everywhere (cable and mod-link depth read it as a ratio)",
        lambda r, f: r[2] == "parse"
        and (r[0] == "cable" or r[:2] == ("address", "mod_link"))
        and r[3].strip('"').lstrip("+-").isdigit()
        and not r[5].startswith("ERR")
        and math.isclose(number(r[5]), float(r[3].strip('"')) / 100.0, rel_tol=1e-6),
    ),
    (
        "a typed value outside the range is refused everywhere (mod-link depth clamped it)",
        lambda r, f: r[:3] == ("address", "mod_link", "parse")
        and not r[4].startswith("ERR")
        and r[5].startswith("ERR OutOfRange"),
    ),
    (
        "a zone's phase reset rests where a new zone has it, on",
        lambda r, f: r[:4] == ("zone", "phase_reset", "fact", "default")
        and (r[4], r[5]) == ("0.0", "1.0"),
    ),
    (
        "one reader for percentages: the nearest value, not one rounded twice",
        lambda r, f: r[2] == "parse"
        and number(r[4]) is not None
        and number(r[5]) is not None
        and math.isclose(number(r[4]), number(r[5]), rel_tol=1e-6),
    ),
]


def main(golden, now):
    old = [line.rstrip("\n").split("\t", 4) for line in open(golden)]
    new = [line.rstrip("\n").split("\t", 4) for line in open(now)]
    if len(old) != len(new):
        sys.exit(f"{len(old)} golden lines but {len(new)} answers")
    facts = collections.defaultdict(dict)
    for line in old:
        if line[2] == "fact":
            facts[(line[0], line[1])][line[3]] = line[4]

    same = 0
    declared = collections.OrderedDict((name, []) for name, _ in DECLARED)
    undeclared = []
    for a, b in zip(old, new):
        if a[:4] != b[:4]:
            sys.exit(f"the files fall out of step at {a[:4]} / {b[:4]}")
        if a[4] == b[4]:
            same += 1
            continue
        row = (a[0], a[1], a[2], a[3], a[4], b[4])
        for name, falls_under in DECLARED:
            if falls_under(row, facts):
                declared[name].append(row)
                break
        else:
            undeclared.append(row)

    print(f"{len(old)} lines: {same} the same, "
          f"{sum(map(len, declared.values()))} differ as declared, "
          f"{len(undeclared)} differ undeclared\n")
    for name, rows in declared.items():
        if not rows:
            continue
        families = collections.Counter(r[0] for r in rows)
        spread = ", ".join(f"{family} {count}" for family, count in sorted(families.items()))
        print(f"{len(rows):6d}  {name}\n        {spread}")
        r = rows[0]
        if r[5] not in ("PENDING", "GONE", "NO SAMPLE"):
            print(f"        e.g. {r[0]} {r[1]} {r[2]} {r[3]}: {r[4][:44]!r} -> {r[5][:44]!r}")
    if undeclared:
        print("\nUNDECLARED")
        for r in undeclared:
            print("  " + " | ".join(r))
        sys.exit(1)


if __name__ == "__main__":
    main(*sys.argv[1:3])
