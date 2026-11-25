# TFWR-RUST

An unofficial, standalone headless simulator for *The Farmer Was Replaced*.

`tfwr-engine` executes existing game-language scripts directly from exact script bytes with no compiler step. After extracting data from your local copy of the game, the Rust engine runs standalone with no Unity runtime, Steam process, renderer, or game DLLs.

## Prerequisites

- Rust 1.99 or newer
- Python 3.10 or newer (Python 3.12 is recommended for the asset extractor)
- A local copy of *The Farmer Was Replaced* on Steam build `26732695` (historical build `26462009` is also recognized)

## Quick Start

1. Build the `tfwr-engine` binary.

```bash
cargo build --release --locked
```

2. Install the Python extractor dependencies (`UnityPy` and `TypeTreeGeneratorAPI`).

```bash
python -m pip install -r requirements.txt
```

3. Extract game data from your local installation into `.tfwr/`.

```bash
python tools/tfwr.py extract --game-root "PATH_TO_THE_FARMER_WAS_REPLACED"
```

4. Run a script.

```bash
python tools/tfwr.py run examples/hello.py
```

The example prints a greeting and its simulated time. By default, `run` uses seed 1, an empty inventory, and the entry script's folder as the module workspace. Extracted assets live in `.tfwr/`. You can omit `--game-root` when Steam installed the game in a library the extractor can find.

## Common Flags

### Custom assets directory

Pass `--assets-dir PATH` on `extract` or `run` to override the default `.tfwr/` location.

```bash
python tools/tfwr.py extract --game-root "PATH_TO_THE_FARMER_WAS_REPLACED" --assets-dir ./assets
python tools/tfwr.py run examples/hello.py --assets-dir ./assets
```

### Explicit module imports

Repeat `--module PATH` to include modules from other directories. Add `--no-siblings` to restrict the workspace to the entry and explicit modules.

```bash
python tools/tfwr.py run examples/hello.py --module path/to/helpers.py --module path/to/extra.py
```

### Custom simulation setup

Pass `--simulation PATH` with a JSON file defining starting `items`, `unlocks`, and `globals`, along with `--seed`.

```json
{
  "items": {
    "hay": 100
  },
  "unlocks": [
    "speed"
  ],
  "globals": {
    "target": 500
  }
}
```

```bash
python tools/tfwr.py run examples/hello.py --simulation sim.json --seed 1
```

### Leaderboard runs and seed batches

Use `python tools/tfwr.py list leaderboards` to see category names. To test your own qualifying strategy, pass `--leaderboard` for a single run or add `--count` and `--jobs` for a parallel batch. A batch succeeds when every seed reaches the goal and finishes with one drone.

```bash
python tools/tfwr.py run path/to/your_hay_script.py --leaderboard hay_single --seed 1
python tools/tfwr.py run path/to/your_hay_script.py --leaderboard hay_single --seed 1 --count 500 --jobs 8
```

Use `--mining-dlc` for Mining scenarios. The `list` command also accepts `items` and `unlocks` for custom simulation setup.

### Simulated time cap and engine path

Pass `--max-simulated-ns` to cap simulated duration and `--engine PATH` to select a specific `tfwr-engine` binary.

```bash
python tools/tfwr.py run examples/hello.py --max-simulated-ns 60000000000 --engine target/release/tfwr-engine
```

## Notes on Execution and Parity

### Local asset extraction and SHA binding

Extraction reads your local installation of *The Farmer Was Replaced* and validates the game files against a supported SHA binding. Steam build `26732695` is supported, and historical build `26462009` is also recognized. No game assets are stored in this repository.

### Simulated time and wall time

Simulated time measures the in-game clock produced by script operations and world actions. Wall time measures elapsed time on your machine. Add `--json` for the complete result, including exact simulated nanoseconds, resource totals, and per-seed outcomes.

### Independent runs and production entropy

Each run and each seed in a batch executes an independent world with fresh production entropy from the operating system.

### Validation scope and authority

Measured parity evidence lives in [docs/validation.md](docs/validation.md). That evidence applies to the tested fixtures run under the same inputs. The live game remains the authority for gameplay behavior, and official leaderboard submission happens only inside the live game.

## Notices and License

TFWR-RUST uses the [MIT license](LICENSE). See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for third-party attributions.
