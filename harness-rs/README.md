# CCXT Harness in Rust

The desktop app in `harness/` (Electron), rebuilt in Rust to compare the two. One process, native drawing with GPUI, and the CCXT Rust crates. It follows the Electron app as of its first version; order types beyond market and limit, Telegram and the OpenRouter price list came later and are not here.

- `crates/engine`: accounts and limits, the single path every order takes, market data, strategies, backtests, watches, news, MCP and the AI. No interface code.
- `crates/app`: the window.

## Run

```bash
cargo run --release                                                      # every exchange, needs about 16 GB of memory to build
cargo run --profile quick --no-default-features --features few           # eight exchanges and two prediction markets, for developing
./bundle-mac.sh                                                          # dist/CCXT Harness RS.app
```

On a Mac without the full Xcode, add `--features runtime_shaders`. Data lives in `~/Library/Application Support/CCXT Harness RS`, apart from the Electron app; `HARNESS_DATA=<folder>` uses another folder and another set of keychain entries. Both apps read the same `desk/` files. `HARNESS_TIMING=1` prints how long the first frame took.

## Differences from the Electron app

- Strategies and panels run in QuickJS inside the process. Electron runs QuickJS as WebAssembly, which is a stronger wall. Here the limits are no network, files or timers, a memory cap and a time cap.
- Custom panels return a description of what to draw instead of HTML, so panels written for one app do not open in the other.
- On a Mac, closing the window leaves strategies running and the Dock menu can halt them. There is no menu bar icon. On Linux and Windows, closing the window quits.

## Test

```bash
cargo test --profile quick --no-default-features --features few
```

The tests need no network: limits, approvals, halting, paper fills, strategies, backtests, watches, MCP, and the AI loop against a scripted model.

## Compare with Electron

`bench/measure.swift` starts a Mac app on a given data folder and measures it from outside: time until its window is on screen, memory and processor time of all its processes. `bench/desk` is the desk both apps are measured on. `bench/backtest.ts` and `cargo run --release -p harness-engine --example backtest` run the same backtest.
