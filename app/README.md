# CLEAVE — Trader UI & MM Dashboard

Next.js app for CLEAVE. Two surfaces share this codebase:

- **Trader UI** — option chain grid (strikes × expiries), IV smile chart, position panel with live Greeks, order ticket.
- **MM Dashboard** — quote heatmap, per-strike inventory, live PnL / risk, kill switch.

Both surfaces talk to the Anchor program in [`../programs/cleave`](../programs/cleave) running inside a MagicBlock ephemeral rollup. Per-block IV refresh + sub-50ms cancel-replace is the load-bearing user-visible behaviour.

## Quick Start

```bash
bun install
bun dev
```

Open [http://localhost:3000](http://localhost:3000).

For the full localnet stack (Solana validator + MagicBlock ephemeral validator + deployed CLEAVE program), see [`../docs/solana/localnet-testing.md`](../docs/solana/localnet-testing.md) *(to be written).*

## Environment

| Var | Purpose |
| --- | --- |
| `NEXT_PUBLIC_BASE_RPC_URL` | Solana base-layer RPC (devnet/localnet). |
| `NEXT_PUBLIC_ER_RPC_URL` | MagicBlock ephemeral-rollup RPC. Hot path for quotes/fills. |
| `NEXT_PUBLIC_CLEAVE_PROGRAM_ID` | Deployed CLEAVE program id. |
| `NEXT_PUBLIC_PYTH_LAZER_ENDPOINT` | Pyth Lazer feed endpoint for SOL/USD. |

## UI Rules

This app uses **shadcn/ui** exclusively for primitives. Never hand-roll buttons, inputs, dialogs, dropdowns, cards, tables, forms with raw `<button>`/`<div>` + Tailwind. Full rules and quick reference are in [`AGENTS.md`](./AGENTS.md).

Brand and design-system contracts live in [`../../skills/BRAND.md`](../../skills/BRAND.md) and [`../../skills/DESIGN.md`](../../skills/DESIGN.md) *(currently scaffolded from Brume — re-theme pending).*

## Common Commands

```bash
bun dev          # dev server with hot reload
bun run build    # production build
bun lint         # eslint
```

## Documentation Pattern

Quick-start lives here; anything deeper (architecture notes, runbooks, integration walk-throughs) lives in [`../docs/app/`](../docs/app) once that domain is created. Rules: [`../../skills/context/code-standards.md`](../../skills/context/code-standards.md) → **Documentation**.

## Related

- [Anchor program](../programs/cleave) — on-chain protocol.
- [CLOB matching engine](../docs/clob/README.md) — order book account layout and matching semantics.
- [`../README.md`](../README.md) — workspace overview.
