#!/usr/bin/env python3
"""Compare local decision-only checkpoint round trips on independent snapshot copies."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import hashlib
import json
import math
import os
from pathlib import Path
import re
import resource
import selectors
import shutil
import signal
import stat
import statistics
import subprocess
import sys
import tempfile
from threading import Event
import time
import tomllib

import yaml


COUNTS = (0, 16, 80)
MIB = 1 << 20
SNAPSHOT_BYTES = 64 * MIB
SNAPSHOT_ENTRIES = 20_000
FRAME_BYTES = 32 * MIB
CHILD_FILE_BYTES = 128 * MIB
SCRATCH_RESERVE = 4 * CHILD_FILE_BYTES
GOAL_PREFIX = "g:rejudge-pair:"
PHASE = re.compile(rb"jazyk-checkpoint phase=([a-z][a-z0-9_]*) elapsed_us=([0-9]{1,20})")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def file_digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def small_read(path, limit=FRAME_BYTES):
    with path.open("rb") as file:
        data = file.read(limit + 1)
    require(len(data) <= limit, f"file exceeds {limit} bytes: {path}")
    return data


def yaml_map(path):
    data = yaml.safe_load(small_read(path))
    require(isinstance(data, dict), f"expected a YAML mapping: {path}")
    return data


def inventory(root):
    """Return (relative path, byte size, SHA-256), with None size for directories."""
    rows, dirs = [], [Path()]
    total = 0
    while dirs:
        parent = dirs.pop()
        with os.scandir(root / parent) as entries:
            for entry in entries:
                path = parent / entry.name
                size, checksum = None, None
                require(len(rows) < SNAPSHOT_ENTRIES, "snapshot has too many entries")
                require(entry.name not in {".git", ".env"} and not entry.name.endswith(".env"),
                        f"version-control or environment file in snapshot: {path}")
                info = entry.stat(follow_symlinks=False)
                if stat.S_ISDIR(info.st_mode):
                    dirs.append(path)
                else:
                    require(stat.S_ISREG(info.st_mode), f"snapshot needs regular files: {path}")
                    size = info.st_size
                    total += size
                    require(total <= SNAPSHOT_BYTES, "snapshot exceeds 64 MiB")
                    checksum = hashlib.sha256(small_read(root / path, size)).hexdigest()
                rows.append((path.as_posix(), size, checksum))
    return sorted(rows), total


def copy_snapshot(source, target, rows):
    target.mkdir()
    for name, size, checksum in rows:
        path = target / name
        if size is None:
            path.mkdir()
            continue
        data = small_read(source / name, size)
        require(len(data) == size and hashlib.sha256(data).hexdigest() == checksum,
                f"snapshot changed: {name}")
        path.write_bytes(data)


def validate_snapshot(project):
    config = tomllib.loads(small_read(project / ".jazyk/jazyk.toml", MIB).decode())
    sets = config.get("sets", [])
    require(len(sets) == 1, "snapshot must configure exactly one document set")
    set_id = sets[0].get("id", "")
    require(re.fullmatch(r"[a-zA-Z0-9_-]+", set_id), "invalid document set ID")
    out = project / ".jazyk" / set_id
    require(yaml_map(out / "store.yaml").get("version") == 7, "expected a version 7 store")
    local = out / "local"
    control = yaml_map(local / "control.yaml")
    require(all(control.get(stage) == "manual" for stage in ("compile", "generate")),
            "snapshot control must set compile and generate to manual")
    for name in (".committing", "pending-commit.json"):
        require(not (local / name).exists(), f"remove transient state when preparing snapshot: {name}")
    for name in ("open", "workers", "runs"):
        require(not any((local / name).glob("*")), f"snapshot contains {name} records")
    return out, set_id


def read_outcomes(path, count=80):
    rows = json.loads(small_read(path, MIB))
    require(isinstance(rows, list) and len(rows) == count, f"supply exactly {count} outcomes")
    goals = set()
    for row in rows:
        require(isinstance(row, dict) and set(row) == {"goal", "justification"},
                "each outcome needs goal and justification")
        goal, reason = row["goal"], row["justification"]
        require(isinstance(goal, str) and goal.startswith(GOAL_PREFIX) and goal not in goals,
                f"invalid or repeated pair goal: {goal!r}")
        pair_members(goal.removeprefix(GOAL_PREFIX))
        require(isinstance(reason, str) and reason == reason.strip() and reason,
                f"{goal}: expected a nonempty, trimmed justification")
        goals.add(goal)
    return rows


def pair_members(target):
    members = target.split("~")
    require(len(members) == 2 and members[0] < members[1]
            and all(re.fullmatch(r"req:[^\s~]+", member) for member in members),
            f"invalid canonical pair ID: {target}")
    return members


def limit_child_files():
    _, hard = resource.getrlimit(resource.RLIMIT_FSIZE)
    limit = CHILD_FILE_BYTES if hard == resource.RLIM_INFINITY else min(hard, CHILD_FILE_BYTES)
    resource.setrlimit(resource.RLIMIT_FSIZE, (limit, limit))


class Mcp:
    def __init__(self, process, timeout):
        self.process = process
        self.timeout = timeout
        self.request_id = 0
        self.stdout, self.stderr = bytearray(), bytearray()
        self.selector = selectors.DefaultSelector()
        for stream in (process.stdin, process.stdout, process.stderr):
            os.set_blocking(stream.fileno(), False)
        self.selector.register(process.stdout, selectors.EVENT_READ, self.stdout)
        self.selector.register(process.stderr, selectors.EVENT_READ, self.stderr)

    def pump(self, deadline, label, pending=b""):
        remaining = deadline - time.perf_counter()
        events = self.selector.select(remaining) if remaining > 0 else []
        if not events:
            raise TimeoutError(f"timed out during {label}")
        for key, _ in events:
            if key.fileobj is self.process.stdin:
                pending = pending[os.write(key.fd, pending):]
                continue
            data = os.read(key.fd, 64 * 1024)
            if not data:
                self.selector.unregister(key.fileobj)
            buffer = key.data
            buffer.extend(data)
            limit = FRAME_BYTES if buffer is self.stdout else MIB
            require(len(buffer) <= limit, f"{label}: MCP output exceeded {limit} bytes")
        return pending

    def send(self, payload, deadline, label):
        stream = self.process.stdin
        self.selector.register(stream, selectors.EVENT_WRITE)
        try:
            pending = memoryview(payload)
            while pending:
                pending = self.pump(deadline, label, pending)
        finally:
            self.selector.unregister(stream)

    def rpc(self, method, params, label, sent=None):
        self.request_id += 1
        payload = wire({"jsonrpc": "2.0", "method": method, "params": params, "id": self.request_id})
        require(len(payload) <= FRAME_BYTES, f"{label}: request exceeds the frame limit")
        start = time.perf_counter()
        deadline = start + self.timeout
        self.send(payload, deadline, label)
        if sent is not None:
            sent.set()
        received = 0
        while True:
            end = self.stdout.find(b"\n")
            if end < 0:
                require(self.process.stdout in self.selector.get_map(), f"{label}: MCP closed stdout")
                self.pump(deadline, label)
                continue
            elapsed = time.perf_counter() - start
            response = json.loads(self.stdout[:end])
            del self.stdout[:end + 1]
            received += end + 1
            require(received <= FRAME_BYTES, f"{label}: MCP response traffic exceeded the frame limit")
            require(isinstance(response, dict), f"{label}: expected a JSON-RPC object")
            if "id" not in response and "method" in response:
                continue
            if response.get("id") != self.request_id or "result" not in response:
                raise ValueError(f"{label}: unexpected JSON-RPC reply: {str(response)[:500]}")
            return response["result"], {"seconds": elapsed, "requestBytes": len(payload),
                                        "responseBytes": end + 1}

    def call(self, name, args, expected_error=None, sent=None):
        result, sample = self.rpc("tools/call", {"name": name, "arguments": args}, name, sent)
        require(isinstance(result, dict), f"{name}: expected an MCP tool result")
        value = result.get("structuredContent")
        if value is None:
            content = result.get("content")
            require(isinstance(content, list) and content and isinstance(content[0], dict)
                    and isinstance(content[0].get("text"), str), f"{name}: expected JSON tool content")
            value = json.loads(content[0]["text"])
        require(isinstance(value, dict), f"{name}: expected a JSON tool object")
        error = value.get("error")
        if expected_error:
            require(isinstance(error, dict) and error.get("rule") == expected_error,
                    f"{name}: expected {expected_error}, got {str(value)[:500]}")
        elif result.get("isError") or error:
            raise ValueError(f"{name} failed: {str(value)[:500]}")
        return value, sample

    def finish(self):
        self.process.stdin.close()
        deadline = time.perf_counter() + self.timeout
        while self.selector.get_map():
            self.pump(deadline, "MCP exit")
        code = self.process.wait(timeout=max(0, deadline - time.perf_counter()))
        require(code == 0, f"MCP exited with status {code}")

    def phases(self):
        phases = [{"phase": match[1].decode(), "elapsedUs": int(match[2])}
                  for line in self.stderr.splitlines() if (match := PHASE.fullmatch(line))]
        require(len(phases) <= 1024, "too many checkpoint phase lines")
        return phases


def wire(message):
    return json.dumps(message, separators=(",", ":")).encode() + b"\n"


@contextmanager
def serving(binary, project, set_id, scratch, timeout, trace=False):
    home = scratch / "home"
    home.mkdir(exist_ok=True)
    log_blocker = scratch / "no-transcript"
    log_blocker.touch()
    # The native transcript writer skips logging when its directory cannot be opened.
    env = {"HOME": str(home), "PATH": os.defpath, "TMPDIR": str(scratch),
           "JAZYK_LOG_DIR": str(log_blocker)}
    if trace:
        env["JAZYK_TRACE_CHECKPOINT"] = "1"
    with subprocess.Popen([binary, "mcp", "compile", "--set", set_id, "--all-tools"],
                          cwd=project, env=env, bufsize=0, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True,
                          preexec_fn=limit_child_files) as process:
        mcp = Mcp(process, timeout)
        try:
            mcp.rpc("initialize", {"protocolVersion": "2024-11-05", "capabilities": {},
                                   "clientInfo": {"name": "checkpoint-benchmark", "version": "1"}},
                    "initialize")
            mcp.send(wire({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                     time.perf_counter() + timeout, "initialized notification")
            yield mcp
            mcp.finish()
        finally:
            mcp.selector.close()
            if process.poll() is None:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass


def ready_goals(board):
    return sorted(row["id"] for row in board["goals"]
                  if row["ready"] is True and row["state"] in ("open", "parked"))


def durable_state(out):
    build = out / "local/build.yaml"
    if not build.is_file():
        build = out / "build.yaml"
    generation = yaml_map(build)["generation"] if build.is_file() else 0
    journals = {path.name: file_digest(path) for path in (out / "local/journal").glob("g*.yaml")}
    decisions, sizes = {}, {}
    for path in (out / "graph/decisions/pairs").rglob("*.yaml"):
        if path.name.startswith("."):
            continue
        row = yaml_map(path)
        identity = row["id"]
        require(identity not in decisions, f"duplicate decision identity: {identity}")
        decisions[identity] = row
        sizes[identity] = path.stat().st_size
    return generation, journals, decisions, sizes


def check_durable(before, after, out, outcomes):
    generation, old_journals, old_decisions, _ = before
    after_generation, journals, decisions, sizes = after
    require(after_generation == generation + (1 if outcomes else 0), "unexpected durable generation change")
    require(all(journals.get(key) == value for key, value in old_journals.items()),
            "an existing journal generation changed")
    require(all(decisions.get(key) == value for key, value in old_decisions.items()),
            "an existing pair decision changed")
    new_decisions = {key: value for key, value in decisions.items() if key not in old_decisions}
    expected = {row["goal"].removeprefix(GOAL_PREFIX) for row in outcomes}
    require(set(new_decisions) == expected,
            f"unexpected durable decision identities: {sorted(set(new_decisions) ^ expected)[:8]}")
    for key, decision in new_decisions.items():
        hashes = decision["statements"]
        require(decision["verdict"] == "consistent" and isinstance(hashes, dict)
                and set(hashes) == set(pair_members(key))
                and all(isinstance(h, str) and re.fullmatch(r"[0-9a-f]{16}", h) for h in hashes.values()),
                f"invalid consistent decision or statement hashes for {key}")
    new_journals = journals.keys() - old_journals.keys()
    if not outcomes:
        require(not new_journals, "the no-op control added a journal generation")
        return new_decisions, [], {"decisionBytes": 0, "journalBytes": 0}
    journal = f"g{after_generation}.yaml"
    require(new_journals == {journal}, f"expected one new journal generation, found {sorted(new_journals)[:8]}")
    path = out / "local/journal" / journal
    entry = yaml_map(path)
    require(entry["kind"] == "session" and entry["generation"] == after_generation
            and entry["mutations"] == [], "expected a decision-only session journal")
    expected_rows = [{**row, "evidence": {"verdict": "consistent"}} for row in outcomes]
    resolved = sorted(entry["resolved_goals"], key=lambda row: row["goal"])
    require(resolved == sorted(expected_rows, key=lambda row: row["goal"]),
            "journal resolutions differ from the requested goals, justifications, or evidence")
    return new_decisions, resolved, {"decisionBytes": sum(sizes[key] for key in expected),
                                     "journalBytes": path.stat().st_size}


def goal_endpoints(goals):
    return {member for goal in goals if goal.startswith(GOAL_PREFIX)
            for member in pair_members(goal.removeprefix(GOAL_PREFIX))}


def checkpoint_with_peer(primary, peer, peer_outcome, primary_ids, arguments):
    board, _ = peer.call("goals", {"full": True})
    goal = peer_outcome["goal"]
    batches = [batch for batch in board["batches"]
               if goal in {row["id"] for row in batch["goals"]}]
    require(len(batches) == 1, "peer outcome is not in one ready batch")
    batch = batches[0]
    ids = [row["id"] for row in batch["goals"]]
    require(all(pair.startswith(GOAL_PREFIX) for pair in ids)
            and not (goal_endpoints(ids) & goal_endpoints(primary_ids)),
            "peer batch must contain only pairs with endpoints disjoint from the primary batch")
    claim, _ = peer.call("begin_goals", {"batch": batch["id"]})
    require(claim["goals"] == batch["goals"], "peer claim changed scope")
    sent = Event()
    with ThreadPoolExecutor(max_workers=1) as executor:
        pending = executor.submit(primary.call, "done", arguments, sent=sent)
        require(sent.wait(primary.timeout), "primary done request was not sent")
        outstanding = not pending.done()
        staged, sample = peer.call("settle_pairs", {"verdicts": [{**peer_outcome, "verdict": "consistent"}]})
        done = pending.result()
    require(staged["settled"] == [goal], "peer did not accept its prepared outcome")
    abandoned, _ = peer.call("abandon_goals", {"reason": "End the contention probe without committing."})
    require(abandoned["abandoned"] == claim["batch"], "peer batch was not abandoned")
    return done, {**sample, "primaryDoneOutstandingAtStart": outstanding}


def trial(binary, project, scratch, outcomes, count, timeout, trace, peer_outcome=None):
    out, set_id = validate_snapshot(project)
    before = durable_state(out)
    replay_ids = {row["goal"] for row in outcomes}
    selected = outcomes[:count]
    selected_ids = {row["goal"] for row in selected}
    with serving(binary, project, set_id, scratch, timeout, trace) as mcp:
        board, _ = mcp.call("goals", {"full": True})
        ready_before = ready_goals(board)
        require(board["generation"] == before[0], "initial board advanced the snapshot generation")
        require(replay_ids <= set(ready_before), "the supplied 80 pair goals must all be ready")
        batches = [batch for batch in board["batches"]
                   if replay_ids <= {goal["id"] for goal in batch["goals"]}]
        require(len(batches) == 1, "the supplied 80 pair goals must share one ready batch")
        batch = batches[0]
        claim, claim_sample = mcp.call("begin_goals", {"batch": batch["id"]})
        require(claim["batch"] == batch["id"] and claim["goals"] == batch["goals"],
                "claimed scope differs from the selected board batch")
        claim_ids = [goal["id"] for goal in claim["goals"]]
        samples = {"claim": claim_sample, "settle": None, "peerStage": None}
        if count:
            verdicts = [{**row, "verdict": "consistent"} for row in selected]
            settled, samples["settle"] = mcp.call("settle_pairs", {"verdicts": verdicts})
            require(settled["settled"] == [row["goal"] for row in selected]
                    and settled["results"] == [{"goal": row["goal"], "verdict": "consistent"}
                                               for row in selected]
                    and sorted(settled["open"]) == sorted(set(claim_ids) - selected_ids),
                    "settle_pairs did not accept exactly the requested mutation-free verdicts")
        arguments = {"checkpoint": True, "summary": "Record pair judgments."}
        if count and peer_outcome:
            with serving(binary, project, set_id, scratch, timeout) as peer:
                (done, samples["done"]), samples["peerStage"] = checkpoint_with_peer(
                    mcp, peer, peer_outcome, claim_ids, arguments
                )
        else:
            done, samples["done"] = mcp.call(
                "done", arguments, expected_error=None if count else "empty-checkpoint"
            )
        if count:
            require(done["committed"] is True and done["applied"] == 0 and not done.get("failed")
                    and not done.get("unsaved") and not done.get("recoveryWarning")
                    and done["generation"] == before[0] + 1 and sorted(done["resolved"]) == sorted(selected_ids),
                    "done did not commit exactly the requested outcomes with zero mutations")
        else:
            abandoned, _ = mcp.call("abandon_goals", {"reason": "End zero-outcome control."})
            require(abandoned["abandoned"] == batch["id"] and abandoned["dropped"] == 0,
                    "zero-outcome control did not abandon an untouched batch")
    durable = durable_state(out)
    with serving(binary, project, set_id, scratch, timeout) as reader:
        final_board, _ = reader.call("goals", {"full": True})
    after = durable_state(out)
    require(after == durable and final_board["generation"] == after[0], "verification read changed durable state")
    ready_after = ready_goals(final_board)
    require(not selected_ids.intersection(ready_after), "a committed pair remains ready")
    require(not selected_ids.intersection(row["id"] for row in final_board["goals"]),
            "a committed pair remains on the board")
    if not count:
        require(ready_after == ready_before, "zero-outcome control changed the ready IDs")
    decisions, resolutions, bytes_on_disk = check_durable(before, after, out, selected)
    verification = {"beforeGeneration": before[0], "afterGeneration": after[0],
                    "claimedIds": claim_ids, "beforeReadyIds": ready_before, "afterReadyIds": ready_after,
                    "decisions": decisions, "resolutions": resolutions, "tailVerdict": "verdict" in done}
    return verification, {"calls": samples, "durableBytes": bytes_on_disk,
                          "phases": mcp.phases() if trace else []}


def benchmark(args):
    source = args.snapshot.resolve(strict=True)
    scratch = args.scratch.resolve(strict=True) if args.scratch else Path(tempfile.gettempdir()).resolve()
    require(not scratch.is_relative_to(source), "scratch directory must be outside the snapshot")
    rows, size = inventory(source)
    validate_snapshot(source)
    outcomes = read_outcomes(args.outcomes)
    peer_path = getattr(args, "peer_outcome", None)
    peer_outcome = read_outcomes(peer_path, 1)[0] if peer_path else None
    binaries = {label: getattr(args, label).resolve(strict=True) for label in ("baseline", "candidate")}
    report = {"snapshotSha256": digest(rows), "snapshotBytes": size, "snapshotEntries": len(rows),
              "outcomesSha256": digest(outcomes), "phaseTrace": args.phase_trace,
              "binaries": {label: {"path": str(path), "sha256": file_digest(path)}
                           for label, path in binaries.items()}, "cases": {}}
    if peer_outcome:
        report["peerOutcomeSha256"] = digest(peer_outcome)
    initial = None
    for count in COUNTS:
        reference = None
        case = {"samples": {label: [] for label in binaries}}
        for repetition in range(args.repeat):
            order = list(binaries) if (repetition + COUNTS.index(count)) % 2 == 0 else list(reversed(binaries))
            for label in order:
                context = f"{count} outcomes, repetition {repetition + 1}, {label}"
                print(context, file=sys.stderr, flush=True)
                try:
                    require(shutil.disk_usage(scratch).free >= size + SCRATCH_RESERVE,
                            "scratch filesystem has insufficient free space")
                    with tempfile.TemporaryDirectory(prefix="jazyk-checkpoint-", dir=scratch) as directory:
                        root = Path(directory)
                        project = root / "project"
                        copy_snapshot(source, project, rows)
                        trial_args = [binaries[label], project, root, outcomes, count,
                                      args.timeout, args.phase_trace]
                        verification, sample = (trial(*trial_args, peer_outcome=peer_outcome)
                                                if peer_outcome else trial(*trial_args))
                    start = {key: verification[key] for key in ("beforeGeneration", "claimedIds", "beforeReadyIds")}
                    if initial is None:
                        initial = start
                    require(start == initial, "initial generation, claimed IDs, or ready IDs differ")
                    if reference is None:
                        reference = verification
                    differences = [key for key in reference if reference[key] != verification[key]]
                    require(not differences, f"parity mismatch in {', '.join(differences)}")
                except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError, yaml.YAMLError) as error:
                    raise ValueError(f"{context}: {error}") from error
                case["samples"][label].append(sample)
        case["verification"] = {key: {"count": len(value), "sha256": digest(value)}
                                if isinstance(value, (list, dict)) else value for key, value in reference.items()}
        case["medianSeconds"] = {
            label: {call: statistics.median(row["calls"][call]["seconds"] for row in samples)
                    for call in ("claim", "settle", "done", "peerStage") if samples[0]["calls"].get(call) is not None}
            for label, samples in case["samples"].items()
        }
        report["cases"][str(count)] = case
    require(inventory(source) == (rows, size), "source snapshot changed during the benchmark")
    for label, path in binaries.items():
        require(file_digest(path) == report["binaries"][label]["sha256"],
                f"the {label} binary changed during the benchmark")
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("baseline", "candidate", "snapshot", "outcomes"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--scratch", type=Path, help="parent directory for disposable trials")
    parser.add_argument("--repeat", type=int, default=3, help="repetitions per binary and workload (1–10)")
    parser.add_argument("--timeout", type=float, default=120, help="per-call timeout in seconds (up to 600)")
    parser.add_argument("--phase-trace", action="store_true", help="capture checkpoint phases from stderr")
    parser.add_argument("--peer-outcome", type=Path, help="JSON array with one prepared outcome in a disjoint ready batch")
    args = parser.parse_args()
    if not 1 <= args.repeat <= 10 or not math.isfinite(args.timeout) or not 0 < args.timeout <= 600:
        parser.error("expected 1–10 repetitions and a timeout greater than zero and at most 600 seconds")
    try:
        report = benchmark(args)
    except (OSError, ValueError, KeyError, TypeError, yaml.YAMLError) as error:
        parser.exit(1, f"checkpoint benchmark: {error}\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
