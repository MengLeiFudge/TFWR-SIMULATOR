# TFWR Simulator

Test *The Farmer Was Replaced* scripts across hundreds of seeds in seconds, without the game open. The simulator is written in Rust and reproduces the game's own rules, timing and randomness. It reads the game data from your Steam copy on the first run.

## Quick start

With [Rust 1.99 or newer](https://rustup.rs/) installed, run this from the repository.

```sh
cargo install --path . --locked
tfwr-sim examples/hello.py
```

You'll see the script's output and simulated time.

```text
Hello from TFWR Simulator!
Finished at 1.000000000 s simulated
```

## Test a script across many seeds

Point the simulator at your entry script. It also loads the other scripts in that folder, as the game does with a save.

```sh
tfwr-sim path/to/Saves/Save0/hay_single.py --leaderboard hay_single --count 500
```

```text
hay_single: 500 of 500 seeds (1..=500) on 16 worker(s) in 0.430 s (1162 runs/s)
  passed 500 of 500
  simulated time  mean 2:49.773  sd 3.012 s
                  p10 2:45.877  median 2:49.717  p90 2:53.760
                  best 2:41.449 (seed 413)  worst 2:58.971 (seed 427)
```

Failing seeds are grouped by error and source line. Add `--csv results.csv` for one row per seed or `--json` for full reports.

## Use the web UI

```sh
tfwr-sim ui
```

This opens a local page where you pick a save folder (or upload scripts), choose a leaderboard and a seed range, and run. It shows the time distribution and a per-seed table, and clicking a seed shows its output and error. The page is served only on `127.0.0.1`.

## Notes

- If Steam is somewhere unusual, add `--game-root "path/to/The Farmer Was Replaced"` on the first run.
- Automatic setup supports Steam build `26732695`.
- For the fastest binary, build it profile-guided on your own scripts with `tools/pgo_build.py` ([how](docs/usage.md#build-a-faster-binary)).
- The game draws fresh OS entropy for every run, so the same seed can give different worlds. `--repeatable` derives the entropy from the seed instead, so two scripts (or two versions of one) can be compared on identical worlds.
- TFWR Simulator is unofficial and runs locally against your own copy of the game. There is no online submission.

[More options](docs/usage.md) · [Timing and parity](docs/validation.md) · [MIT license](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.md)
