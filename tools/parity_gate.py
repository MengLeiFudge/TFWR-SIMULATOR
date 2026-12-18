#!/usr/bin/env python3
"""Replay captured original-runtime traces against a tfwr-sim build.

Each case is a fixture and a trace recorded by running the game's own
Core/Utils DLLs headless on that fixture. Script fixtures (scripts, settings
and the entropy the original game used) replay through `tfwr-sim
verify-runtime`, which compares every scheduler snapshot: simulated time,
floating-point bits, resources, drone state, random-stream positions, output
and goals. World fixtures (a seed and a list of farm actions) replay through
`verify-world`, or `verify-mining` for Mining DLC ones, which compare the full
farm state after every action.

    python3 tools/parity_gate.py BIN CORPUS_DIR PAIRS_JSON [--jobs 14] [--expect PASSED.json]

PAIRS_JSON lists [fixture, trace] paths relative to CORPUS_DIR; a case is
named "fixture -> trace", since one fixture can have several traces. The
fixtures were captured with the bundle in CORPUS_DIR/assets-fixture. With
--expect, the gate fails if any case listed there (cases a reference build
passed) fails. --write PASSED.json records the passing cases.
"""
import argparse
import json
import os
import re
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("corpus")
    parser.add_argument("pairs")
    parser.add_argument("--jobs", type=int, default=os.cpu_count())
    parser.add_argument("--expect")
    parser.add_argument("--write")
    options = parser.parse_args()
    pairs = json.load(open(options.pairs))
    assets = os.path.join(options.corpus, "assets-fixture")

    def command(fixture):
        keys = json.load(open(fixture))
        if "source" in keys or "modules" in keys:
            return "verify-runtime"
        if "mining_trace" in keys:
            return "verify-mining"
        if "actions" in keys:
            return "verify-world"
        return "verify-runtime"

    def run(pair):
        fixture, trace = (os.path.join(options.corpus, path) for path in pair)
        began = time.perf_counter()
        try:
            result = subprocess.run(
                [options.binary, command(fixture), os.path.join(assets, "data.json"),
                 os.path.join(assets, "binding.json"), fixture, trace],
                capture_output=True, text=True, timeout=900,
            )
            text = result.stdout + result.stderr
            passed = result.returncode == 0 and re.fullmatch(
                r"PASS: [0-9]+ [a-z]+ snapshots\s*", result.stdout) is not None
        except subprocess.TimeoutExpired:
            passed, text = False, "timeout"
        return f"{pair[0]} -> {pair[1]}", passed, time.perf_counter() - began, text.strip()[-400:]

    began = time.perf_counter()
    with ThreadPoolExecutor(options.jobs) as pool:
        results = list(pool.map(run, pairs))
    passed = sorted(name for name, ok, _, _ in results if ok)
    print(f"{len(passed)}/{len(results)} cases pass in {time.perf_counter() - began:.1f} s")
    regressions = []
    if options.expect:
        expected = set(json.load(open(options.expect)))
        regressions = sorted(expected - set(passed))
        for name, ok, _, text in results:
            if name in regressions:
                print(f"REGRESSION {name}: {text}")
        gained = set(passed) - expected
        print(f"{len(expected)} expected, {len(regressions)} regressions, {len(gained)} newly passing")
    else:
        for name, ok, _, text in results:
            if not ok:
                print(f"fail {name}: {text[:200]}")
    if options.write:
        json.dump(passed, open(options.write, "w"), indent=1)
    raise SystemExit(1 if regressions else 0)


if __name__ == "__main__":
    main()
