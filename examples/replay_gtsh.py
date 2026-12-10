"""Convert GTSH FrameStartInterval CSV into SHDT motion events for historical replay."""
import argparse
import csv
import json
from pathlib import Path


def read_frames(path):
    with path.open(encoding="utf-8-sig", newline="") as stream:
        frames = []
        for row in csv.DictReader(stream):
            if row.get("stage") == "FrameStartInterval":
                frames.append((row["scene"], int(row["frame"]), int(row["cpu_ns"])))
    if len(frames) < 2:
        raise ValueError("need at least two recorded FrameStartInterval rows")
    if len({scene for scene, _, _ in frames}) != 1:
        raise ValueError("select a single GTSH scene before replay")
    if any(ns <= 0 for _, _, ns in frames):
        raise ValueError("recorded frame interval must be positive")
    if any(right[1] != left[1] + 1 for left, right in zip(frames, frames[1:])):
        raise ValueError("capture has a discontinuity in frame IDs; do not invent timing")
    return frames


def convert(frames, case, expected):
    yield {"schema": "shdt.motion.v1", "clock": "capture-relative-monotonic",
           "source": "gtsh-forge-historical-app-frame-start", "sample_kind": "app-frame-start",
           "mode": "runtime"}
    case_id = case + "-replay-1"
    yield {"t_ms": 0, "event": "begin", "id": case_id, "case": case, "expected": expected}
    elapsed_ns = 0
    yield {"t_ms": 0, "event": "sample", "id": case_id}
    # The first row measures an interval starting outside this selected window.
    # Each later CPU interval comes from the runtime app-frame clock, not wall time.
    for _, _, ns in frames[1:]:
        elapsed_ns += ns
        yield {"t_ms": elapsed_ns / 1_000_000, "event": "sample", "id": case_id}
    yield {"t_ms": elapsed_ns / 1_000_000, "event": "end", "id": case_id}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--case", required=True)
    parser.add_argument("--expected", choices=["motion", "static"], required=True)
    args = parser.parse_args()
    try:
        frames = read_frames(args.input)
        with args.output.open("x", encoding="utf-8", newline="\n") as out:
            for event in convert(frames, args.case, args.expected):
                out.write(json.dumps(event, ensure_ascii=False) + "\n")
    except (OSError, ValueError, KeyError) as error:
        parser.exit(2, f"{parser.prog}: {error}\n")
    print(f"{len(frames)} GTSH application frame samples ({args.case}); no display/ROI data")


if __name__ == "__main__":
    main()
