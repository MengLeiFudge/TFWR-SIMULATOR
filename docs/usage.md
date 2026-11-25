# Usage

## Run a script

```sh
tfwr-engine my_script.py
tfwr-engine my_script.py --json > result.json
```

The filename is a UTF-8 `.py` script from *The Farmer Was Replaced*. Script output goes to stdout. Simulated time and error messages go to stderr. `--json` sends the complete report to stdout, including exact simulated nanoseconds and item totals.

The entry's folder supplies sibling modules. Add another file with `--module path/to/helper.py`. Add `--no-siblings` to keep only the entry and explicit modules.

## Locate the game

The first invocation looks in common Steam libraries and caches the data it needs. Pass `--game-root PATH` if autodetection misses your Steam installation. You can also set `TFWR_GAME_ROOT` or refresh the cache explicitly.

```sh
tfwr-engine extract --game-root "path/to/The Farmer Was Replaced"
```

Choose another cache with `--assets-dir PATH` or `TFWR_ASSETS_DIR`. A local `.tfwr/` directory takes priority over the default user cache. The default is `%LOCALAPPDATA%\TFWR-RUST` on Windows and `$XDG_CACHE_HOME/tfwr-rust` or `~/.cache/tfwr-rust` on Linux.

Automatic setup supports Steam build `26732695`. Previously extracted bundles from supported build `26462009` also work with `--assets-dir`.

## Try an offline leaderboard

```sh
tfwr-engine list leaderboards
tfwr-engine my_hay_script.py --leaderboard hay_single
tfwr-engine my_hay_script.py --leaderboard hay_single --seed 1 --count 500 --jobs 8
```

Batch workers each run independent worlds. Results stay in seed order. A batch passes when every seed reaches its goal and finishes with one drone. There is no online submission.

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
tfwr-engine my_script.py --simulation start.json --seed 1
tfwr-engine my_script.py --max-simulated-ns 60000000000
tfwr-engine list items
tfwr-engine list unlocks
```

Use `--mining-dlc` for Mining scenarios. Run `tfwr-engine --help` for the full command list.
