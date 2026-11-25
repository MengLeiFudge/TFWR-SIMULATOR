import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

from extract_assets import extract, find_game_root

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_ASSETS = ROOT / ".tfwr"
SCENARIO_FIELDS = {"items", "unlocks", "globals", "achievement_hats"}
MODULE_NAME = re.compile(r"[a-zA-Z_][a-zA-Z_0-9]*\Z")


def add_asset_option(parser):
    parser.add_argument("--assets-dir", type=Path, default=DEFAULT_ASSETS,
                        help="directory holding data.json and binding.json (default: repo .tfwr/)")


def inputs(directory):
    data = directory / "data.json"
    binding = directory / "binding.json"
    if not data.is_file() or not binding.is_file():
        raise ValueError(f"No extracted game data in {directory}. Run python tools/tfwr.py extract first.")
    return data.resolve(), binding.resolve()


def find_engine(explicit):
    extension = ".exe" if os.name == "nt" else ""
    if explicit:
        candidate = Path(explicit).expanduser()
        if candidate.is_file():
            return candidate.resolve()
        if extension and not candidate.suffix and candidate.with_suffix(extension).is_file():
            return candidate.with_suffix(extension).resolve()
        found = shutil.which(explicit)
        if found:
            return Path(found).resolve()
        raise ValueError(f"Engine not found at {explicit}")

    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    candidate = target / "release" / f"tfwr-engine{extension}"
    if candidate.is_file():
        return candidate.resolve()
    found = shutil.which("tfwr-engine")
    if found:
        return Path(found).resolve()
    raise ValueError("Engine not found. Run cargo build --release --locked or pass --engine.")


def read_sources(entry, extras, include_siblings):
    entry = entry.resolve()
    paths = []
    if include_siblings:
        paths = [path for path in sorted(entry.parent.glob("*.py"))
                 if path.is_file() and path != entry and MODULE_NAME.fullmatch(path.stem)]
    paths.extend(path.resolve() for path in extras)
    paths.append(entry)
    sources = {}
    registered = {}
    for path in paths:
        name = path.stem
        if not MODULE_NAME.fullmatch(name) or path.suffix != ".py":
            raise ValueError(f"Expected a game module named like my_script.py, got {path}")
        if name in registered:
            if registered[name] == path:
                continue
            raise ValueError(f"Module {name} refers to both {registered[name]} and {path}")
        sources[name] = path.read_bytes().decode("utf-8")
        registered[name] = path
    return sources


def request_for(args):
    sources = read_sources(args.entry, args.module, not args.no_siblings)
    entry = args.entry.resolve().stem
    manifest = {
        "mode": "normal",
        "entry": entry,
        "rng_references": [],
        "modules": {
            name: {"output_sha256": hashlib.sha256(source.encode("utf-8")).hexdigest()}
            for name, source in sources.items()
        },
    }
    request = {
        "schema": "tfwr-rust-run-v1",
        "mode": "normal",
        "rng_policies": False,
        "entry": entry,
        "sources": sources,
        "seed": args.seed,
        "installed_dlcs": int(args.mining_dlc),
        "compiler_manifest": manifest,
    }
    if args.leaderboard:
        request["leaderboard"] = args.leaderboard
    else:
        request.update(items={}, unlocks=[])
        if args.simulation:
            config = json.loads(args.simulation.read_text(encoding="utf-8-sig"))
            if not isinstance(config, dict) or config.keys() - SCENARIO_FIELDS:
                raise ValueError("Simulation JSON must contain only items, unlocks, globals, and achievement_hats.")
            request.update(config)
    if args.max_simulated_ns is not None:
        request["max_simulated_ns"] = args.max_simulated_ns
    return request


