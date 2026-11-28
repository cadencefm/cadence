#!/usr/bin/env python3
"""
Flatten variable-tempo Standard MIDI Files (SMF) onto a constant BPM using `mido`.

Preserves musical tick positions (bars/beats/subdivisions), strips variable
`set_tempo` meta-events, writes a single constant `set_tempo` event at tick 0,
and optionally merges multi-voice tracks into one clean note track per file.

Examples:
    uv run scripts/flatten_midi.py --bpm 136.0 input.mid output.mid
    uv run scripts/flatten_midi.py --bpm 136.0 --merge-tracks --in-dir stems/ --out-dir midi/
"""

from __future__ import annotations

import argparse
import re
from pathlib import Path

import mido


def slugify_stem_name(stem: str, strip_prefix: str | None = None) -> str:
    """Convert e.g. 'First Light (Lead Vocal)' -> 'lead-vocal'."""
    name = stem.strip()
    if strip_prefix and name.lower().startswith(strip_prefix.lower()):
        name = name[len(strip_prefix) :].strip()
    # Unwrap parenthesized stem labels like "(Lead Vocal)" -> "Lead Vocal"
    m = re.fullmatch(r"\((.+)\)", name)
    if m:
        name = m.group(1).strip()
    slug = re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")
    return slug or "track"


