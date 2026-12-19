# TFWR Simulator

Runs *The Farmer Was Replaced* scripts without the game, with exactly the game's results, 11× to 295× faster.

![Wall time for one run of each leaderboard route: simulator vs the game's own engine](docs/benchmark.png)

One run of each leaderboard route on a Ryzen 7 9800X3D. Every run matched the game exactly ([details](docs/validation.md)).

## Install

1. Install [Rust](https://rustup.rs/) 1.99 or newer.
2. Build and install:

   ```sh
   git clone https://github.com/ProtonDev-sys/TFWR-SIMULATOR
   cd TFWR-SIMULATOR
   cargo install --path . --locked
   ```

3. Test a script on 500 seeds, or open the web UI:

   ```sh
   tfwr-sim path/to/Saves/Save0/hay_single.py --leaderboard hay_single --count 500
   tfwr-sim ui
   ```

Unofficial: the first run reads the game data from your own Steam copy. If it isn't found, add `--game-root "path/to/The Farmer Was Replaced"`.

[Usage](docs/usage.md) · [MIT license](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.md)
