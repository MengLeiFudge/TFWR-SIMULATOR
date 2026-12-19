# Validation

TFWR Simulator is an unofficial simulator for existing game scripts. The measurements here use Steam build `26732695` and its matching Core, Utils, and asset files.

## Gameplay parity

The release candidate passed 482 original-runtime fixtures covering 5,125 scheduler snapshots and 4,165 separate language assertions. It also matched both checkpoints for a separate Dinosaur fixture that ran to 3,600 simulated seconds. Every timed Linux run matched the original runtime on initial and final state, scheduler steps, simulated time, and goal completion.

The x86-64 Windows build ran the quick start and matched the original runtime on all 19 timed route fixtures below. The full fixture replay used x86-64 WSL. Independently launched production runs can differ because a numeric seed alone does not fix the game's entropy.

The Rust extractor reproduced all 282 catalogue records in order, including exact floating-point bits. The freshly generated bundle passed the same 482-fixture replay and the direct CLI completed all 500 Hay Single seeds.

## Performance

### Against the game's own runtime

Vanilla is the game's own Core and Utils DLLs, run headless under its Unity Mono runtime. Both engines ran one fixture per leaderboard route on 2026-12-19. Each fixture holds that route's promoted script as transpiled for submission, with a fixed seed and entropy, and runs until the route meets its goal. Every process was pinned to one logical CPU of the same Ryzen 7 9800X3D under Windows 11 and ran alone. The simulator is the native Windows build of commit `0becc64`. The default build comes from `cargo build --release`. The PGO build was trained on one seed each of Carrots, Maze, Pumpkins, Fastest Reset and Sunflowers.

Each figure is a median: three fresh processes for vanilla, and seven for each simulator build, alternating between builds. Wall time covers the whole process, including startup, loading, and the initial and final state captures. Every simulator run reproduced vanilla's initial state, every scheduler step, the step indices and goal completion exactly. Vanilla's three runs agreed with each other, and with a separate vanilla run on a Ryzen 7 5800X.

| Route | Vanilla | Simulator | Simulator (PGO) | Speedup | Speedup (PGO) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Cactus | 3.350 s | 0.059 s | 0.057 s | 57× | 59× |
| Cactus Single | 0.497 s | 0.038 s | 0.037 s | 13× | 14× |
| Carrots | 15.247 s | 0.540 s | 0.496 s | 28× | 31× |
| Carrots Single | 0.912 s | 0.076 s | 0.070 s | 12× | 13× |
| Dinosaur | 33.989 s | 0.133 s | 0.115 s | 256× | 295× |
| Dynamite (Mining DLC) | 65.733 s | 4.877 s | 4.613 s | 13× | 14× |
| Dynamite Single (Mining DLC) | 1.281 s | 0.120 s | 0.120 s | 11× | 11× |
| Fastest Reset | 17.242 s | 0.586 s | 0.527 s | 29× | 33× |
| Fastest Underground Reset (Mining DLC) | 10.899 s | 0.499 s | 0.449 s | 22× | 24× |
| Hay | 1.899 s | 0.108 s | 0.093 s | 18× | 20× |
| Hay Single | 0.353 s | 0.025 s | 0.024 s | 14× | 15× |
| Maze | 38.134 s | 2.182 s | 1.786 s | 17× | 21× |
| Maze Single | 0.663 s | 0.053 s | 0.050 s | 13× | 13× |
| Pumpkins | 17.498 s | 0.641 s | 0.563 s | 27× | 31× |
| Pumpkins Single | 0.553 s | 0.037 s | 0.036 s | 15× | 15× |
| Sunflowers | 13.896 s | 0.445 s | 0.395 s | 31× | 35× |
| Sunflowers Single | 0.790 s | 0.051 s | 0.051 s | 15× | 16× |
| Wood | 4.774 s | 0.229 s | 0.205 s | 21× | 23× |
| Wood Single | 0.746 s | 0.064 s | 0.061 s | 12× | 12× |

The geometric mean is **21× faster than vanilla**, or **23×** for the PGO build. The execution phase alone, excluding startup, gives 29× and 33×. Single-drone routes take about a second or less in either engine, so startup dominates their wall time. Outside the execution phase, vanilla spends 0.28 to 0.64 s on these routes starting Mono, loading the game and compiling the scripts. The simulator spends 21 to 58 ms. The multi-drone routes average 30×, or 34× with PGO.

Of the multi-drone routes, Dynamite is the closest to the game. Its drones spawn constantly, and each spawn deep-copies the route's global state, so the simulator's time goes to allocating and copying rather than to running script.

Running eight of these processes at once, one per physical core, made both engines about 25% slower per run, and Dynamite's simulator runs more than twice as slow. The table uses runs made one at a time. Each run is recorded in [benchmarks.json](benchmarks.json).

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
