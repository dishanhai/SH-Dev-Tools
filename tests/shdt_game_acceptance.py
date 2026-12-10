#!/usr/bin/env python3
"""Read-only Forge MCP acceptance collector. Does not start, control, or configure Minecraft."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import queue
import re
import subprocess
import tempfile
import threading
import time
from datetime import datetime, timezone

PROTO = "2025-11-25"
STATUS = "shdt_game_status"
WINDOW = "shdt_server_tick_window"
IDENTITY = {"sampled_at_ms", "age_ms", "session_id", "seq"}
TICKS = {"tick_count", "tick_mean_us", "tick_max_us"}
LIFECYCLE = {
    "awaiting": "awaiting",
    "active": "sampled",
    "paused": "sampled",
    "resumed": "sampled",
    "restarted": "sampled",
    "stopped": "stopped",
    "stale": "stale",
}


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def now_ms():
    return time.time_ns() // 1_000_000


def sha(data):
    return hashlib.sha256(data).hexdigest()


def iso():
    return datetime.now(timezone.utc).isoformat(timespec="milliseconds")


def read_bounded(path, max_bytes):
    with path.open("rb") as handle:
        data = handle.read(max_bytes + 1)
    require(len(data) <= max_bytes, "unexpectedly large local test input")
    return data


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as data:
        for chunk in iter(lambda: data.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def executable_path(raw):
    path = Path(raw)
    require(path.is_absolute() and path.is_file(), "use an existing absolute stdio-host executable")
    require(path.name.lower() in {"shdt-game-mcp", "shdt-game-mcp.exe"},
            "only the SHDT stdio host is accepted")
    return path


class Client:
    def __init__(self, exe, path):
        env = os.environ.copy()
        if path is None:
            env.pop("SHDT_MCP_DIR", None)
        else:
            env["SHDT_MCP_DIR"] = str(path)
        self.child = subprocess.Popen(
            [str(exe)], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0)
        )
        self.answers = queue.Queue()
        self.number = 0
        self.transcript = []
        threading.Thread(target=self.receive, daemon=True).start()

    def receive(self):
        try:
            while True:
                recv = self.child.stdout.readline(65537)
                if not recv:
                    break
                require(len(recv) <= 65536, "MCP reply exceeded the harness ceiling")
                self.answers.put(json.loads(recv))
        except Exception as exc:
            self.answers.put(exc)
        finally:
            self.answers.put(EOFError("stdio host closed its reply pipe"))

    def transmit(self, obj):
        self.child.stdin.write(json.dumps(obj, separators=(",", ":")).encode() + b"\n")
        self.child.stdin.flush()

    def request(self, method, params=None, expected_error=None, retain=True):
        self.number += 1
        obj = {"jsonrpc": "2.0", "id": self.number, "method": method}
        if params is not None:
            obj["params"] = params
        self.transmit(obj)
        try:
            reply = self.answers.get(timeout=4)
        except queue.Empty as exc:
            raise TimeoutError("stdio reply timed out") from exc
        if isinstance(reply, Exception):
            raise reply
        require(reply.get("id") == self.number and reply.get("jsonrpc") == "2.0", "unexpected reply framing")
        if retain:
            self.transcript.append({"request": obj, "reply": reply})
        if expected_error is not None:
            require(reply.get("error", {}).get("code") == expected_error, "expected rejection was not returned")
            return None
        require("result" in reply and "error" not in reply, "unexpected RPC error")
        return reply["result"]

    def __enter__(self):
        try:
            info = self.request("initialize", {"protocolVersion": PROTO, "capabilities": {},
                                               "clientInfo": {"name": "shdt-acceptance", "version": "1"}})
            require(info["protocolVersion"] == PROTO and info["capabilities"] == {"tools": {}},
                    "unexpected initialized protocol or MCP capabilities")
            self.transmit({"jsonrpc": "2.0", "method": "notifications/initialized"})
            tools = self.request("tools/list")["tools"]
            require(len(tools) == 2 and {t["name"] for t in tools} == {STATUS, WINDOW}, "unexpected tool surface")
            for t in tools:
                require(t["inputSchema"] == {"type": "object", "properties": {}, "additionalProperties": False},
                        "tool must accept no arguments")
                require(t["annotations"]["readOnlyHint"] and not t["annotations"]["openWorldHint"],
                        "tool is not advertised as local read-only")
            return self
        except Exception:
            self.__exit__(None, None, None)
            raise

    def __exit__(self, *unused):
        self.child.stdin.close()
        try:
            self.child.wait(timeout=2)
        except subprocess.TimeoutExpired:
            self.child.terminate()  # Only this harness's own stdio host, never Minecraft.
            self.child.wait(timeout=3)
        self.child.stdout.close()

    def call(self, name, retain=False):
        result = self.request("tools/call", {"name": name, "arguments": {}}, retain=retain)
        content, = result["content"]
        require(content["type"] == "text", "unexpected MCP content type")
        return json.loads(content["text"])


def pair(client, expected, retain=False):
    a, b = client.call(STATUS, retain), client.call(WINDOW, retain)
    if a.get("status") != expected or b.get("status") != expected:
        return None
    observed = {"sampled", "stopped", "stale"}
    a_keys = {"status"} | (IDENTITY if expected in observed else set())
    b_keys = a_keys | (TICKS if expected == "sampled" else set())
    require(set(a) == a_keys and set(b) == b_keys, "unexpected result fields or leaked metrics")
    if expected in observed:
        if (a["session_id"], a["seq"]) != (b["session_id"], b["seq"]):
            return None  # Producer may have published between the two consecutive calls.
        require(a["sampled_at_ms"] == b["sampled_at_ms"] and b["age_ms"] >= 0, "inconsistent snapshot identity")
    test_tick = b.get("tick_count")
    if test_tick is not None:
        require(type(test_tick) is int and test_tick >= 0, "bad completed-tick count")
        if test_tick == 0:
            require(b["tick_mean_us"] is None and b["tick_max_us"] is None, "empty interval must use null durations")
        else:
            require(type(b["tick_mean_us"]) is int and type(b["tick_max_us"]) is int and
                    0 <= b["tick_mean_us"] <= b["tick_max_us"], "bad tick duration interval")
    return {"status_call": a, "window_call": b, "observed_utc": iso()}


def log_metadata(path, phase, game):
    with path.open("rb") as fh:
        end = fh.seek(0, os.SEEK_END)
        fh.seek(max(0, end - (1 << 20)))
        tail = fh.read(1 << 20)
    require(bool(tail), "isolated game log is empty")
    t = tail.decode("utf-8", errors="replace")
    flags = {
        "forge_47_4_16": bool(re.search(r"(?i)(?:forge|fml).*?47\.4\.16|47\.4\.16.*?(?:forge|fml)", t)),
        "minecraft_1_20_1": bool(re.search(r"(?i)(?:minecraft|mcVersion).*?1\.20\.1", t)),
        "dedicated_start": "Starting minecraft server version 1.20.1" in t,
        "integrated_start": "Starting integrated minecraft server version 1.20.1" in t,
        "dedicated_ready": bool(re.search(r'\bDone \([0-9.]+s\)!', t)),
        "pause_message": "saving and pausing game" in t.lower(),
        "stop_message": bool(re.search(r"(?i)stopping server|saving worlds", t)),
    }
    if phase != "awaiting":
        require(flags["forge_47_4_16"] and flags["minecraft_1_20_1"], "Forge 47.4.16/Minecraft 1.20.1 markers missing")
        require(flags["integrated_start"] if game == "integrated" else
                flags["dedicated_start"] and flags["dedicated_ready"], "matching isolated server startup markers missing")
    if phase == "paused":
        require(game == "integrated" and flags["pause_message"], "an actual integrated pause marker is required")
    if phase == "stopped":
        require(flags["stop_message"], "normal game-stop log event not found")
    # Do not copy game messages, login strings, player/world names or paths into the evidence.
    return {"log_name": path.name, "read_bytes": len(tail), "tail_sha256": sha(tail), "markers": flags}


def previous_session(out, game, phase):
    required = {
        "paused": ("active", "resumed", "restarted"), "resumed": ("paused",),
        "restarted": ("stopped",), "stopped": ("active", "resumed", "paused", "restarted"),
        "stale": ("active", "resumed", "paused", "restarted"),
    }.get(phase)
    if required is None:
        return None
    for old in sorted(out.glob("game-*.json"), key=lambda p: p.stat().st_mtime_ns, reverse=True):
        v = json.loads(read_bounded(old, 1 << 20))
        if v.get("source") == "forge_observation" and v.get("game") == game and v.get("phase") in required:
            return v["samples"][-1]["window_call"]
    raise RuntimeError(f"capture a preceding {' or '.join(required)} observation first")


def advance_identity(sample, previous, *, new_session=False, equal_seq=False):
    if previous is None:
        return True
    if new_session:
        require(sample["session_id"] != previous["session_id"], "a restarted server must have a new session UUID")
        return True  # Sequence is scoped to a UUID and may reset for a new server run.
    require(sample["session_id"] == previous["session_id"], "session changed during the live transition")
    return sample["seq"] > previous["seq"] or (equal_seq and sample["seq"] == previous["seq"])


def observe(args, exe, out):
    game, phase = args.game, args.phase
    path, log = Path(args.snapshot_dir), Path(args.game_log)
    require(path.is_absolute() and path.is_dir() and log.is_absolute() and log.is_file(),
            "specify the absolute snapshot directory and latest.log for the isolated game")
    last = previous_session(out, game, phase)
    if phase == "paused":
        require(game == "integrated", "server-only Forge 1.20.1 acceptance cannot claim an integrated pause")
    logs = log_metadata(log, phase, game)
    expected = LIFECYCLE[phase]
    minimum = 3 if phase in {"active", "paused", "resumed", "restarted"} else 1
    samples, snapshot_raw = [], None
    with Client(exe, path) as client:
        until = time.monotonic() + args.timeout
        while len(samples) < minimum and time.monotonic() < until:
            q = pair(client, expected, retain=True)
            if q is not None:
                w = q["window_call"]
                want_zero = phase == "paused"
                if expected != "sampled" or ((w["tick_count"] == 0) == want_zero):
                    seen = samples[-1]["window_call"] if samples else last
                    if advance_identity(w, seen, new_session=phase == "restarted" and not samples,
                                        equal_seq=phase == "stale"):
                        if expected in {"sampled", "stopped"}:
                            try:
                                data = read_bounded(path / "snapshot.json", 4096)
                            except FileNotFoundError:
                                time.sleep(.08)
                                continue
                            record = json.loads(data)
                            if (record["session_id"], record["seq"]) != (w["session_id"], w["seq"]):
                                time.sleep(.08)
                                continue
                            snapshot_raw = data
                            q["snapshot_sha256"] = sha(data)
                        samples.append(q)
            time.sleep(.20)
        require(len(samples) == minimum, f"not enough distinct {phase} samples, captured {len(samples)}/{minimum}")
        trace = client.transcript
    stamp = str(time.time_ns())
    if snapshot_raw is not None:
        (out / f"snapshot-{phase}-{stamp}.json").write_bytes(snapshot_raw)
    return out / f"game-{phase}-{stamp}.json", {
        "source": "forge_observation", "game": game, "phase": phase, "samples": samples,
        "log": logs, "mcp_transcript": trace, "host_sha256": digest(exe), "finished_utc": iso(),
    }


def make_snapshot(seq=1, status="running", count=0):
    return json.dumps({"schema": "shdt.game.v1", "session_id": "12345678-aaaa-bbbb-cccc-123456789012",
                       "seq": seq, "sampled_at_ms": now_ms(), "state": status,
                       "tick_count": count, "tick_mean_us": 125 if count else None,
                       "tick_max_us": 190 if count else None}).encode()


def check_cases(args, exe, out):
    if args.from_running:
        path = Path(args.from_running)
        require(path.is_file() and path.parent.resolve() == out.resolve() and
                path.name.startswith(("snapshot-active-", "snapshot-resumed-", "snapshot-restarted-")),
                "use a captured running snapshot from this test evidence directory")
        raw = read_bounded(path, 4096)
        v = json.loads(raw)
        require(v["state"] == "running" and v["tick_count"] > 0, "not an actual captured running window")
        proof = sha(raw)
    else:
        raw, proof = None, None
    samples = {}
    with tempfile.TemporaryDirectory(prefix="negative-control-", dir=out) as temp:
        p = Path(temp)
        snapshot = p / "snapshot.json"
        with Client(exe, p) as client:
            def expect(phase, value):
                evidence = pair(client, value, retain=True)
                require(evidence is not None, f"negative control {phase}: expected {value}")
                samples[phase] = evidence
            expect("empty_directory", "awaiting")
            snapshot.write_bytes(make_snapshot(count=3))
            expect("synthetic_active", "sampled")
            snapshot.write_bytes(make_snapshot(seq=2))
            expect("synthetic_no_ticks", "sampled")
            require(samples["synthetic_no_ticks"]["window_call"]["tick_count"] == 0, "false pause sample")
            snapshot.write_bytes(make_snapshot(seq=3, status="stopped"))
            expect("synthetic_graceful_stop", "stopped")
            # If available, age the original captured bytes without forging their timestamp.
            snapshot.write_bytes(raw if raw is not None else make_snapshot(seq=4, count=3))
            t = json.loads(snapshot.read_bytes())["sampled_at_ms"]
            require(t <= now_ms(), "capture belongs to another clock")
            time.sleep(max(0, (t + 5080 - now_ms()) / 1000))
            expect("expired_game_copy" if raw else "expired_fixture", "stale")
            snapshot.write_bytes(b'{"schema":')
            expect("truncated_private_copy", "invalid")
            client.request("tools/call", {"name": WINDOW, "arguments": {"unexpected": True}}, -32602)
            client.request("tools/call", {"name": "shdt_execute", "arguments": {}}, -32602)
            trace = client.transcript
        with Client(exe, None) as client:
            samples["host_not_configured"] = pair(client, "not_configured", retain=True)
            require(samples["host_not_configured"] is not None, "default-off check failed")
            trace.extend(client.transcript)
    return out / f"negative-{time.time_ns()}.json", {
        "source": "isolated_ingestion_controls", "game_run_proof": False, "running_snapshot_sha256": proof,
        "samples": samples, "mcp_transcript": trace, "host_sha256": digest(exe), "finished_utc": iso(),
    }


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--mcp", required=True)
    p.add_argument("--out", required=True)
    sub = p.add_subparsers(dest="command", required=True)
    o = sub.add_parser("observe")
    o.add_argument("phase", choices=LIFECYCLE)
    o.add_argument("--game", choices=("integrated", "dedicated"), required=True)
    o.add_argument("--snapshot-dir", required=True)
    o.add_argument("--game-log", required=True)
    o.add_argument("--timeout", type=float, default=22)
    f = sub.add_parser("controls")
    f.add_argument("--from-running")
    args = p.parse_args()
    exe = executable_path(args.mcp)
    out = Path(args.out)
    require(out.is_absolute(), "--out must be an isolated absolute evidence directory")
    if args.command == "observe":
        live = Path(args.snapshot_dir).resolve()
        dest = out.resolve()
        require(live != dest and live not in dest.parents and dest not in live.parents,
                "live input and evidence trees must be separate")
    out.mkdir(parents=True, exist_ok=True)
    path, record = observe(args, exe, out) if args.command == "observe" else check_cases(args, exe, out)
    with path.open("x", encoding="utf-8") as report:
        json.dump(record, report, indent=2, ensure_ascii=False)
        report.write("\n")
    print(f"{record['source']} checks passed: {path.name}")


if __name__ == "__main__":
    main()
