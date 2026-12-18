# Validation

TFWR Simulator is an unofficial simulator for existing game scripts. The measurements here use Steam build `26732695` and its matching Core, Utils, and asset files.

## Gameplay parity

The release candidate passed 482 original-runtime fixtures covering 5,125 scheduler snapshots and 4,165 separate language assertions. It also matched both checkpoints for a separate Dinosaur fixture that ran to 3,600 simulated seconds. Every timed Linux run matched the original runtime on initial and final state, scheduler steps, simulated time, and goal completion.

The x86-64 Windows build ran the quick start and matched all five timed workloads against the original runtime's recorded checkpoints. The full fixture replay used x86-64 WSL. Independently launched production runs can differ because a numeric seed alone does not fix the game's entropy.

The Rust extractor reproduced all 282 catalogue records in order, including exact floating-point bits. The freshly generated bundle passed the same 482-fixture replay and the direct CLI completed all 500 Hay Single seeds.

## Performance

### Against the game's own runtime

Vanilla is the game's own Core and Utils DLLs, run headless under its Unity Mono runtime on Windows. Both engines ran the same five fixtures with the same scripts, seed and entropy, each pinned to one logical CPU of the same Ryzen 7 5800X PC. The simulator ran under WSL. Vanilla timings date from 2026-11-19 on Steam build `26732695`. The simulator timings are from commit `bed54ea`. Each figure is a median: three fresh processes for vanilla, five for the simulator. Wall time includes startup, loading and the initial and final state captures. Every simulator run reproduced vanilla's initial state, every scheduler step, the step indices and goal completion exactly.

| Fixture | Vanilla | Simulator | Simulator (PGO) | Speedup | Speedup (PGO) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Dynamic module reads and calls | 2.156 s | 0.068 s | 0.058 s | 32× | 37× |
| Hay | 2.701 s | 0.117 s | 0.098 s | 23× | 28× |
| Ores | 3.101 s | 0.177 s | 0.179 s | 18× | 17× |
| Fastest Reset | 16.727 s | 0.606 s | 0.525 s | 28× | 32× |
| Dinosaur | 44.784 s | 0.150 s | 0.126 s | 299× | 355× |

The geometric mean is **40× faster than vanilla**, or **46×** for the PGO build. The execution phase alone, excluding startup, gives 41× and 47×. Each simulator run is recorded in [benchmarks.json](benchmarks.json).

### Throughput by route

These figures were measured on a Ryzen 7 5800X under WSL2, with seven cores exposed, at commit `bed54ea`. The default build comes from `cargo build --release`. The profile-guided (PGO) build was trained on one seed each of the Carrots, Maze, Pumpkins, Fastest Reset and Sunflowers routes, the same steps [`tools/pgo_build.py`](usage.md#build-a-faster-binary) runs.

Each route ran consecutive seeds from seed 1 on one worker pinned to one core, with the game's normal OS entropy. Wall time per seed is the median of three runs and includes process startup and loading the game data. Every seed met its goal.

| Leaderboard | Seeds | Mean simulated time | Default build | PGO build | Faster than real time (PGO) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Cactus | 20 | 7.2 s | 14.8 ms | 13.1 ms | 550× |
| Cactus Single | 100 | 10.5 s | 1.06 ms | 0.93 ms | 11,400× |
| Carrots | 5 | 3:00.1 | 645 ms | 586 ms | 307× |
| Carrots Single | 100 | 3:41.7 | 25.1 ms | 21.0 ms | 10,600× |
| Dinosaur | 20 | 13:04.9 | 110 ms | 89.4 ms | 8,780× |
| Fastest Reset | 5 | 24:41.6 | 704 ms | 620 ms | 2,390× |
| Fastest Underground Reset (Mining DLC) | 5 | 19:57.6 | 619 ms | 545 ms | 2,200× |
| Hay | 20 | 1:47.6 | 94.4 ms | 78.9 ms | 1,360× |
| Hay Single | 100 | 2:50.3 | 3.79 ms | 3.05 ms | 55,800× |
| Maze | 5 | 28.7 s | 1,685 ms | 1,478 ms | 19× |
| Maze Single | 100 | 1:46.8 | 10.7 ms | 9.35 ms | 11,400× |
| Pumpkins | 5 | 6:48.5 | 789 ms | 688 ms | 593× |
| Pumpkins Single | 100 | 7:33.9 | 18.5 ms | 15.6 ms | 29,200× |
| Sunflowers | 5 | 2:51.0 | 568 ms | 496 ms | 345× |
| Wood | 5 | 3:37.7 | 253 ms | 222 ms | 980× |
| Wood Single | 100 | 3:57.6 | 12.3 ms | 10.9 ms | 21,800× |

Maze is the slowest relative to the game. That route regenerates a full-size maze about every 5 ms of game time, about 5,500 mazes per run. Every maze cell sets an entity, draws random numbers and schedules a growth timer, and stopped timers stay in the game's timer heap because they decide the order of timers due at the same instant.

Five runs each of 500 consecutive Hay Single seeds measured batch throughput. Each worker had its own physical core. Wall times are medians and include preparation and the report.

| Workers | Default build | Runs per second | PGO build | Runs per second |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 1.878 s | 266 | 1.477 s | 339 |
| 2 | 0.948 s | 527 | 0.758 s | 659 |
| 4 | 0.502 s | 997 | 0.408 s | 1,226 |
| 7 | 0.361 s | 1,384 | 0.288 s | 1,736 |

Seven workers finished the batch **5.2× faster** than one. Each simulation runs on one thread with the game's ordered scheduler, so extra workers speed up batches, not single runs. [Per-run measurements](benchmarks.json)

## Local checks

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-targets --all-features
```

Use `tfwr-sim extract --assets-dir .tfwr` to prepare the local integration tests.

```sh
TFWR_LIVE_ASSETS="$PWD/.tfwr" cargo test --locked --all-features --lib runtime::phases::tests -- --ignored
TFWR_LIVE_ASSETS="$PWD/.tfwr" cargo test --locked --all-features --test live -- --ignored
```

The differential CLI accepts a locally captured vanilla fixture and trace.

```sh
tfwr-sim verify-runtime .tfwr/data.json .tfwr/binding.json fixture.json vanilla-trace.json
```

The original captured traces and game files stay outside Git. The tracked tests run without those files. The full vanilla fixture check requires an existing local corpus and matching game build.
