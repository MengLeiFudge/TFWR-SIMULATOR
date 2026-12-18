# Usage

## Run a script

```sh
tfwr-sim my_script.py
tfwr-sim my_script.py --json > result.json
```

The filename is a UTF-8 `.py` script from *The Farmer Was Replaced*. Script output goes to stdout. Simulated time and error messages go to stderr. `--json` sends the complete report to stdout, including exact simulated nanoseconds and item totals.

The entry's folder supplies sibling modules. Add another file with `--module path/to/helper.py`. Add `--no-siblings` to keep only the entry and explicit modules.

## Locate the game

The first invocation looks in common Steam libraries and caches the data it needs. Pass `--game-root PATH` if autodetection misses your Steam installation. You can also set `TFWR_GAME_ROOT` or refresh the cache explicitly.

```sh
tfwr-sim extract --game-root "path/to/The Farmer Was Replaced"
```

Choose another cache with `--assets-dir PATH` or `TFWR_ASSETS_DIR`. A local `.tfwr/` directory takes priority over the default user cache. The default is `%LOCALAPPDATA%\TFWR-SIMULATOR` on Windows and `$XDG_CACHE_HOME/tfwr-simulator` or `~/.cache/tfwr-simulator` on Linux.

Automatic setup supports Steam build `26732695`. Previously extracted bundles from supported build `26462009` also work with `--assets-dir`.

## Test across seeds

```sh
tfwr-sim list leaderboards
tfwr-sim my_hay_script.py --leaderboard hay_single
tfwr-sim my_hay_script.py --leaderboard hay_single --seed 1 --count 500
```

`--count N` runs seeds `--seed` through `--seed + N - 1` on all logical CPUs (choose fewer with `--jobs`). Each seed is an independent world. A leaderboard seed passes when the script finishes, meets the goal and ends with one drone; a custom simulation seed passes when it finishes. The summary reports the pass rate, mean, percentiles and the best and worst seeds, and groups failures by error and line. The exit status is nonzero if any seed fails.

- `--csv FILE` writes one row per seed.
- `--json` prints every seed's full report.
- `--fail-fast` stops starting new seeds after the first failure.
- `--repeatable` derives each world's entropy from its seed. The game itself uses OS entropy, so this does not predict real runs; it makes reruns and A/B comparisons see identical worlds.

## Web UI

```sh
tfwr-sim ui [--port 7341] [--no-open]
```

The page lists your game save folders. Pick one (or type any folder, or upload files), choose the entry script, leaderboard and seed range, and press Run. Folders are re-read on every run, so edits made in the game or an editor are picked up. Results stream in as seeds finish. The server listens only on 127.0.0.1 and refuses requests from other sites.

## Set up a simulation

The default starts with seed 1 and an empty inventory. Use `--simulation start.json` to supply starting items, unlocks, globals, or achievement hats. The accepted keys are `items`, `unlocks`, `globals`, and `achievement_hats`.

```json
{
  "items": {"hay": 100},
  "unlocks": ["speed"],
  "globals": {"target": 500}
}
```

```sh
tfwr-sim my_script.py --simulation start.json --seed 1
tfwr-sim my_script.py --max-simulated-ns 60000000000
tfwr-sim list items
tfwr-sim list unlocks
```

Use `--mining-dlc` for Mining scenarios. Run `tfwr-sim --help` for the full command list.

## Build a faster binary

A profile-guided build trained on your own scripts typically runs 1.05x to 1.2x faster than the plain release build. Results are unchanged.

```sh
rustup component add llvm-tools
python3 tools/pgo_build.py path/to/hay.py:hay path/to/maze.py:maze path/to/carrots.py:carrots
```

Each argument is an entry script and its leaderboard; append `:mining` for the Mining DLC. Train on the kinds of scripts you run, ideally a mix of single- and multi-drone routes. The binary is written to `target/pgo/release/tfwr-sim`.

Batches keep each worker's heap in large pages, so a large multi-drone route can use over a hundred megabytes per worker. Pass a smaller `--jobs` if memory is tight.
