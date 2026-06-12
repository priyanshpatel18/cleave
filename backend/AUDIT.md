# CLEAVE backend (Rust) — security & robustness audit

Scope: the off-chain Rust backend (`backend/crates/*`) and its integration into
the frontend. The on-chain program is out of scope (its invariants live in
`PROGRAM.md`). Method: adversarial unit tests (100k-iteration decoder fuzzing,
hostile/truncated frames, extreme integers), a live break-it probe against the
running gateway, a cross-language byte-compatibility check (TS client ↔ Rust
server), and a manual review for injection, secret handling, DoS, idempotency,
and key privilege.

**Result: no critical findings. Memory-safety + bounds-checking are enforced by
the type system; the items below are hardening and honest design notes.**

---

## Language-level guarantees (free in Rust, were manual risks in the TS version)

- **No out-of-bounds reads / panics on hostile wire input.** Every decoder in
  `core/src/wire.rs` reads through a bounds-checked cursor returning
  `Result<_, WireError>` — never an index panic. The 100k random-buffer fuzz test
  (`wire::tests::fuzz_random_buffers_never_panic`) and the truncation/oversize
  tests assert this. The gateway's `handle_client_frame` converts any `WireError`
  into a bounded `Error` frame; the server never panics on client bytes.
- **No integer-overflow surprises.** Aggregation/fill math uses `u64`/`u128`
  with `saturating_*` / `checked_*`; the wire layer round-trips `u64::MAX` and
  `i128::MIN/MAX` exactly (tested).
- **No use-after-free / data races.** Shared gateway state is `Arc<Mutex<…>>`;
  client senders are cleaned up on disconnect.

## Hardening applied

- **Wire `encode_error` caps by bytes on a char boundary** (not chars), so a
  multibyte diagnostic can't exceed the 255-byte ceiling — tested with a 1000×
  emoji string. (This was a real bug fixed in the prior TS implementation; the
  Rust version was written correct and the regression test carried over.)
- **Gateway WS message-size cap.** axum/tungstenite defaults to a 64 MB max
  message; the gateway now sets `max_message_size`/`max_frame_size` to 4 KB
  (our largest legitimate frame is < 1 KB), so a hostile client can't make the
  server buffer a huge frame. `core/src/markets.rs` skips undecodable
  (legacy-layout) accounts rather than aborting discovery.

## Verified safe

- **SQL injection.** Every query is a parameterized `sqlx::query(...).bind(...)`;
  the only non-parameterized SQL is the static `SCHEMA` constant. REST `market`
  and `since` flow as bound values, never interpolated identifiers. History
  endpoints carry a fixed `LIMIT 1000`; `since` parses to `i64` with a 0 fallback.
- **Secret handling.** No service logs key material; `rpc::load_keypair` reads a
  JSON byte array from `CLEAVE_KEYPAIR` and only signs with it.
- **Fill derivation cannot be tricked.** `book::derive_fills` returns no fills
  when OI is unchanged or moves backwards, and attributed volume is always
  `0 ≤ Σqty ≤ ΔOI` (tested, incl. the multi-maker bound case).
- **Cross-language protocol integrity.** A TS wire client subscribes, pings, and
  blasts 200 random frames + an oversized-length frame at the **Rust** gateway;
  the server replies with the expected `Pong`, emits bounded `Error` frames, and
  stays responsive (`/health ok`, `/risk 200`). This both proves byte-identical
  framing and exercises the hostile-input path end to end.

## Documented design limitations (by design)

1. **Fill derivation is exact on volume, best-effort on price.** No on-chain Fill
   events, so fills come from diffing committed `OrderBook` snapshots. Total
   matched volume is exact (bounded by the monotonic OI delta); per-fill price
   attribution is approximate when several makers at different prices fill within
   one commit window. A future `FillEvent` would make it exact — the indexer is
   structured to switch with no schema change.
2. **Liquidator trigger is conservative, not bit-identical to on-chain.**
   `risk::is_underwater` uses a SPAN-lite shock and errs toward *attempting*;
   the program's `maintenance_margin` is authoritative and rejects a tx that
   isn't actually liquidatable (no false seizure, a little gas on rejects).
3. **Keeper cadence uses `≥` (proactive) vs the program's `<`.** The keeper
   commits before the book trips the on-chain reject path, so the hot path never
   stalls. Intentional, commented in `keeper/src/policy.rs`.
4. **Bots trust `CLEAVE_KEYPAIR`.** Use a dedicated low-privilege keypair — the
   crank/settlement instructions are permissionless, so the key needs no admin
   authority.

## Reproduce

```bash
cargo test --manifest-path backend/Cargo.toml      # unit + fuzz + DB integration

# Live break-it + cross-language probe:
CLEAVE_MARKETS=11111111111111111111111111111111 CLEAVE_GATEWAY_PORT=8802 \
  cargo run --manifest-path backend/Cargo.toml -p cleave-gateway &
bun run backend/../app/lib/cleave/wire.ts >/dev/null 2>&1 || true   # (wire lib only)
# -> the gateway survives the garbage barrage and stays responsive
```
