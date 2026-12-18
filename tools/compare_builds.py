#!/usr/bin/env python3
"""Compare two tfwr-sim builds for exact results and speed.

Each workload is a folder holding a game script workspace and an ENTRY file
naming the entry module; the folder name is the leaderboard. A MINING file
turns on the Mining DLC. Both builds run the
same seeds with --repeatable entropy, so every world is identical and every
per-seed result must match bit for bit: simulated nanoseconds, operation count
bits, item bits, Power, goal, drones, output and error.

    python3 tools/compare_builds.py BASE_BIN NEW_BIN WORKLOADS_DIR \
        [--seeds 50] [--jobs 1] [--only hay,maze] [--repeats 3]

Timing uses each run's execution wall time (world setup and the simulation
loop), summed over seeds, and keeps the best of --repeats batches per build.
Builds alternate within each repeat to spread out machine noise.
"""
import argparse
import json
import os
import statistics
import subprocess
import sys
import time


def signature(row):
    items = {name: item["bits"] for name, item in (row.get("items") or {}).items()}
    error = row.get("error")
    if error:
        error = {key: error.get(key) for key in ("key", "drone", "location", "stack")}
    return {
        "status": row.get("status"),
        "simulated_ns": row.get("simulated_ns"),
        "operations": row.get("global_operations_bits"),
        "power": repr(row.get("used_power")),
        "goal": row.get("goal_met"),
        "drones": row.get("final_drones"),
        "items": items,
        "output": row.get("output_utf16_units"),
        "error": error,
        "events": row.get("events"),
    }


def run(binary, workload, seeds, jobs, first):
    entry = open(os.path.join(workload, "ENTRY")).read().strip()
    board = os.path.basename(workload.rstrip("/"))
    command = [
        binary, os.path.join(workload, entry + ".py"), "--leaderboard", board,
        "--seed", str(first), "--count", str(seeds), "--jobs", str(jobs),
        "--repeatable", "--json",
    ]
    if os.path.exists(os.path.join(workload, "MINING")):
        command.append("--mining-dlc")
    began = time.perf_counter()
    result = subprocess.run(command, capture_output=True, text=True)
    wall = time.perf_counter() - began
    if not result.stdout.strip():
        raise SystemExit(f"{binary} failed on {board}: {result.stderr.strip()}")
    report = json.loads(result.stdout)
    rows = report["runs"]
    execution = sum(row["timing"]["execution_wall_seconds"] for row in rows)
    setup = sum(row["timing"]["initialization_wall_seconds"] for row in rows)
    return {
        "rows": {row["seed"]: signature(row) for row in rows},
        "execution": execution + setup,
        "process": wall,
        "passed": report["passed"],
        "count": len(rows),
    }


def first_difference(a, b):
    for key in a:
        if a[key] != b.get(key):
            return key
    return None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("base")
    parser.add_argument("new")
    parser.add_argument("workloads")
    parser.add_argument("--seeds", type=int, default=50)
    parser.add_argument("--first", type=int, default=1)
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--only", default="")
    parser.add_argument("--json", help="write per-workload results here")
    options = parser.parse_args()
    only = {name for name in options.only.split(",") if name}
    names = sorted(
        name for name in os.listdir(options.workloads)
        if os.path.isfile(os.path.join(options.workloads, name, "ENTRY"))
        and (not only or name in only)
    )
    mismatches = 0
    summary = []
    print(f"{'workload':<20}{'seeds':>6}{'pass':>6}{'base s':>10}{'new s':>10}{'speedup':>9}  results")
    for name in names:
        workload = os.path.join(options.workloads, name)
        best = {"base": None, "new": None}
        reference = {}
        for _ in range(options.repeats):
            for label in ("base", "new"):
                binary = options.base if label == "base" else options.new
                outcome = run(binary, workload, options.seeds, options.jobs, options.first)
                if label in reference and reference[label] != outcome["rows"]:
                    print(f"  {label} build is not deterministic on {name}")
                    mismatches += 1
                reference[label] = outcome["rows"]
                if best[label] is None or outcome["execution"] < best[label]["execution"]:
                    best[label] = outcome
        base, new = reference["base"], reference["new"]
        differing = [seed for seed in base if base[seed] != new.get(seed)]
        if set(base) != set(new):
            differing.append("seed set")
        verdict = "identical"
        if differing:
            mismatches += 1
            seed = differing[0]
            field = first_difference(base[seed], new[seed]) if seed != "seed set" else "seeds"
            verdict = f"DIFFER on {len(differing)} seeds (first: seed {seed}, {field})"
        speedup = best["base"]["execution"] / max(best["new"]["execution"], 1e-12)
        print(
            f"{name:<20}{best['new']['count']:>6}{best['new']['passed']:>6}"
            f"{best['base']['execution']:>10.3f}{best['new']['execution']:>10.3f}"
            f"{speedup:>8.2f}x  {verdict}"
        )
        sys.stdout.flush()
        summary.append({
            "workload": name, "seeds": options.seeds, "passed": best["new"]["passed"],
            "base_seconds": best["base"]["execution"], "new_seconds": best["new"]["execution"],
            "speedup": speedup, "identical": not differing,
        })
    if summary:
        ratio = statistics.geometric_mean([row["speedup"] for row in summary])
        print(f"geometric mean speedup {ratio:.3f}x")
    if options.json:
        with open(options.json, "w") as handle:
            json.dump(summary, handle, indent=1)
    if mismatches:
        print(f"{mismatches} workload(s) with differences")
        sys.exit(1)
    print("all results identical")


if __name__ == "__main__":
    main()
