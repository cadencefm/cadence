#!/usr/bin/env python3
"""Generate Fivefold Live's setup and performance key scripts and validate the project.

Fivefold Live (*Fivefold Current*) spans nine sections over 60 bars on the Unified
Musical Graph (136 BPM · D natural minor). `setup.keys.jsonl` enables playhead
follow and holds the opening `Seed` section on Vamp; `perform.keys.jsonl` opens
the Jam HUD (`;`), cues each section on bar boundaries (`cue_section`), unmutes
and releases clap builds (`Clap Build Eighths`, `Clap Build Sixteenths`) and the
`Two-bar Lift` noise riser (`set_node_mute`), lifts step 32 of `Harmonic Current`
(`set_curve_point`) and undoes it (`undo`), rides `M1 Acid Bite` (`live_value`),
and releases Vamp (`set_vamp`) into the `Afterglow` tail.

Run from the repository root:

    python3 examples/fivefold-live/compose.py --write-only
"""
import argparse
import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
BINARY = ROOT / "target/release/cadence"
SOURCE = HERE / "project.json"

HARMONIC_CURRENT_NODE = 76
CURRENT_AIR_NODE = 83
CLAP_BUILD_8_NODE = 101
CLAP_BUILD_16_NODE = 102
TWO_BAR_LIFT_NODE = 103
M1_ACID_BITE_NODE = 110
M2_AIR_BLOOM_NODE = 111

SEC_PULSE = 114
SEC_WEIGHT = 115
SEC_PRISM = 116
SEC_UNFOLD = 117
SEC_CURRENT = 118
SEC_CREST = 119
SEC_LANDING = 120
SEC_AFTERGLOW = 121


def setup_steps():
    return [
        {
            "label": "Enable Playhead Follow and arm Seed Vamp hold",
            "action": {"op": "set_follow", "enabled": True},
        },
        {
            "label": "Hold current section on Vamp until next cue",
            "action": {"op": "set_vamp", "enabled": True},
        },
    ]


def perform_steps():
    return [
        {
            "label": "Open Jam HUD and start Seed playback",
            "keys": [";", "Space"],
            "advance": "40 steps",
        },
        {
            "label": "Cue Pulse at end of Seed pass",
            "action": {"op": "cue_section", "section": SEC_PULSE},
            "advance": "64 steps",
        },
        {
            "label": "Cue Weight",
            "action": {"op": "cue_section", "section": SEC_WEIGHT},
            "advance": "96 steps",
        },
        {
            "label": "Launch Clap Build Eighths over Weight",
            "action": {"op": "set_node_mute", "node": CLAP_BUILD_8_NODE, "muted": False},
            "advance": "32 steps",
        },
        {
            "label": "Launch Clap Build Sixteenths & Two-bar Lift; cue Prism",
            "actions": [
                {"op": "set_node_mute", "node": CLAP_BUILD_16_NODE, "muted": False},
                {"op": "set_node_mute", "node": TWO_BAR_LIFT_NODE, "muted": False},
                {"op": "cue_section", "section": SEC_PRISM},
            ],
            "advance": "24 steps",
        },
        {
            "label": "Release builds as Prism drops",
            "actions": [
                {"op": "set_node_mute", "node": CLAP_BUILD_8_NODE, "muted": True},
                {"op": "set_node_mute", "node": CLAP_BUILD_16_NODE, "muted": True},
                {"op": "set_node_mute", "node": TWO_BAR_LIFT_NODE, "muted": True},
            ],
            "advance": "120 steps",
        },
        {
            "label": "Cue Unfold breakdown",
            "action": {"op": "cue_section", "section": SEC_UNFOLD},
            "advance": "56 steps",
        },
        {
            "label": "Live edit: lift Harmonic Current step 32 to +4 degrees",
            "action": {
                "op": "set_curve_point",
                "node": HARMONIC_CURRENT_NODE,
                "point": {"step_pos": 32.0, "value": 4.0, "shape": "hold"},
            },
            "advance": "72 steps",
        },
        {
            "label": "Cue Current",
            "action": {"op": "cue_section", "section": SEC_CURRENT},
            "advance": "56 steps",
        },
        {
            "label": "Drop Refracted Air for two bars",
            "action": {"op": "set_node_mute", "node": CURRENT_AIR_NODE, "muted": True},
            "advance": "32 steps",
        },
        {
            "label": "Restore Refracted Air",
            "action": {"op": "set_node_mute", "node": CURRENT_AIR_NODE, "muted": False},
            "advance": "40 steps",
        },
        {
            "label": "Cue Crest & ride M1 Acid Bite",
            "actions": [
                {"op": "cue_section", "section": SEC_CREST},
                {
                    "op": "live_value",
                    "target": {"kind": "node", "node": M1_ACID_BITE_NODE, "param": 0},
                    "norm": 0.92,
                },
            ],
            "advance": "56 steps",
        },
        {
            "label": "Undo Harmonic Current edit on the bar",
            "action": {"op": "undo"},
            "advance": "72 steps",
        },
        {
            "label": "Cue Landing & release live overrides",
            "actions": [
                {"op": "cue_section", "section": SEC_LANDING},
                {"op": "release_live_values"},
            ],
            "advance": "128 steps",
        },
        {
            "label": "Cue Afterglow & release Vamp",
            "actions": [
                {"op": "cue_section", "section": SEC_AFTERGLOW},
                {"op": "set_vamp", "enabled": False},
            ],
            "advance": "96 steps",
        },
        {
            "label": "Stop playback and close Jam HUD",
            "keys": ["Space", "Esc"],
        },
    ]


def write_jsonl(path: Path, steps):
    path.write_text("".join(json.dumps(step) + "\n" for step in steps))


def run(binary: Path, *args: str):
    result = subprocess.run([str(binary), *args], cwd=ROOT, capture_output=True, text=True)
    if result.returncode != 0:
        raise SystemExit(result.stdout + result.stderr)
    return result.stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=BINARY)
    parser.add_argument("--source", type=Path, default=SOURCE)
    parser.add_argument("--write-only", action="store_true")
    args = parser.parse_args()

    write_jsonl(HERE / "setup.keys.jsonl", setup_steps())
    write_jsonl(HERE / "perform.keys.jsonl", perform_steps())
    if args.write_only:
        print(f"Wrote {HERE / 'setup.keys.jsonl'} and {HERE / 'perform.keys.jsonl'}")
        return

    binary = args.binary.resolve()
    source = args.source.resolve()
    assert binary.is_file(), f"binary not found: {binary}"
    assert source.is_file(), f"source project not found: {source}"
    run(
        binary,
        "--project",
        str(source.relative_to(ROOT)),
        "--key-script",
        str((HERE / "setup.keys.jsonl").relative_to(ROOT)),
        "--check",
    )
    run(
        binary,
        "--project",
        str(source.relative_to(ROOT)),
        "--key-script",
        str((HERE / "perform.keys.jsonl").relative_to(ROOT)),
    )
    print(f"Verified {HERE / 'setup.keys.jsonl'} and {HERE / 'perform.keys.jsonl'}")


if __name__ == "__main__":
    main()
