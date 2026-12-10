#!/usr/bin/env python3
"""Cross-process smoke: original Java publisher -> fixed snapshot -> original Rust MCP host."""

import argparse
import json
from pathlib import Path
import subprocess
import tempfile
import time

from shdt_game_acceptance import Client, digest, executable_path, iso, pair, require


def sample(client, status, count, expected, preceding=None):
    rows = []
    stop_at = time.monotonic() + 12
    while len(rows) < count and time.monotonic() < stop_at:
        row = pair(client, status, retain=True)
        if row is not None:
            w = row["window_call"]
            original = rows[-1]["window_call"] if rows else preceding
            if original is not None:
                require(original["session_id"] == w["session_id"], "publisher unexpectedly replaced")
            if (original is None or original["seq"] < w["seq"]) and expected(w):
                rows.append(row)
        time.sleep(.18)
    require(len(rows) == count, f"incomplete producer fixture transition: {status}")
    return rows


def input_(child, text):
    child.stdin.write(text + "\n")
    child.stdin.flush()


def start(java, classes, folder):
    return subprocess.Popen(
        [str(java), "-cp", str(classes), "com.dishanhai.shdt.tick.McpPublisherAcceptanceFixture", str(folder)],
        stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True,
        creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
    )


def stop(child):
    if child.poll() is None:
        input_(child, "stop")
    try:
        _, err = child.communicate(timeout=4)
    except subprocess.TimeoutExpired as exc:
        child.terminate()  # Only our standalone fixture, never Minecraft.
        child.communicate(timeout=3)
        raise TimeoutError("standalone Java fixture did not stop") from exc
    require(child.returncode == 0, f"the standalone Java fixture failed: {err.strip()}")


def run(launcher, classes, exe, out):
    positive = lambda w: w["tick_count"] > 0 and 100 <= w["tick_mean_us"] <= w["tick_max_us"] <= 300
    zero = lambda w: w["tick_count"] == 0 and w["tick_mean_us"] is None and w["tick_max_us"] is None
    with tempfile.TemporaryDirectory(prefix="java-only-", dir=out) as folder:
        p = Path(folder)
        with Client(exe, p) as client:
            awaiting = sample(client, "awaiting", 1, lambda w: True)
            child = start(launcher, classes, p)
            try:
                started = sample(client, "sampled", 3, positive)
                input_(child, "pause")
                paused = sample(client, "sampled", 3, zero, started[-1]["window_call"])
                input_(child, "resume")
                resumed = sample(client, "sampled", 3, positive, paused[-1]["window_call"])
            finally:
                stop(child)
            stopped = sample(client, "stopped", 1, lambda w: True, resumed[-1]["window_call"])
            child = start(launcher, classes, p)
            try:
                restarted = sample(client, "sampled", 3, positive)
                require(restarted[0]["window_call"]["session_id"] != started[0]["window_call"]["session_id"],
                        "fresh publisher should have a new session UUID")
            finally:
                stop(child)
            stopped2 = sample(client, "stopped", 1, lambda w: True, restarted[-1]["window_call"])
            return {"source": "standalone_production_java_publisher", "game_run_proof": False,
                    "host_sha256": digest(exe), "finished_utc": iso(), "samples": {
                        "awaiting": awaiting, "active": started, "paused_no_add": paused, "resumed": resumed,
                        "stopped": stopped, "restarted_with_new_uuid": restarted, "stopped_again": stopped2,
                    }, "mcp_transcript": client.transcript}


def main():
    t = argparse.ArgumentParser(description=__doc__)
    t.add_argument("--java", type=Path, required=True)
    t.add_argument("--classes", type=Path, required=True)
    t.add_argument("--mcp", required=True)
    t.add_argument("--out", type=Path, required=True)
    args = t.parse_args()
    require(args.java.is_absolute() and args.java.is_file() and args.java.name.lower() in {"java", "java.exe"},
            "supply an absolute Java executable")
    require(args.classes.is_absolute() and args.classes.is_dir(), "classes must be in the isolated compiled fixture directory")
    require(args.out.is_absolute(), "out must be an absolute isolated evidence directory")
    args.out.mkdir(parents=True, exist_ok=True)
    value = run(args.java, args.classes, executable_path(args.mcp), args.out)
    path = args.out / f"java-publisher-{time.time_ns()}.json"
    with path.open("x", encoding="utf-8") as f:
        json.dump(value, f, indent=2, ensure_ascii=False)
        f.write("\n")
    print("Standalone Java publisher checks passed:", path.name)


if __name__ == "__main__":
    main()