def flatten_midi_file(
    src: Path,
    dst: Path,
    bpm: float,
    *,
    merge_tracks: bool = True,
    target_tpb: int | None = None,
    track_name: str | None = None,
) -> dict:
    """Rewrite `src` to `dst` at a single constant `bpm`, preserving musical ticks."""
    mid = mido.MidiFile(str(src))
    tpb = target_tpb or mid.ticks_per_beat
    tick_scale = tpb / float(mid.ticks_per_beat)

    # Collect absolute-tick events per source track, stripping variable tempo changes.
    collected_tracks: list[tuple[str, list[tuple[int, mido.Message | mido.MetaMessage]]]] = []
    time_sig: mido.MetaMessage | None = None
    key_sig: mido.MetaMessage | None = None
    orig_tempo_count = 0

    for ti, track in enumerate(mid.tracks):
        abs_tick = 0
        tname = ""
        events: list[tuple[int, mido.Message | mido.MetaMessage]] = []
        for msg in track:
            abs_tick += msg.time
            scaled_tick = int(round(abs_tick * tick_scale))
            if msg.is_meta:
                if msg.type == "set_tempo":
                    orig_tempo_count += 1
                    continue
                if msg.type == "end_of_track":
                    continue
                if msg.type == "track_name":
                    tname = msg.name
                    continue
                if msg.type == "time_signature":
                    if time_sig is None:
                        time_sig = msg.copy(time=0)
                    continue
                if msg.type == "key_signature":
                    if key_sig is None:
                        key_sig = msg.copy(time=0)
                    continue
                continue
            if msg.type in ("note_on", "note_off", "control_change", "program_change", "pitchwheel"):
                events.append((scaled_tick, msg.copy(time=0)))
        if events:
            collected_tracks.append((tname or f"Track {ti}", events))

    out = mido.MidiFile(type=1, ticks_per_beat=tpb)
    tempo_us = mido.bpm2tempo(bpm)

    # Track 0: clean conductor track with single constant tempo + time/key signature.
    conductor = mido.MidiTrack()
    conductor.append(mido.MetaMessage("track_name", name=track_name or src.stem, time=0))
    if time_sig is not None:
        conductor.append(time_sig)
    else:
        conductor.append(mido.MetaMessage("time_signature", numerator=4, denominator=4, time=0))
    if key_sig is not None:
        conductor.append(key_sig)
    conductor.append(mido.MetaMessage("set_tempo", tempo=tempo_us, time=0))
    conductor.append(mido.MetaMessage("end_of_track", time=0))
    out.tracks.append(conductor)

    def sort_key(item: tuple[int, mido.Message | mido.MetaMessage]) -> tuple[int, int, int]:
        tick, msg = item
        # Place note_off before note_on at identical ticks to prevent overlapping re-triggers.
        if msg.type == "note_off" or (msg.type == "note_on" and msg.velocity == 0):
            prio = 0
        elif msg.type == "program_change":
            prio = 1
        elif msg.type == "control_change":
            prio = 2
        elif msg.type == "note_on":
            prio = 3
        else:
            prio = 4
        note_num = getattr(msg, "note", 0)
        return (tick, prio, note_num)

    def build_track(name: str, events: list[tuple[int, mido.Message | mido.MetaMessage]]) -> mido.MidiTrack:
        tr = mido.MidiTrack()
        tr.append(mido.MetaMessage("track_name", name=name, time=0))
        sorted_ev = sorted(events, key=sort_key)
        # Normalize channel & prevent identical-note active overlap when merging multi-track splits.
        active_notes: set[tuple[int, int]] = set()
        last_tick = 0
        for tick, msg in sorted_ev:
            if msg.type == "note_on" and msg.velocity > 0:
                key = (msg.channel, msg.note)
                if key in active_notes:
                    # Emit immediate note_off before re-triggering the same pitch on the same channel.
                    dt = max(0, tick - last_tick)
                    tr.append(mido.Message("note_off", channel=msg.channel, note=msg.note, velocity=0, time=dt))
                    last_tick = tick
                active_notes.add(key)
            elif msg.type == "note_off" or (msg.type == "note_on" and msg.velocity == 0):
                key = (msg.channel, msg.note)
                if key not in active_notes:
                    continue
                active_notes.discard(key)
            dt = max(0, tick - last_tick)
            tr.append(msg.copy(time=dt))
            last_tick = tick
        # Close any dangling notes cleanly.
        for ch, note in sorted(active_notes):
            tr.append(mido.Message("note_off", channel=ch, note=note, velocity=0, time=0))
        tr.append(mido.MetaMessage("end_of_track", time=0))
        return tr

    total_notes = 0
    if merge_tracks:
        merged: list[tuple[int, mido.Message | mido.MetaMessage]] = []
        for _, evs in collected_tracks:
            for tick, msg in evs:
                # Collapse voice-split channels onto channel 0 (preserving channel 9 for drums).
                if hasattr(msg, "channel") and msg.channel != 9:
                    msg = msg.copy(channel=0)
                if msg.type == "note_on" and msg.velocity > 0:
                    total_notes += 1
                merged.append((tick, msg))
        if merged:
            out.tracks.append(build_track(track_name or src.stem, merged))
    else:
        for tname, evs in collected_tracks:
            total_notes += sum(1 for _, m in evs if m.type == "note_on" and m.velocity > 0)
            out.tracks.append(build_track(tname, evs))

    dst.parent.mkdir(parents=True, exist_ok=True)
    out.save(str(dst))
    return {
        "source": str(src),
        "output": str(dst),
        "bpm": bpm,
        "ticks_per_beat": tpb,
        "orig_tracks": len(mid.tracks),
        "out_tracks": len(out.tracks),
        "stripped_tempos": orig_tempo_count,
        "notes": total_notes,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description="Flatten variable-tempo MIDI files onto a constant BPM.")
    parser.add_argument("--bpm", type=float, required=True, help="Target constant tempo in BPM (e.g. 136.0)")
    parser.add_argument("--tpb", type=int, default=None, help="Optional output ticks-per-beat (defaults to source)")
    parser.add_argument(
        "--keep-tracks",
        action="store_true",
        help="Keep separate non-empty source tracks instead of merging into one track",
    )
    parser.add_argument("--in-dir", type=Path, help="Directory of input .mid files")
    parser.add_argument("--out-dir", type=Path, help="Output directory for flattened .mid files")
    parser.add_argument(
        "--strip-prefix",
        type=str,
        default=None,
        help="Optional filename prefix to strip when slugifying batch outputs (e.g. 'First Light')",
    )
    parser.add_argument("src", nargs="?", type=Path, help="Single input .mid file")
    parser.add_argument("dst", nargs="?", type=Path, help="Single output .mid file")
    args = parser.parse_args()

    merge = not args.keep_tracks
    if args.in_dir is not None:
        if args.out_dir is None:
            parser.error("--out-dir is required when using --in-dir")
        files = sorted(args.in_dir.glob("*.mid"))
        if not files:
            raise SystemExit(f"No .mid files found in {args.in_dir}")
        for src in files:
            slug = slugify_stem_name(src.stem, strip_prefix=args.strip_prefix)
            dst = args.out_dir / f"{slug}.mid"
            info = flatten_midi_file(
                src,
                dst,
                args.bpm,
                merge_tracks=merge,
                target_tpb=args.tpb,
                track_name=slug,
            )
            print(
                f"  {src.name:38s} -> {dst.name:22s} | "
                f"{info['notes']:4d} notes | stripped {info['stripped_tempos']} tempos | "
                f"{info['orig_tracks']}->{info['out_tracks']} tracks @ {args.bpm:.3f} BPM"
            )
    elif args.src is not None and args.dst is not None:
        info = flatten_midi_file(
            args.src,
            args.dst,
            args.bpm,
            merge_tracks=merge,
            target_tpb=args.tpb,
        )
        print(
            f"{args.src} -> {args.dst} ({info['notes']} notes, "
            f"stripped {info['stripped_tempos']} tempos @ {args.bpm:.3f} BPM)"
        )
    else:
        parser.error("Provide either <src> <dst> or --in-dir <dir> --out-dir <dir>")


if __name__ == "__main__":
    main()
