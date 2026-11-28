#!/usr/bin/env python3
"""
Flatten variable-tempo Standard MIDI Files (SMF) onto a constant BPM using `mido`.

Preserves musical tick positions (bars/beats/subdivisions), strips variable
`set_tempo` meta-events, writes a single constant `set_tempo` event at tick 0,
and optionally merges multi-voice tracks into one clean note track per file.

Examples:
    uv run scripts/flatten_midi.py --bpm 136.0 input.mid output.mid
    uv run scripts/flatten_midi.py --bpm 136.0 --in-dir stems/ --out-dir midi/
    uv run scripts/flatten_midi.py --bpm 136.0 --split-tracks --in-dir stems/ --out-dir midi/ --exclude drum-kit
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


def split_midi_tracks(
    src: Path,
    out_dir: Path,
    bpm: float,
    *,
    stem_slug: str | None = None,
    target_tpb: int | None = None,
) -> list[dict]:
    """Extract each non-empty voice track in `src` to its own constant-BPM SMF under `out_dir`."""
    mid = mido.MidiFile(str(src))
    tpb = target_tpb or mid.ticks_per_beat
    tick_scale = tpb / float(mid.ticks_per_beat)
    slug = stem_slug or slugify_stem_name(src.stem)
    tempo_us = mido.bpm2tempo(bpm)

    time_sig: mido.MetaMessage | None = None
    key_sig: mido.MetaMessage | None = None
    voice_tracks: list[tuple[int, str, list[tuple[int, mido.Message]]]] = []

    for ti, track in enumerate(mid.tracks):
        abs_tick = 0
        tname = ""
        events: list[tuple[int, mido.Message]] = []
        note_count = 0
        for msg in track:
            abs_tick += msg.time
            scaled_tick = int(round(abs_tick * tick_scale))
            if msg.is_meta:
                if msg.type == "track_name":
                    tname = msg.name
                elif msg.type == "time_signature" and time_sig is None:
                    time_sig = msg.copy(time=0)
                elif msg.type == "key_signature" and key_sig is None:
                    key_sig = msg.copy(time=0)
                continue
            if msg.type in ("note_on", "note_off", "control_change", "program_change", "pitchwheel"):
                if msg.type == "note_on" and msg.velocity > 0:
                    note_count += 1
                events.append((scaled_tick, msg.copy(time=0)))
        if note_count > 0:
            voice_tracks.append((ti, tname or f"Track {ti}", events))

    def sort_key(item: tuple[int, mido.Message]) -> tuple[int, int, int]:
        tick, msg = item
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
        return (tick, prio, getattr(msg, "note", 0))

    out_dir.mkdir(parents=True, exist_ok=True)
    results: list[dict] = []

    for idx, (orig_ti, orig_name, events) in enumerate(voice_tracks, start=1):
        out = mido.MidiFile(type=1, ticks_per_beat=tpb)
        label = f"{slug}-{idx:02d}"

        conductor = mido.MidiTrack()
        conductor.append(mido.MetaMessage("track_name", name=label, time=0))
        conductor.append(
            time_sig.copy(time=0)
            if time_sig is not None
            else mido.MetaMessage("time_signature", numerator=4, denominator=4, time=0)
        )
        if key_sig is not None:
            conductor.append(key_sig.copy(time=0))
        conductor.append(mido.MetaMessage("set_tempo", tempo=tempo_us, time=0))
        conductor.append(mido.MetaMessage("end_of_track", time=0))
        out.tracks.append(conductor)

        tr = mido.MidiTrack()
        tr.append(mido.MetaMessage("track_name", name=f"{label} ({orig_name})", time=0))
        active_notes: set[tuple[int, int]] = set()
        last_tick = 0
        pitches: list[int] = []
        note_ticks: list[int] = []

        for tick, msg in sorted(events, key=sort_key):
            if hasattr(msg, "channel") and msg.channel != 9:
                msg = msg.copy(channel=0)
            if msg.type == "note_on" and msg.velocity > 0:
                key = (msg.channel, msg.note)
                if key in active_notes:
                    tr.append(mido.Message("note_off", channel=msg.channel, note=msg.note, velocity=0, time=max(0, tick - last_tick)))
                    last_tick = tick
                active_notes.add(key)
                pitches.append(msg.note)
                note_ticks.append(tick)
            elif msg.type == "note_off" or (msg.type == "note_on" and msg.velocity == 0):
                key = (msg.channel, msg.note)
                if key not in active_notes:
                    continue
                active_notes.discard(key)
            dt = max(0, tick - last_tick)
            tr.append(msg.copy(time=dt))
            last_tick = tick
        for ch, note in sorted(active_notes):
            tr.append(mido.Message("note_off", channel=ch, note=note, velocity=0, time=0))
        tr.append(mido.MetaMessage("end_of_track", time=0))
        out.tracks.append(tr)

        dst = out_dir / f"{label}.mid"
        out.save(str(dst))
        results.append({
            "output": str(dst),
            "orig_track": orig_ti,
            "orig_name": orig_name,
            "notes": len(pitches),
            "min_pitch": min(pitches),
            "max_pitch": max(pitches),
            "start_bar": note_ticks[0] / (tpb * 4.0) + 1.0,
            "end_bar": note_ticks[-1] / (tpb * 4.0) + 1.0,
        })

    return results


def main() -> None:
    parser = argparse.ArgumentParser(description="Flatten variable-tempo MIDI files onto a constant BPM.")
    parser.add_argument("--bpm", type=float, required=True, help="Target constant tempo in BPM (e.g. 136.0)")
    parser.add_argument("--tpb", type=int, default=None, help="Optional output ticks-per-beat (defaults to source)")
    parser.add_argument(
        "--keep-tracks",
        action="store_true",
        help="Keep separate non-empty source tracks inside one output file instead of merging",
    )
    parser.add_argument(
        "--split-tracks",
        action="store_true",
        help="Write each non-empty voice track to its own constant-BPM .mid file under <out-dir>/<slug>/",
    )
    parser.add_argument(
        "--exclude",
        action="append",
        default=[],
        help="Stem slug(s) to skip during batch processing (repeatable, e.g. --exclude drum-kit)",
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
    parser.add_argument("dst", nargs="?", type=Path, help="Single output .mid file (or directory with --split-tracks)")
    args = parser.parse_args()

    merge = not args.keep_tracks
    excluded = {s.lower() for s in args.exclude}

    if args.in_dir is not None:
        if args.out_dir is None:
            parser.error("--out-dir is required when using --in-dir")
        files = sorted(args.in_dir.glob("*.mid"))
        if not files:
            raise SystemExit(f"No .mid files found in {args.in_dir}")
        for src in files:
            slug = slugify_stem_name(src.stem, strip_prefix=args.strip_prefix)
            if slug in excluded:
                continue
            if args.split_tracks:
                parts = split_midi_tracks(
                    src,
                    args.out_dir / slug,
                    args.bpm,
                    stem_slug=slug,
                    target_tpb=args.tpb,
                )
                print(f"{src.name} -> {args.out_dir / slug}/ ({len(parts)} voice files @ {args.bpm:.3f} BPM):")
                for info in parts:
                    fname = Path(info["output"]).name
                    print(
                        f"  {fname:24s} | {info['notes']:4d} notes | "
                        f"bars {info['start_bar']:5.1f}..{info['end_bar']:5.1f} | "
                        f"MIDI {info['min_pitch']:2d}..{info['max_pitch']:2d} | ({info['orig_name']})"
                    )
            else:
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
        if args.split_tracks:
            slug = slugify_stem_name(args.src.stem, strip_prefix=args.strip_prefix)
            parts = split_midi_tracks(args.src, args.dst, args.bpm, stem_slug=slug, target_tpb=args.tpb)
            print(f"{args.src} -> {args.dst}/ ({len(parts)} voice files @ {args.bpm:.3f} BPM)")
        else:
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
