#!/usr/bin/env python3
"""Behaviour inventory of the reference tree: the closed sets a rebuild must
still offer. Names come from the binary where it can list them, otherwise
from the enum that defines the set. Writes Markdown for the ledger."""
import pathlib, re, subprocess, sys, collections

repo, data, out = map(pathlib.Path, sys.argv[1:4])

def enum_variants(name):
    hit = subprocess.run(["rg", "-l", rf"pub(\([a-z:_ ]+\))? enum {name}\b", "crates", "src"],
                         capture_output=True, text=True, cwd=repo).stdout.split()
    if not hit:
        return [], None
    text = (repo / hit[0]).read_text()
    start = re.search(r"pub(?:\([a-z:_ ]+\))? enum " + name + r"\b[^{]*\{", text).end()
    depth, i = 1, start
    while depth:
        depth += (text[i] == "{") - (text[i] == "}"); i += 1
    names, depth = [], 0
    for line in text[start:i - 1].splitlines():
        s = line.strip()
        m = re.match(r"[A-Z][A-Za-z0-9]*", s)
        if depth == 0 and m and not s.startswith("//"):
            names.append(m.group(0))
        depth += line.count("{") + line.count("(") - line.count("}") - line.count(")")
    return names, hit[0]

wire = (data / "wire-actions.txt").read_text().split()
flags = sorted(set(re.findall(r"^\s+(?:-[a-zA-Z], )?(--[a-z][a-z0-9-]*)", (data / "cli-help.txt").read_text(), re.M)))
ctl = re.findall(r"^  ([a-z]+)\s{2,}", (data / "ctl-help.txt").read_text(), re.M)
tests = [l.rsplit(": ", 1)[0] for l in (data / "tests.txt").read_text().splitlines()]

sets = []  # (what, names, source, check after the rebuild)
def add(what, names, source, check):
    sets.append((what, names, source, check))

add("Wire actions", wire, "listed by the binary (reply to an unknown action)",
    "Names are free to change. Each maps to a command, an authoring call or a stated removal; the example scripts are rewritten and replayed")
for name, what, check in [
    ("StudioCommand", "Palette and key commands", "One identity each in the new catalog, or a stated merge; same keys give the same result side by side"),
    ("RadialCommand", "Radial commands", "Merged into the same catalog; each radial offers the same choices for the same target"),
    ("TransportCommand", "Transport commands", "Merged into the same catalog"),
    ("DeckKind", "Lenses", "One lens module each; screenshots at 85, 100 and 150 percent in three themes; workflows driven by hand"),
    ("ActiveOverlay", "Overlays", "One overlay each, built from shared parts; keys and pointer driven side by side"),
    ("WorkspacePreset", "Layout presets", "Same tiles in the same places"),
    ("WorkflowKind", "Creation forms", "Each form creates the same project content"),
    ("ModuleKind", "Voice modules", "Audio reference; the module contract matrix"),
    ("EffectKind", "Insert effects", "Audio reference; the effect contract matrix"),
    ("TransformOp", "Material transforms", "Audio reference; evaluator tests"),
    ("Edit", "Primitive edits", "Model tests; take journals replay to identical audio"),
]:
    names, src = enum_variants(name)
    add(what, names, f"`{name}` in `{src}`", check)
add("Command-line flags", flags, "`cadence --help`", "Same flags, same outputs for check, render, stems, kit render, import and recover")
add("Control subcommands", ctl, "`cadence ctl --help`", "Same subcommands over the new protocol")

lines = ["## Behaviour inventory\n",
         "The closed sets of the reference tree at `191bc75b`. A rebuild offers every member or the ledger says why not. Mapping each member to the oracle that pins it is not done yet.\n",
         "| Set | Members | Listed from | Checked after the rebuild by |", "|---|---|---|---|"]
for what, names, source, check in sets:
    lines.append(f"| {what} | {len(names)} | {source} | {check} |")
lines.append("")
by_suite = collections.Counter(t.split("::")[0] for t in tests)
lines.append(f"**Existing tests:** {len(tests)} listed by the test binaries. They follow the code: a test that encodes the old shape is rewritten against the new interface, and the behaviour it pinned stays pinned.\n")
lines.append("<details><summary>Tests by top-level module</summary>\n")
lines.append("| Module | Tests |\n|---|---|")
for suite, n in by_suite.most_common():
    lines.append(f"| `{suite}` | {n} |")
lines.append("\n</details>\n")
for what, names, _, _ in sets:
    lines.append(f"<details><summary>{what} ({len(names)})</summary>\n\n" + ", ".join(f"`{n}`" for n in names) + "\n\n</details>\n")
out.write_text("\n".join(lines) + "\n")
print({what: len(names) for what, names, _, _ in sets}, "tests", len(tests))
