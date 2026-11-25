# Validation

TFWR-RUST is an unofficial simulator for existing game scripts. The measurements here use Steam build `26732695` and its matching Core, Utils, and asset files.

## Gameplay parity

The release candidate passed 482 original-runtime fixtures covering 5,125 scheduler snapshots and 4,165 separate language assertions. It also matched both checkpoints for a separate Dinosaur fixture that ran to 3,600 simulated seconds. Every timed Linux run matched the original runtime on initial and final state, scheduler steps, simulated time, and goal completion.

The x86-64 Windows build ran the quick start and matched all five timed workloads against the original runtime's recorded checkpoints. The full fixture replay used x86-64 WSL. Independently launched production runs can differ because a numeric seed alone does not fix the game's entropy.

The Rust extractor reproduced all 282 catalogue records in order, including exact floating-point bits. The freshly generated bundle passed the same 482-fixture replay and the direct CLI completed all 500 Hay Single seeds.

## Performance

On a Ryzen 7 5800X, five alternating fresh-process runs per workload compared the previous Rust checkout and TFWR-RUST in WSL on one logical CPU. These times include startup and the initial and terminal snapshots.

| Workload | Previous Rust | TFWR-RUST |
| --- | ---: | ---: |
| Dynamic module reads and calls | 0.095 s | 0.091 s |
| Hay | 0.231 s | 0.228 s |
| Ores | 0.307 s | 0.305 s |
| Fastest Reset | 0.955 s | 0.924 s |
| Dinosaur | 1.362 s | 0.295 s |

Dinosaur was **4.62× faster**. The profiler attributed about 80% of its prior CPU cycles to scanning reachable cells. The flat-grid fast path checks connectivity and free-space availability without traversing the grid in depth-first order. The original traversal order is preserved whenever the script can trigger an apple target choice. The remaining differences in the table are small and may reflect measurement variation.

Three trials each ran 500 consecutive Hay Single seeds through the normal batch command. Every seed met the goal and finished with one drone. Multicore runs were limited to seven physical cores available to WSL. The wall times include preparation, simulation, and writing the report.

| Workers | Median wall time | Runs per second |
| ---: | ---: | ---: |
| 1 | 3.828 s | 131 |
| 2 | 1.995 s | 251 |
| 4 | 1.115 s | 448 |
| 7 | 0.806 s | 620 |

The seven-worker batch took **4.75× less time** than the one-worker batch. A single simulation retains the ordered scheduler. [Per-run measurements](benchmarks.json)

## Local checks

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-targets --all-features
```

Use `tfwr-engine extract --assets-dir .tfwr` to prepare the local integration tests.

```sh
TFWR_LIVE_ASSETS="$PWD/.tfwr" cargo test --locked --all-features --lib runtime::phases::tests -- --ignored
TFWR_LIVE_ASSETS="$PWD/.tfwr" cargo test --locked --all-features --test live -- --ignored
```

The differential CLI accepts a locally captured vanilla fixture and trace.

```sh
tfwr-engine verify-runtime .tfwr/data.json .tfwr/binding.json fixture.json vanilla-trace.json
```

The original captured traces and game files stay outside Git. The tracked tests run without those files. The full vanilla fixture check requires an existing local corpus and matching game build.
