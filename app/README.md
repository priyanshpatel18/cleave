# CLEAVE — Trader UI & MM Dashboard

Next.js app for CLEAVE. Two surfaces share this codebase:

- **Trader UI** — option chain grid (strikes × expiries), IV smile chart, position panel with live Greeks, order ticket.
- **MM Dashboard** — quote heatmap, per-strike inventory, live PnL / risk, kill switch.

Both surfaces talk to the Anchor program in [`../programs/cleave`](../programs/cleave) running inside a MagicBlock ephemeral rollup. Per-block IV refresh and sub-50ms cancel-replace is the load-bearing, user-visible behaviour.

## Quick start

```bash
bun install
bun dev
```

Open [http://localhost:3000](http://localhost:3000).

## Environment

| Var | Purpose |
| --- | --- |
| `NEXT_PUBLIC_BASE_RPC_URL` | Solana base-layer RPC (devnet/localnet). |
| `NEXT_PUBLIC_ER_RPC_URL` | MagicBlock ephemeral-rollup RPC. Hot path for quotes/fills. |
| `NEXT_PUBLIC_CLEAVE_PROGRAM_ID` | Deployed CLEAVE program id. |
| `NEXT_PUBLIC_CLEAVE_GATEWAY_WS` | Backend gateway WebSocket — switches the order book/ticker off the dev fallback onto real program data. |
| `NEXT_PUBLIC_PYTH_LAZER_ENDPOINT` | Pyth Lazer feed endpoint for SOL/USD. |

## UI rules

This app uses **shadcn/ui** exclusively for primitives — never hand-roll buttons, inputs, dialogs, dropdowns, cards, tables, or forms with raw `<button>`/`<div>` + Tailwind. Full rules and quick reference are in [`AGENTS.md`](./AGENTS.md).

## Common commands

```bash
bun dev          # dev server with hot reload
bun run build    # production build
bun lint         # eslint
```

## Related

- [`../programs/cleave`](../programs/cleave) — on-chain protocol.
- [`../sdk`](../sdk) — `@cleave/sdk-ts` instruction builders and account fetchers used here.
- [`../backend`](../backend) — services that stream live market data to this app.
- [`../README.md`](../README.md) — workspace overview.
