#!/usr/bin/env python3
"""Replay a recorded editor session against a binary, headless, and write a
transcript of what the editor reported after every step.

A session is the user's input: keys, pointer gestures and the points at which
to look. It says nothing about the control protocol, so the same file drives
the reference editor and a rebuilt one; only `expand` below knows the protocol.

    replay.py <binary> <repo> <session.txt> <outdir>

Session lines:
    project <path relative to repo>
    keys <key> [<key> ...]
    click|double|right|move <x> <y>
    drag <x> <y> <to_x> <to_y> [shift|alt|ctrl|meta ...]
    wheel <x> <y> <dx> <dy>
    shot <name>
    # comment
"""
import hashlib
import json
import os
import pathlib
import subprocess
import sys

WIDTH, HEIGHT = 1728, 1052
POINTER = {"click": "click", "double": "double_click", "right": "right_click", "move": "move"}


def expand(step, shots):
    """One session line to one protocol request."""
    verb, *args = step.split()
    request = {"compact": True}
    if verb == "keys":
        request["keys"] = args
    elif verb in POINTER:
        x, y = map(float, args[:2])
        request["pointer"] = {"action": POINTER[verb], "x": x, "y": y, "width": WIDTH, "height": HEIGHT}
    elif verb == "drag":
        x, y, to_x, to_y = map(float, args[:4])
        pointer = {"action": "drag", "x": x, "y": y, "to_x": to_x, "to_y": to_y, "width": WIDTH, "height": HEIGHT}
        pointer.update({modifier: True for modifier in args[4:]})
        request["pointer"] = pointer
    elif verb == "wheel":
        x, y, dx, dy = map(float, args[:4])
        request["pointer"] = {"action": "wheel", "x": x, "y": y, "delta_x": dx, "delta_y": dy,
                              "width": WIDTH, "height": HEIGHT}
    elif verb == "shot":
        request["screenshot"] = {"out_path": str(shots / f"{args[0]}.png"), "width": WIDTH, "height": HEIGHT}
    else:
        raise SystemExit(f"unknown step: {step}")
    return request


def observed(reply):
    """What a user could tell changed, as the reference editor reports it."""
    selection = reply.get("selection") or {}
    return {
        "ok": reply.get("ok"),
        "mode": reply.get("mode"),
        "revision": reply.get("revision"),
        "dirty": reply.get("dirty"),
        "trial": reply.get("preview_active"),
        "status": reply.get("status") or reply.get("message") or "",
        "error": reply.get("error") or "",
        "hover": (reply.get("pointer") or {}).get("hovered"),
        "cursor": (reply.get("pointer") or {}).get("cursor"),
        "deck": selection.get("deck"),
        "lane": selection.get("lane"),
        "node": selection.get("node"),
        "rack": selection.get("rack"),
        "placement": selection.get("placement"),
    }


def main():
    binary, repo, session, outdir = map(pathlib.Path, sys.argv[1:5])
    outdir.mkdir(parents=True, exist_ok=True)
    shots = outdir / "shots"
    shots.mkdir(exist_ok=True)
    for stale in shots.glob("*.png"):
        stale.unlink()
    steps, project = [], None
    for line in session.read_text().splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("project "):
            project = line.split(None, 1)[1]
        else:
            steps.append(line)
    script = outdir / "script.jsonl"
    script.write_text("".join(
        json.dumps({"id": f"{n:03d}", **expand(step, shots)}) + "\n" for n, step in enumerate(steps)))
    state = outdir / "state"
    subprocess.run(["rm", "-rf", str(state)])
    state.mkdir()
    env = dict(os.environ, CADENCE_CONFIG_PATH=str(state / "config.json"))
    run = subprocess.run(
        [str(binary), "--sample-roots-only", "--project", project,
         "--session-dir", str(state / "session"), "--script", str(script)],
        cwd=repo, env=env, capture_output=True, text=True)
    replies = [json.loads(line) for line in run.stdout.splitlines() if line.startswith("{")]
    rows = []
    for n, step in enumerate(steps):
        reply = replies[n] if n < len(replies) else {"ok": None, "error": "no reply"}
        row = {"n": n, "step": step, **observed(reply)}
        if step.startswith("shot "):
            png = shots / f"{step.split()[1]}.png"
            row["image"] = hashlib.sha256(png.read_bytes()).hexdigest()[:16] if png.exists() else "missing"
        rows.append(row)
    (outdir / "transcript.jsonl").write_text("".join(json.dumps(row, sort_keys=True) + "\n" for row in rows))
    print(f"exit {run.returncode}; {len(steps)} steps, {len(replies)} replies, "
          f"{sum(1 for r in rows if r['ok'] is not True)} not ok")
    if run.returncode and run.stderr:
        print(run.stderr.strip().splitlines()[-1][:300])
    for row in rows:
        extra = f" image={row['image']}" if "image" in row else ""
        print(f"{row['n']:03d} {row['step'][:34]:34s} ok={row['ok']} mode={row['mode']} rev={row['revision']} "
              f"dirty={row['dirty']} trial={row['trial']} {row['status'][:60]!r}{extra}"
              + (f" hover={row['hover'][:70]}" if row.get("hover") else "")
              + (f" ERROR {row['error'][:80]}" if row["error"] else ""))


if __name__ == "__main__":
    main()
