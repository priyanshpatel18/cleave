# CLEAVE TODO

## MM profitability (design needed)

**Problem:** the venue is currently a wash — everyone trades the same fixed size
(~20k SOL notional ladder) with no edge, so nobody actually wins. The reference
market maker quotes a symmetric fixed-size ladder around mark (40bps spread,
inventory skew), which captures no durable PnL: takers and makers net out and
the MMs don't come out ahead.

**Goal:** make market making genuinely profitable so the book reflects a real,
sustainable venue rather than a zero-sum demo.

**Implemented (MM side - `backend/crates/mm`):**
- [x] Variable / inventory-aware sizing: the quoter shrinks the side that grows
  |inventory| and grows the side that reduces it (`CLEAVE_MM_SIZE_SKEW_PCT`), so
  a maker bleeds back to flat instead of warehousing a one-sided run.
- [x] Spread/skew that earns: inventory price skew (`INV_SKEW_BPS`) plus risk
  spread-widening per lot of inventory (`RISK_BPS`, capped `MAX_SPREAD_BPS`) -
  charges more to take on risk, captures the spread on balanced flow.
- [x] Two-way flow: the taker bot round-trips (buy to a cap, then sell to flat
  via on-chain netting), so makers earn the spread twice per round trip and take
  mark-move PnL between the legs - real earning AND losing.
- [x] Dynamic delta-band hedge: net delta = net contracts x per-contract delta
  (moves with the mark via gamma), so the maker's risk drifts as price changes;
  when |net delta| crosses `CLEAVE_MM_MAX_DELTA` the maker takes liquidity to
  trim back toward flat in real time, not just rest quotes.
- [x] Market selection: makers quote only the delegated, pre-expiry market, with
  the $1M wallet pre-flight (run-mm.sh) and per-market position top-up.
- [~] Per-MM differentiation: per-instance `SPREAD_BPS`/`SIZE`/`TICK` already
  differentiate the mm2..mm5 fleet; the new risk/size knobs are global for now.

**Remaining (NOT MM side - backend pricing service):**
- [ ] Real IV instead of the fixed `CLEAVE_PRICING_IV=0.65` so the mark the MM
  quotes around isn't systematically mispriced. Lives in `backend/crates/pricing`,
  intentionally out of MM scope.
