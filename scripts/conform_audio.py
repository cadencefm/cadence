#!/usr/bin/env python3
"""
Conform stereo/mono WAV stems onto a constant BPM grid using an explicit JSON
anchor warp map and Rubber Band R3 (`rubberband-r3 --fine --formant --timemap`).

Anchor map JSON schema:
{
  "bpm": 136.0,
  "bars": 164,
  "anchors": [
    {"bar": 1.0,  "source_sec": 0.250, "label": "Bar 1 (Intro)"},
    {"bar": 9.0,  "source_sec": 14.835, "label": "Bar 9 (Intro Build)"},
    ...
  ]
}

Here `bar` is 1-based (`1.0` = time `0.000s` in the conformed output), and
`source_sec` is the measured wall-clock second in the source WAV corresponding
to that exact musical bar/beat.

The script:
1. Trims (or zero-pads) the source audio so `anchors[0]` maps to frame `0`
   (Bar 1.0 = exact `0.000s` with zero priming latency).
2. Emits a Rubber Band `--timemap` of `(shifted_src_frame target_frame)` pairs
   covering every verified anchor through the exact target duration.
3. Runs `rubberband-r3 --fine --formant` (or `rubberband -3 --formant`) to warp
   the entire file in one continuous, formant-preserved pass.
4. Pads/trims the output to exact target frame length (`bars * 4 * 60 / bpm * sr`)
   and writes clean 16-bit or 24-bit PCM WAV via `soundfile`.

Example:
    uv run scripts/conform_audio.py --map warp_map.json input.wav output.wav
"""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import tempfile
from pathlib import Path

import numpy as np
import soundfile as sf


def find_rubberband(engine: str = "r2", crisp: int = 5) -> list[str]:
    """Return Rubber Band CLI args.

    Note: Rubber Band 4.0's R2 engine (`-2`) enforces offline `--timemap`
    keyframes accurately (~2-5 ms), whereas R3 (`-3`) can lag keyframe
    transitions by ~200 ms. Use R2 with `--formant --centre-focus` for
    keyframe timemaps.
    """
    rb = shutil.which("rubberband")
    if engine == "r3":
        r3 = shutil.which("rubberband-r3")
        if r3:
            return [r3, "--formant", "--centre-focus"]
        if rb:
            return [rb, "-3", "--formant", "--centre-focus"]
    if rb:
        return [rb, "-2", "--formant", "--centre-focus", "--crisp", str(crisp)]
    raise RuntimeError(
        "rubberband CLI not found in PATH. Install locally (e.g. `brew install rubberband`)."
    )


