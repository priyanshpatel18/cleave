# CLEAVE backend — load & soak test report

**Question:** can the backend + MagicBlock devnet sustain an active options market
(constant quote churn, many subscribers) for 5–10 minutes?

**Answer: yes, comfortably.** A 10-minute soak of the dockerized prod stack under
250 concurrent binary-WS subscribers held perfectly flat with **zero errors** and
the gateway using **~17 MiB RAM and ~0.5 of 2 CPU cores**. MagicBlock devnet's ER
answered ~48k RPC probes at a steady **74ms median** with **0 failures**.

## Setup

- **Stack (dockerized, prod compose):** `postgres` + `cleave-gateway` + `cleave-indexer`,
  release binaries (multi-stage Linux build), CPU/mem limits applied
  (gateway 2 CPU / 512 MiB).
- **Market:** the gateway's synthetic feed (`CLEAVE_GATEWAY_SYNTH=8`,
  `CLEAVE_GATEWAY_SYNTH_MS=50`) — 8 option strikes, full two-sided books re-quoted
  every 50ms, driven through the *real* `MarketBook → diff → binary fan-out` path.
  This models an MM cancel-replacing across the chain ~20×/s/strike.
- **Load (`backend/loadtest/harness.ts`, Bun):**
  - 250 concurrent binary WebSocket subscribers (all channels, all markets),
    decoding every frame and sampling ping round-trip latency;
  - 20 REST workers hammering `/health` `/risk` `/markets`;
  - 10 workers probing **MagicBlock devnet** (`getSlot` against `devnet.magicblock.app`).
- **Duration:** 600s. Resource usage sampled every 30s via `docker stats`.

## Results (10-minute soak)

| Metric | Result |
| --- | --- |
| WS clients connected | 250 / 250 the entire run, **0 disconnect errors** |
| Frames delivered | **63,603,403** (~106k frames/s steady) |
| Data fanned out | **34.0 GB** (~57 MB/s steady) |
| WS ping RTT | **p50 0.4ms · p95 13.1ms · p99 25.6ms** |
| REST requests | **981,628 ok / 0 err** — p50 1ms · p95 71ms · p99 86ms |
| MagicBlock ER probe | **48,155 ok / 0 err** — p50 74ms · p95 79ms · p99 86ms |
| Gateway CPU / RAM | peak **~108% of 200%** (≈0.5 core effective) / **17 MiB** of 512 |
| Postgres CPU / RAM | ~106% (1 core) / 45 MiB |
| Gateway restarts | **0** |

The throughput/latency lines are essentially **flat from t-595s to t-0s** — no
drift, no leak (gateway RAM 15→17 MiB across 10 min), no degradation.

```
[t-595s] fps=92725  pingRTT p95=32.4ms  REST p95=77ms  ER p95=226ms   (cold start)
[t-480s] fps=107549 pingRTT p95=14.6ms  REST p95=74ms  ER p95=79ms
[t-300s] fps=106080 pingRTT p95=13.6ms  REST p95=75ms  ER p95=79ms
[t-060s] fps=105059 pingRTT p95=13.1ms  REST p95=70ms  ER p95=79ms
[t-000s] fps=105958 pingRTT p95=13.1ms  REST p95=71ms  ER p95=86ms
```

## Reading the numbers

- **Backend fan-out is not the bottleneck.** At 57 MB/s of binary frames to 250
  clients the gateway sat at ~0.5 of its 2-core budget and 17 MiB RAM. Sub-1ms
  median fan-out latency. Headroom is large; the binary protocol (≈a few bytes per
  changed level vs ~1.5 KB JSON snapshots) is doing the heavy lifting.
- **Postgres, not the gateway, is the first thing to watch.** Under ~1,600 REST/s
  it ran at ~1 full core. REST p95 (~71ms) is dominated by the `/risk` dashboard's
  per-market fan-in queries; that's the natural scaling knob (cache `/risk`, add a
  read replica) before the WS path ever strains.
- **MagicBlock devnet held the request rate** at a steady 74ms median / 79ms p95
  with **zero failures** across 48k calls — the shared devnet ER comfortably served
  the keeper/indexer-style read rate this stack generates. (This probes ER *read*
  latency; a real market also needs ER *write*/commit throughput, which requires a
  funded deploy — see Caveats.)

## Adversarial / break-it findings (fixed)

- A prior harness run died at **~35s** — the macOS default **256 file-descriptor
  limit** capped concurrent sockets and there was no uncaught-exception guard. Fixed
  in the harness (exception handlers + keepalive) and the runner (`ulimit -n 8192`).
  Re-run held all 600s.
- The first dockerized run **crash-looped with `exec format error`**: compose had
  cached a broken image built from **macOS (Mach-O) binaries** copied into a Linux
  image. Fixed by switching to a real multi-stage **Linux** build (`backend/Dockerfile`)
  and `--force-recreate`. (Lesson encoded in the Dockerfile comments.)
- The gateway's hostile-input safety from the earlier audit held under load: malformed
  frames never disturbed the stream; 0 gateway restarts.

## Caveats / what this does *not* prove

- The streamed market is **synthetic** (a load generator), exercising the real
  aggregation + fan-out + WS code path but not on-chain matching. A true end-to-end
  options market needs a **fresh program deploy** (devnet currently holds the older
  Market layout) plus funded keeper/MM keypairs to drive ER **writes** (place/cancel/
  match/commit). This soak measures the **data-plane** (gateway/indexer/Postgres +
  ER read latency), which is the part that scales with subscribers and quote churn.
- The harness and gateway ran on the same host; cross-network latency would add to
  the WS RTT but not change the throughput/CPU conclusions.

## Reproduce

```bash
cd backend
# build the Linux image (BuildKit cache mounts -> fast rebuilds)
DOCKER_BUILDKIT=1 docker build -f Dockerfile -t cleave-backend:runtime ..
# bring up the prod stack with an 8-market synthetic feed
CLEAVE_GATEWAY_SYNTH=8 CLEAVE_GATEWAY_SYNTH_MS=50 \
  docker compose -f docker-compose.prod.yml up -d --force-recreate
# drive 250 subscribers + REST + ER probe for 10 minutes
ulimit -n 8192
bun run loadtest/harness.ts --gateway http://localhost:8787 \
  --ws 250 --rest 20 --erc 10 --duration 600
```