def run(args):
    if not 0 <= args.seed <= 2**31 - 1:
        raise ValueError("--seed must be a nonnegative int32.")
    if args.count is not None and (not args.leaderboard or not 1 <= args.count <= 2**31 - args.seed):
        raise ValueError("--count requires --leaderboard and a positive seed range within int32.")
    if args.jobs is not None and (args.count is None or args.jobs < 1):
        raise ValueError("--jobs requires --count and a positive worker count.")
    if args.max_simulated_ns is not None and not 0 <= args.max_simulated_ns <= 2**63 - 1:
        raise ValueError("--max-simulated-ns must be a nonnegative int64.")
    engine = find_engine(args.engine)
    data, binding = inputs(args.assets_dir)
    request = request_for(args)
    with tempfile.TemporaryDirectory(prefix="tfwr-run-") as temporary:
        path = Path(temporary) / "request.json"
        path.write_text(json.dumps(request, ensure_ascii=True, allow_nan=False), encoding="utf-8")
        action = "run" if args.count is None else "run-batch"
        command = [str(engine), action, str(data), str(binding), str(path)]
        if args.count is not None:
            command.extend([str(args.count), "--jobs", str(args.jobs or 1)])
        if args.json:
            return subprocess.run(command).returncode
        result = subprocess.run(command, stdout=subprocess.PIPE)
    if result.stdout:
        print_report(json.loads(result.stdout))
    return result.returncode


def print_report(report):
    if "runs" in report:
        print(f"Completed {report['completed']} seeds with {report.get('workers', 1)} worker(s) "
              f"in {report['wall_seconds']:.3f} s wall time")
        return
    for value in report.get("output", []):
        print(value)
    simulated = report["simulated_ns"] / 1_000_000_000
    print(f"{report['status'].replace('_', ' ').capitalize()} at {simulated:.9f} s simulated")
    if report.get("goal_met") is False and report.get("leaderboard"):
        print("Leaderboard goal was not reached")
    error = report.get("error")
    if error:
        location = error.get("location") or {}
        position = location.get("position", location)
        module = location.get("module") or error.get("module")
        where = f" ({module}.py, line {position['line']})" if module and "line" in position else ""
        print(f"{error['key']}{where}", file=sys.stderr)


def list_names(args):
    data, _ = inputs(args.assets_dir)
    document = json.loads(data.read_text(encoding="utf-8"))
    kind, key = {
        "leaderboards": ("LeaderboardSO", "leaderboardName"),
        "items": ("ItemSO", "itemName"),
        "unlocks": ("UnlockSO", "unlockName"),
    }[args.kind]
    for name in sorted({
        row["fields"][key] for row in document["objects"]
        if row["type"] == kind and row["fields"].get(key) and row["fields"].get("enabled", True)
    }):
        print(name)


def main():
    parser = argparse.ArgumentParser(description="Run The Farmer Was Replaced scripts locally.")
    commands = parser.add_subparsers(dest="command", required=True)
    extract_options = commands.add_parser("extract", help="extract data from your own game installation")
    extract_options.add_argument("--game-root", type=Path, help="Steam game folder or its _Data subfolder")
    add_asset_option(extract_options)

    run_options = commands.add_parser("run", help="simulate an existing game-language script")
    run_options.add_argument("entry", type=Path)
    run_options.add_argument("--module", type=Path, action="append", default=[], help="include an extra module")
    run_options.add_argument("--no-siblings", action="store_true", help="include only the entry and explicit modules")
    run_options.add_argument("--json", action="store_true", help="print the complete JSON report")
    run_options.add_argument("--engine", help="tfwr-engine executable (default: release build)")
    run_options.add_argument("--seed", type=int, default=1)
    run_options.add_argument("--mining-dlc", action="store_true", help="include the Mining DLC")
    run_options.add_argument("--max-simulated-ns", type=int)
    scenario = run_options.add_mutually_exclusive_group()
    scenario.add_argument("--simulation", type=Path, help="JSON with initial items, unlocks, and globals")
    scenario.add_argument("--leaderboard", help="offline category setup")
    run_options.add_argument("--count", type=int, help="run this many consecutive leaderboard seeds")
    run_options.add_argument("--jobs", type=int, help="maximum seed workers for a batch (default: 1)")
    add_asset_option(run_options)

    list_options = commands.add_parser("list", help="list names available in your extracted catalogue")
    list_options.add_argument("kind", choices=["leaderboards", "items", "unlocks"])
    add_asset_option(list_options)
    args = parser.parse_args()
    try:
        if args.command == "extract":
            extract(find_game_root(args.game_root), args.assets_dir)
        elif args.command == "list":
            list_names(args)
        else:
            return run(args)
    except (OSError, ValueError, ImportError) as error:
        parser.error(str(error))
    return 0


if __name__ == "__main__":
    sys.exit(main())
