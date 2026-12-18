#!/usr/bin/env python3
"""Build a profile-guided tfwr-sim binary, trained on your own scripts.

The optimiser lays out and inlines code by how your scripts actually run it.
Results stay identical; only speed changes (typically 1.05x to 1.2x).

    python3 tools/pgo_build.py TRAIN [TRAIN ...] [--seeds 2]

Each TRAIN is either `path/to/entry.py:leaderboard` (add `:mining` for the
Mining DLC) or a workload folder as used by compare_builds.py: a script
workspace with an ENTRY file naming the entry module, named after its
leaderboard, with an optional MINING file. Train on the kinds of scripts you
run; a mix of single- and multi-drone routes works best.

Needs `rustup component add llvm-tools`. The binary is written to
target/pgo/release/tfwr-sim (tfwr-sim.exe on Windows).
"""
import argparse
import os
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXE = ".exe" if os.name == "nt" else ""


def profdata_tool():
    sysroot = subprocess.run(
        ["rustc", "--print", "sysroot"], capture_output=True, text=True, check=True
    ).stdout.strip()
    host = next(
        line.split(":", 1)[1].strip()
        for line in subprocess.run(
            ["rustc", "-vV"], capture_output=True, text=True, check=True
        ).stdout.splitlines()
        if line.startswith("host:")
    )
    tool = os.path.join(sysroot, "lib", "rustlib", host, "bin", "llvm-profdata" + EXE)
    if not os.path.exists(tool):
        sys.exit("llvm-profdata not found: run `rustup component add llvm-tools`")
    return tool


def training_runs(items):
    runs = []
    for item in items:
        if os.path.isdir(item):
            entry = open(os.path.join(item, "ENTRY")).read().strip()
            board = os.path.basename(os.path.normpath(item))
            mining = os.path.exists(os.path.join(item, "MINING"))
            runs.append((os.path.join(item, entry + ".py"), board, mining))
            continue
        path, _, rest = item.rpartition(".py:")
        if not path:
            sys.exit(f"expected SCRIPT.py:LEADERBOARD or a workload folder: {item}")
        board, _, flag = rest.partition(":")
        if flag not in ("", "mining"):
            sys.exit(f"unknown training flag {flag!r} in {item}")
        runs.append((path + ".py", board, flag == "mining"))
    return runs


def build(target, rustflags):
    environment = dict(os.environ)
    flags = environment.get("RUSTFLAGS", "")
    environment["RUSTFLAGS"] = (flags + " " + rustflags).strip()
    environment["CARGO_TARGET_DIR"] = os.path.join(ROOT, "target", target)
    subprocess.run(
        ["cargo", "build", "--release", "--locked"], cwd=ROOT, env=environment, check=True
    )
    return os.path.join(ROOT, "target", target, "release", "tfwr-sim" + EXE)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("train", nargs="+", help="SCRIPT.py:LEADERBOARD[:mining] or workload folder")
    parser.add_argument("--seeds", type=int, default=2, help="seeds per training script")
    args = parser.parse_args()
    runs = training_runs(args.train)
    tool = profdata_tool()

    profiles = os.path.join(ROOT, "target", "pgo-profiles")
    shutil.rmtree(profiles, ignore_errors=True)
    os.makedirs(profiles)
    instrumented = build("pgo-generate", f"-Cprofile-generate={profiles}")

    for script, board, mining in runs:
        command = [instrumented, script, "--leaderboard", board, "--seed", "1",
                   "--count", str(args.seeds), "--repeatable"]
        if mining:
            command.append("--mining-dlc")
        print("training:", script, board, flush=True)
        result = subprocess.run(command, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
        # Failing seeds still train; a usage or setup error does not.
        if result.returncode not in (0, 1) or result.stderr.startswith("tfwr-sim:"):
            sys.exit(f"training run failed: {result.stderr.strip()}")

    merged = os.path.join(profiles, "merged.profdata")
    subprocess.run([tool, "merge", "-o", merged, profiles], check=True)
    binary = build("pgo", f"-Cprofile-use={merged}")
    print("built", binary)


if __name__ == "__main__":
    main()
