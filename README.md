# CLEAVE

CLEAVE is the first on-chain options venue on Solana, built on MagicBlock ephemeral rollups so market makers can quote at Binance speed. Cash-settled European options, weekly expiries, CLOB matching per strike, sub-50ms cancel-replace.

Three serious Solana options venues died because L1's 400ms blocks let pros pick MMs off 4× faster than MMs could refresh. CLEAVE runs on 1ms ER blocks. See [`../concept.md`](../concept.md) for the full pitch and [`../COMPONENTS.md`](../COMPONENTS.md) for the component list.

## Workspace Structure

| Directory | What it contains | Start here |
| --- | --- | --- |
| [`programs/`](./programs) | Anchor smart contracts. The on-chain protocol — Market, Strike (CLOB), TraderAccount, MMRegistry. | [`programs/cleave/`](./programs/cleave) |
| [`app/`](./app) | Next.js trader UI and MM dashboard. Option chain grid, IV smile chart, position panel, MM quote heatmap. | [`app/README.md`](./app/README.md) |
| [`sdk/`](./sdk) | Generated TS + Rust client SDKs (Codama-based). One IDL, two clients, one regenerate command. | [`sdk/README.md`](./sdk/README.md) |
| [`tests/`](./tests) | Anchor integration tests (mocha + chai). 29 specs across all init handlers. | [`docs/testing/README.md`](./docs/testing/README.md) |
| [`migrations/`](./migrations) | Anchor deploy migration scripts. | [`migrations/`](./migrations) |
| [`docs/`](./docs) | Internal engineering and operations documentation. | [`docs/README.md`](./docs/README.md) |

## Component Map

Every component in [`../COMPONENTS.md`](../COMPONENTS.md) has a corresponding domain doc under [`docs/`](./docs). Discovery layer for new contributors.

| § | Component | Doc |
| --- | --- | --- |
| 1.1 | Anchor program with `#[ephemeral]` | [`docs/solana/README.md`](./docs/solana/README.md) + [`docs/program/README.md`](./docs/program/README.md) |
| 1.2 | CLOB matching engine | [`docs/clob/README.md`](./docs/clob/README.md) |
| 1.3 | IV surface module | [`docs/iv-surface/README.md`](./docs/iv-surface/README.md) |
| 1.4 | Risk engine | [`docs/risk/README.md`](./docs/risk/README.md) |
| 1.5 | Settlement crank | [`docs/settlement/README.md`](./docs/settlement/README.md) |
| 2.1 | Pyth Lazer integration | [`docs/oracles/README.md`](./docs/oracles/README.md) |
| 3.1 | MM-side keeper (reference impl) | [`docs/keepers/README.md`](./docs/keepers/README.md) |
| 3.2 | Liquidator bot (reference impl) | [`docs/keepers/README.md`](./docs/keepers/README.md) |
| 3.3 | Settlement scheduler | [`docs/keepers/README.md`](./docs/keepers/README.md) |
| 4.1 | Trader UI | [`docs/app/README.md`](./docs/app/README.md) (architecture) + [`app/README.md`](./app/README.md) (quick-start) |
| 4.2 | MM dashboard | [`docs/app/README.md`](./docs/app/README.md) |
| 5.1 | Delegation flow | [`docs/delegation/README.md`](./docs/delegation/README.md) |
| 5.2 | Indexer | [`docs/indexer/README.md`](./docs/indexer/README.md) |
| — | SDK — generated client SDKs from Codama IDL pipeline | [`docs/sdk/README.md`](./docs/sdk/README.md) |

## Quick Start (Contributors)

1. Install JS dependencies:
   ```bash
   yarn install
   ```
2. Build the Anchor program:
   ```bash
   anchor build
   ```
3. Run the local trader UI:
   ```bash
   cd app
   bun dev
   ```
4. For end-to-end localnet (Solana validator + MagicBlock ephemeral validator + deployed programs), see [`docs/solana/localnet-testing.md`](./docs/solana/localnet-testing.md) *(to be written).*

## Common Commands

### Root

```bash
anchor build
anchor test
anchor deploy
```

### Anchor program (`/programs/cleave`)

```bash
cargo check -p cleave
cargo clippy -p cleave -- -D warnings
cargo test -p cleave
```

### Trader UI (`/app`)

```bash
cd app
bun dev
bun run build
bun lint
```

### SDK (`/sdk`)

```bash
bun run sdk:idl           # refresh target/idl/cleave.json from the program
bun run sdk:gen           # regenerate TS + Rust SDKs from the IDL
cd sdk/ts && bun run build
```

See [`docs/sdk/README.md`](./docs/sdk/README.md) for pipeline details and the `anchor idl build` workaround.

### Tests

```bash
anchor test               # mocha + chai, runs tests/cleave.ts on a local validator
```

See [`docs/testing/README.md`](./docs/testing/README.md) for coverage breakdown.

## Documentation Pattern

Root `README.md` per surface, a `docs/` directory organised by domain folder, each with its own `README.md` index. Rules live in [`../skills/context/code-standards.md`](../skills/context/code-standards.md) under **Documentation**.

## Sources of Truth

- **Product narrative:** [`../concept.md`](../concept.md)
- **Component list / build order:** [`../COMPONENTS.md`](../COMPONENTS.md)
- **Agent entry point:** [`../AGENTS.md`](../AGENTS.md)
- **Internal docs:** [`./docs/README.md`](./docs/README.md)

For workspace-level rules (code-review-graph MCP, sibling repos), see the parent [`../../../CLAUDE.md`](../../../CLAUDE.md).
