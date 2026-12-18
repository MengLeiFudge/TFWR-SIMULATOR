# TFWR-RUST

Run *The Farmer Was Replaced* scripts from your terminal. The Rust executable finds your Steam copy and reads the game data on the first run.

## Run a script

With [Rust 1.99 or newer](https://rustup.rs/) installed, run this from the repository.

```sh
cargo run --release --locked -- examples/hello.py
```

You'll see the script's output and simulated time.

```text
Hello from TFWR Simulator!
Finished at 1.000000000 s simulated
```

To use the command from any folder, install it once with `cargo install --path . --locked`. Then pass your script directly.

```sh
tfwr-sim my_script.py
```

If Steam is somewhere unusual, add `--game-root "path/to/The Farmer Was Replaced"` on the first run. Use `--json` for the full result.

Automatic setup supports Steam build `26732695`. TFWR-RUST is unofficial and runs locally against your own copy of the game.

[More options](docs/usage.md) · [Timing and parity](docs/validation.md) · [MIT license](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.md)
