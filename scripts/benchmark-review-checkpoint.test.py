"""Exercise the complete runner with two local stdio test doubles."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest


SCRIPT = Path(__file__).with_name("benchmark-review-checkpoint.py").resolve()


def write(path, contents):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(contents)


def test_double(variant):
    out = Path(".jazyk/test")
    outcomes = json.loads(Path("pairs.json").read_text())
    goals = [{"id": row["goal"], "target": row["goal"].split(":", 2)[2],
              "kind": "rejudge-pair", "mandatory": True} for row in outcomes]
    goals.append({"id": "g:review-entity:ent:keep-open", "target": "ent:keep-open",
                  "kind": "review-entity", "mandatory": True})
    peer_file = Path("peer.json")
    peer_outcome = json.loads(peer_file.read_text())[0] if peer_file.exists() else None
    peer_goal = ({"id": peer_outcome["goal"], "target": peer_outcome["goal"].split(":", 2)[2],
                  "kind": "rejudge-pair", "mandatory": True} if peer_outcome else None)
    build = out / "local/build.yaml"
    initial_generation = int(build.read_text().split()[1])
    decisions = out / "graph/decisions/pairs"
    closed = {"g:rejudge-pair:" + json.loads(path.read_text())["id"] for path in decisions.glob("*.yaml")}
    settled = []
    batch_id = None
    for line in sys.stdin:
        request = json.loads(line)
        if "id" not in request:
            continue
        if request["method"] == "initialize":
            result = {"protocolVersion": "2024-11-05"}
        else:
            name = request["params"]["name"]
            args = request["params"]["arguments"]
            if name == "goals":
                remaining = [goal for goal in goals if goal["id"] not in closed]
                board = [{**goal, "ready": True, "state": "open"} for goal in remaining]
                if variant == "bad-ready" and closed:
                    board[-1]["ready"] = False
                batches = [{"id": "b7-1", "goals": remaining}]
                if peer_goal:
                    board.append({**peer_goal, "ready": True, "state": "open"})
                    batches.append({"id": "b7-2", "goals": [peer_goal]})
                value = {"generation": initial_generation, "goals": board,
                         "batches": batches}
            elif name == "begin_goals":
                batch_id = args["batch"]
                assert (batch_id == "b7-1" or (batch_id == "b7-2" and peer_goal)) and initial_generation == 7
                if variant == "stall":
                    print('{"jsonrpc":"2.0",', end="", flush=True)
                    time.sleep(15)
                value = {"batch": batch_id, "goals": [peer_goal] if batch_id == "b7-2" else goals}
            elif name == "settle_pairs":
                settled = args["verdicts"]
                if batch_id == "b7-2":
                    assert len(settled) == 1
                    expected_outcomes = [peer_outcome]
                else:
                    assert len(settled) in (16, 80)
                    expected_outcomes = outcomes
                for actual, expected in zip(settled, expected_outcomes):
                    assert actual == {**expected, "verdict": "consistent"}
                ids = [row["goal"] for row in settled]
                results = [{"goal": goal, "verdict": "consistent"} for goal in ids]
                if variant == "bad-settle":
                    results[-1] = {"goal": ids[-1], "error": {"rule": "pair-diagnostic-open"}}
                value = {"settled": ids, "results": results,
                         "open": [goal["id"] for goal in goals if goal["id"] not in ids]}
            elif name == "done":
                assert args["checkpoint"] is True and "beginNext" not in args
                if peer_outcome and settled:
                    time.sleep(0.2)
                if variant == "candidate" and os.environ.get("JAZYK_TRACE_CHECKPOINT") == "1":
                    print("jazyk-checkpoint phase=apply elapsed_us=12", file=sys.stderr)
                    print("ordinary diagnostic", file=sys.stderr)
                    print("jazyk-checkpoint phase=apply elapsed_us=8", file=sys.stderr)
                    print("jazyk-checkpoint phase=done elapsed_us=25", file=sys.stderr)
                if not settled:
                    value = {"error": {"rule": "empty-checkpoint"}}
                    if variant == "bad-zero":
                        build.write_text("generation: 8\n")
                else:
                    resolved = []
                    for index, row in enumerate(settled):
                        target = row["goal"].split(":", 2)[2]
                        hashes = dict.fromkeys(target.split("~"), "abcd0123456789ef")
                        if variant == "bad-hash" and index == 0:
                            hashes[next(iter(hashes))] = "abcd0123456789ed"
                        write(decisions / f"pair{index}.yaml", json.dumps({
                            "id": target, "verdict": "consistent", "statements": hashes,
                        }))
                        resolved.append({"goal": row["goal"], "justification": row["justification"],
                                         "evidence": {"verdict": "consistent"}})
                    if variant == "bad-journal":
                        resolved[-1]["justification"] = "Different justification."
                    build.write_text("generation: 8\n")
                    write(out / "local/journal/g8.yaml", json.dumps({
                        "generation": 8, "kind": "session", "mutations": [], "resolved_goals": resolved,
                    }))
                    value = {"committed": True, "applied": 0, "generation": 8,
                             "resolved": [row["goal"] for row in reversed(settled)]}
            elif name == "abandon_goals":
                assert not settled or batch_id == "b7-2"
                value = {"abandoned": batch_id, "dropped": 0}
            else:
                raise AssertionError(f"unexpected tool {name}")
            result = {"content": [{"text": json.dumps(value), "type": "text"}], "isError": "error" in value}
        print('{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}', flush=True)
        reply = json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": result})
        print(reply[:20], end="", flush=True)
        print(reply[20:], flush=True)


class CheckpointBenchmark(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.snapshot = self.root / "snapshot"
        self.scratch = self.root / "scratch"
        self.scratch.mkdir()
        write(self.snapshot / ".jazyk/jazyk.toml", 'version = 1\n[[sets]]\nid = "test"\nname = "Test"\n')
        self.local = self.snapshot / ".jazyk/test/local"
        write(self.local.parent / "store.yaml", "version: 7\n")
        write(self.local / "control.yaml", "compile: manual\ngenerate: manual\n")
        write(self.local / "build.yaml", "generation: 7\n")
        write(self.local / "run.yaml", "changes: []\n")
        write(self.local / "journal/g7.yaml", "generation: 7\n")
        rows = [{"goal": f"g:rejudge-pair:req:base-{i:02d}~req:companion-{i:02d}",
                 "justification": f"The two fixture statements describe independent behaviors for pair {i}."}
                for i in range(80)]
        self.outcomes = self.snapshot / "pairs.json"
        write(self.outcomes, json.dumps(rows))

    def run_benchmark(self, variant="candidate", *extra):
        for label, behavior in (("baseline", "baseline"), ("candidate", variant)):
            binary = self.root / label
            write(binary, f"#!{sys.executable}\nimport runpy\n"
                          f"runpy.run_path({str(Path(__file__).resolve())!r})['test_double']({behavior!r})\n")
            binary.chmod(0o755)
        return subprocess.run(
            [sys.executable, "-B", SCRIPT, "--baseline", self.root / "baseline",
             "--candidate", self.root / "candidate", "--snapshot", self.snapshot,
             "--outcomes", self.outcomes, "--scratch", self.scratch, "--repeat", "1", *extra],
            capture_output=True, text=True, timeout=15,
        )

    def test_same_snapshot_all_counts_and_repeated_nested_phases(self):
        result = self.run_benchmark("candidate", "--phase-trace", "--repeat", "2")
        self.assertEqual(result.returncode, 0, result.stderr)
        cases = json.loads(result.stdout)["cases"]
        self.assertEqual(list(cases), ["0", "16", "80"])
        for count in (0, 16, 80):
            case = cases[str(count)]
            facts = case["verification"]
            self.assertEqual(facts["afterGeneration"], 8 if count else 7)
            self.assertEqual(facts["decisions"]["count"], count)
            self.assertEqual(facts["resolutions"]["count"], count)
            self.assertEqual(facts["afterReadyIds"]["count"], 81 - count)
            self.assertEqual(len(case["samples"]["baseline"]), 2)
            self.assertFalse(case["samples"]["baseline"][0]["phases"])
            sample = case["samples"]["candidate"][0]
            self.assertEqual([row["phase"] for row in sample["phases"]], ["apply", "apply", "done"])
            self.assertEqual([row["elapsedUs"] for row in sample["phases"]], [12, 8, 25])
            self.assertGreater(sample["calls"]["done"]["responseBytes"], 0)
            self.assertEqual(sample["calls"]["settle"] is None, count == 0)
            self.assertEqual(sample["durableBytes"]["journalBytes"] == 0, count == 0)
        self.assertEqual((self.local / "build.yaml").read_text(), "generation: 7\n")
        self.assertEqual(list(self.scratch.iterdir()), [])

    def test_fails_on_semantic_differences(self):
        for variant, message in [("bad-hash", "parity mismatch in decisions"),
                                 ("bad-ready", "parity mismatch in afterReadyIds"),
                                 ("bad-journal", "journal resolutions differ"),
                                 ("bad-settle", "did not accept exactly"),
                                 ("bad-zero", "unexpected durable generation change")]:
            with self.subTest(variant=variant):
                result = self.run_benchmark(variant)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn(message, result.stderr)
                self.assertEqual(result.stdout, "")
                self.assertEqual(list(self.scratch.iterdir()), [])

    def test_partial_frame_times_out_and_cleans_up(self):
        result = self.run_benchmark("stall", "--timeout", "0.5")
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("timed out during begin_goals", result.stderr)
        self.assertEqual(list(self.scratch.iterdir()), [])

    def test_peer_stages_during_primary_done_and_leaves_no_durable_decision(self):
        peer = self.snapshot / "peer.json"
        write(peer, json.dumps([{"goal": "g:rejudge-pair:req:peer-first~req:peer-second",
                                 "justification": "Both peer behaviors can hold independently."}]))
        result = self.run_benchmark("candidate", "--peer-outcome", peer)
        self.assertEqual(result.returncode, 0, result.stderr)
        cases = json.loads(result.stdout)["cases"]
        for count in (0, 16, 80):
            case = cases[str(count)]
            sample = case["samples"]["candidate"][0]["calls"]["peerStage"]
            self.assertEqual(case["verification"]["decisions"]["count"], count)
            if count:
                self.assertTrue(sample["primaryDoneOutstandingAtStart"])
                self.assertGreater(sample["requestBytes"], 0)
            else:
                self.assertIsNone(sample)

    def test_rejects_symlink_before_running_either_binary(self):
        (self.snapshot / "external").symlink_to(self.root)
        result = self.run_benchmark()
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("snapshot needs regular files", result.stderr)
        self.assertNotIn("repetition 1", result.stderr)


if __name__ == "__main__":
    unittest.main()