def conform_wav(
    src_path: Path,
    dst_path: Path,
    warp_map: dict,
    *,
    subtype: str = "PCM_16",
    engine: str = "r2",
    crisp: int = 5,
    keep_timemap: Path | None = None,
) -> dict:
    bpm = float(warp_map["bpm"])
    total_bars = float(warp_map["bars"])
    raw_anchors = sorted(warp_map["anchors"], key=lambda a: float(a["bar"]))
    if len(raw_anchors) < 2:
        raise ValueError("Warp map requires at least 2 anchors")

    bar_sec = 240.0 / bpm
    data, sr = sf.read(str(src_path), dtype="float32", always_2d=True)
    orig_frames = data.shape[0]
    channels = data.shape[1]

    # Shift source so Bar 1.0 sits at exact frame 0 before calling rubberband.
    first_bar = float(raw_anchors[0]["bar"])
    first_src_s = float(raw_anchors[0]["source_sec"])
    if first_bar > 1.0:
        # Extrapolate Bar 1.0 backwards using the tempo between anchors[0] and anchors[1].
        second_bar = float(raw_anchors[1]["bar"])
        second_src_s = float(raw_anchors[1]["source_sec"])
        local_bar_sec = (second_src_s - first_src_s) / (second_bar - first_bar)
        bar1_src_s = first_src_s - (first_bar - 1.0) * local_bar_sec
    else:
        bar1_src_s = first_src_s

    bar1_frame = int(round(bar1_src_s * sr))
    if bar1_frame >= 0:
        shifted = data[bar1_frame:]
    else:
        pad = np.zeros((-bar1_frame, channels), dtype=np.float32)
        shifted = np.vstack([pad, data])

    # Build monotonic (src_frame, dst_frame) pairs inside shifted source.
    pairs: list[tuple[int, int]] = [(0, 0)]
    for anc in raw_anchors:
        b = float(anc["bar"])
        if b <= 1.0 + 1e-6:
            continue
        sf_idx = int(round(float(anc["source_sec"]) * sr)) - bar1_frame
        df_idx = int(round((b - 1.0) * bar_sec * sr))
        if sf_idx <= pairs[-1][0] or df_idx <= pairs[-1][1]:
            raise ValueError(
                f"Non-monotonic anchor at bar {b}: src={sf_idx} (prev {pairs[-1][0]}), "
                f"dst={df_idx} (prev {pairs[-1][1]})"
            )
        if sf_idx < shifted.shape[0]:
            pairs.append((sf_idx, df_idx))

    # Ensure shifted source covers the song end (pad trailing silence if source ended early).
    target_total_frames = int(round(total_bars * bar_sec * sr))
    last_sf, last_df = pairs[-1]
    if last_df < target_total_frames:
        # Extrapolate remaining tail at the last segment's local tempo (or 1.0x if only 1 point).
        if len(pairs) >= 2:
            prev_sf, prev_df = pairs[-2]
            tail_ratio = (last_sf - prev_sf) / max(1.0, float(last_df - prev_df))
        else:
            tail_ratio = 1.0
        needed_src_end = last_sf + int(round((target_total_frames - last_df) * tail_ratio))
        if needed_src_end > shifted.shape[0]:
            pad = np.zeros((needed_src_end - shifted.shape[0], channels), dtype=np.float32)
            shifted = np.vstack([shifted, pad])
        else:
            shifted = shifted[:needed_src_end]
        pairs.append((shifted.shape[0], target_total_frames))
    else:
        shifted = shifted[:last_sf]
        target_total_frames = last_df

    rb_cmd = find_rubberband(engine=engine, crisp=crisp)
    with tempfile.TemporaryDirectory(prefix="cadence-conform-") as tmp:
        tmp_dir = Path(tmp)
        tmp_in = tmp_dir / "in.wav"
        tmp_out = tmp_dir / "out.wav"
        tm_path = keep_timemap if keep_timemap is not None else (tmp_dir / "timemap.txt")

        sf.write(str(tmp_in), shifted, sr, subtype="FLOAT")
        with open(tm_path, "w") as f:
            for s_fr, d_fr in pairs:
                f.write(f"{s_fr} {d_fr}\n")

        overall_time_ratio = target_total_frames / float(shifted.shape[0])
        cmd = [
            *rb_cmd,
            "--timemap",
            str(tm_path),
            "--time",
            f"{overall_time_ratio:.12f}",
            str(tmp_in),
            str(tmp_out),
        ]
        res = subprocess.run(cmd, capture_output=True, text=True)
        if res.returncode != 0:
            raise RuntimeError(f"rubberband failed ({res.returncode}):\n{res.stderr}")

        warped, out_sr = sf.read(str(tmp_out), dtype="float32", always_2d=True)
        assert out_sr == sr

    # Match exact target frame length (trim or zero-pad by a few rounding frames if needed).
    if warped.shape[0] > target_total_frames:
        warped = warped[:target_total_frames]
    elif warped.shape[0] < target_total_frames:
        pad = np.zeros((target_total_frames - warped.shape[0], channels), dtype=np.float32)
        warped = np.vstack([warped, pad])

    # Guard against inter-sample overs while keeping full dynamic range.
    peak = float(np.max(np.abs(warped)))
    if peak > 0.995:
        warped = warped * (0.995 / peak)
        peak = 0.995

    dst_path.parent.mkdir(parents=True, exist_ok=True)
    sf.write(str(dst_path), warped, sr, subtype=subtype)

    return {
        "source": str(src_path),
        "output": str(dst_path),
        "sample_rate": sr,
        "channels": channels,
        "orig_frames": orig_frames,
        "bar1_shift_frames": bar1_frame,
        "out_frames": warped.shape[0],
        "out_sec": warped.shape[0] / float(sr),
        "anchors": len(pairs),
        "peak": peak,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description="Conform WAV audio to a constant BPM via Rubber Band timemap.")
    parser.add_argument("--map", type=Path, required=True, help="JSON anchor warp map file")
    parser.add_argument("--subtype", default="PCM_16", choices=["PCM_16", "PCM_24", "FLOAT"], help="Output WAV format")
    parser.add_argument("--engine", default="r2", choices=["r2", "r3"], help="Rubber Band engine (r2 honors --timemap accurately)")
    parser.add_argument("--crisp", type=int, default=5, choices=range(0, 7), help="R2 crispness level 0..6 (default 5)")
    parser.add_argument("--save-timemap", type=Path, default=None, help="Optional path to save generated timemap.txt")
    parser.add_argument("src", type=Path, help="Input WAV path")
    parser.add_argument("dst", type=Path, help="Output WAV path")
    args = parser.parse_args()

    warp_map = json.loads(args.map.read_text())
    info = conform_wav(
        args.src,
        args.dst,
        warp_map,
        subtype=args.subtype,
        engine=args.engine,
        crisp=args.crisp,
        keep_timemap=args.save_timemap,
    )
    print(
        f"Conformed {args.src.name} -> {args.dst} "
        f"({info['out_frames']}f = {info['out_sec']:.3f}s @ {info['sample_rate']}Hz, "
        f"bar1_shift={info['bar1_shift_frames']}f, anchors={info['anchors']}, peak={info['peak']:.4f})"
    )


if __name__ == "__main__":
    main()
