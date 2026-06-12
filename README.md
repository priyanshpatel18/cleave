# CLEAVE

CLEAVE is an on-chain options venue on Solana, built on [MagicBlock](https://www.magicblock.xyz/) ephemeral rollups so market makers can quote at centralized-exchange speed. Cash-settled European options, configurable expiries, CLOB matching per strike, sub-50ms cancel-replace.

L1's ~400ms blocks let takers pick market makers off faster than MMs can refresh quotes. CLEAVE runs the hot path (order book + marks) inside a MagicBlock ephemeral rollup with ~1ms blocks, while custody and settlement stay on the Solana base layer.

## Workspace structure

| Directory | What it contains |
| --- | --- |
| [`programs/cleave`](./programs/cleave) | Anchor program — the on-chain protocol: Market, per-strike order book (CLOB), Position/Portfolio, marks, oracle observations, settlement. |
| [`app`](./app) | Next.js trader UI and MM dashboard — option chain grid, IV smile chart, position panel, MM quote heatmap. See [`app/README.md`](./app/README.md). |
| [`backend`](./backend) | Off-chain Rust services (indexer, gateway, keeper, liquidator, settlement, pricing, MM, lister, monitor, hedger). See [`backend/README.md`](./backend/README.md). |
| [`sdk`](./sdk) | Generated TypeScript + Rust client SDKs (Codama, one IDL → two clients). See [`sdk/README.md`](./sdk/README.md). |
| [`tests`](./tests) | Anchor integration tests (mocha + chai). |
| [`scripts`](./scripts) | Developer utilities (e.g. creating a dev USDC mint). |

## How it fits together

- **Base layer** owns custody and settlement; accounts on the hot path are delegated to the **MagicBlock ER**, which owns order matching and mark updates.
- The **program** ([`programs/cleave`](./programs/cleave)) is the single source of truth — one IDL drives both the TypeScript and Rust SDKs.
- The **backend** services crank the venue (oracle samples, greeks, settlement) and stream live market data to the **app** over a compact binary protocol.

## Prerequisites

- [Rust](https://rustup.rs/) + [Anchor](https://www.anchor-lang.com/docs/installation) for the program and backend.
- [Bun](https://bun.sh/) for the app, SDK tooling, and workspace scripts.

## Quick start

```bash
# 1. Install JS dependencies
bun install

# 2. Build the Anchor program
anchor build

# 3. Run the trader UI
cd app && bun dev        # http://localhost:3000
```

For the off-chain services, see [`backend/README.md`](./backend/README.md).

## Common commands

### Program

```bash
anchor build
anchor test                                  # mocha + chai against a local validator
cargo clippy -p cleave -- -D warnings
```

### App (`app/`)

```bash
cd app
bun dev          # dev server with hot reload
bun run build    # production build
bun lint
```

### Backend (`backend/`)

```bash
bun run backend:up       # Postgres (Docker)
bun run backend:build    # cargo build (whole backend workspace)
bun run backend:all      # Postgres + build + every service, prefixed logs
```

### SDK (`sdk/`)

```bash
bun run sdk:idl          # refresh target/idl/cleave.json from the program
bun run sdk:gen          # regenerate TS + Rust SDKs from the IDL
```

See [`sdk/README.md`](./sdk/README.md) for pipeline details.

## License

MIT — see [`LICENSE`](./LICENSE).
