// CLEAVE load/stress harness (Bun). Three concurrent workloads against a running
// gateway + the MagicBlock devnet ER:
//   1. WS fan-out: N binary WebSocket subscribers decoding every frame, sampling
//      ping round-trip latency.
//   2. REST hammer: concurrent GET against the gateway's history/risk endpoints.
//   3. ER probe: concurrent JSON-RPC against devnet.magicblock.app (getSlot) to
//      gauge whether the ER itself handles the request rate.
//
// Usage:
//   bun run harness.ts --gateway http://localhost:8787 --ws 200 --rest 20 \
//       --er https://devnet.magicblock.app --duration 600
//
// Prints a metrics line every 5s and a final summary (throughput + p50/p95/p99).

import {
  Channel,
  MsgType,
  decodePingPong,
  encodePing,
  encodeSubscribe,
  readHeader,
} from "../../app/lib/cleave/wire.ts";

// Keep the soak alive through transient socket/RPC errors — a load test must
// not die on a single failed connection.
process.on("uncaughtException", (e) => console.error("uncaught:", String(e)));
process.on("unhandledRejection", (e) => console.error("unhandled:", String(e)));

function arg(name: string, def: string): string {
  const i = process.argv.indexOf(`--${name}`);
  return i >= 0 && process.argv[i + 1] ? process.argv[i + 1]! : def;
}

const GATEWAY = arg("gateway", "http://localhost:8787");
const GATEWAY_WS = GATEWAY.replace(/^http/, "ws") + "/ws";
const ER = arg("er", "https://devnet.magicblock.app");
const N_WS = parseInt(arg("ws", "200"), 10);
const N_REST = parseInt(arg("rest", "20"), 10);
const N_ER = parseInt(arg("erc", "20"), 10);
const DURATION = parseInt(arg("duration", "120"), 10) * 1000;

// ---- metrics ----
let framesRecv = 0;
let bytesRecv = 0;
let wsConnected = 0;
let wsErrors = 0;
let restOk = 0;
let restErr = 0;
let erOk = 0;
let erErr = 0;
const pingRtt: number[] = [];
const restLat: number[] = [];
const erLat: number[] = [];

function pct(xs: number[], p: number): number {
  if (xs.length === 0) return 0;
  const s = [...xs].sort((a, b) => a - b);
  return s[Math.min(s.length - 1, Math.floor((p / 100) * s.length))]!;
}
function cap(xs: number[]) {
  if (xs.length > 50_000) xs.splice(0, xs.length - 50_000);
}

const stop = Date.now() + DURATION;
const deadlineReached = () => Date.now() >= stop;

// ---- 1. WS subscribers ----
function startWsClient(id: number) {
  let ws: WebSocket;
  try {
    ws = new WebSocket(GATEWAY_WS);
  } catch {
    wsErrors++;
    return;
  }
  ws.binaryType = "arraybuffer";
  const pending = new Map<bigint, number>();
  let pinger: ReturnType<typeof setInterval> | undefined;

  ws.onopen = () => {
    wsConnected++;
    // Subscribe to all channels, all markets (empty markets = wildcard).
    ws.send(encodeSubscribe({
      channels: [Channel.Orderbook, Channel.Ticker, Channel.Oi, Channel.Trades],
      markets: [],
    }));
    // Ping RTT sampling every 3s, jittered.
    pinger = setInterval(() => {
      if (ws.readyState !== WebSocket.OPEN) return;
      const nonce = BigInt(Date.now()) * 1000n + BigInt(id % 1000);
      pending.set(nonce, performance.now());
      try { ws.send(encodePing(nonce)); } catch { /* ignore */ }
    }, 3000 + (id % 1000));
  };
  ws.onmessage = (ev) => {
    const buf = new Uint8Array(ev.data as ArrayBuffer);
    framesRecv++;
    bytesRecv += buf.length;
    try {
      const h = readHeader(buf);
      if (h.type === MsgType.Pong) {
        const nonce = decodePingPong(buf);
        const t0 = pending.get(nonce);
        if (t0 !== undefined) {
          pingRtt.push(performance.now() - t0);
          pending.delete(nonce);
          cap(pingRtt);
        }
      }
    } catch { /* malformed frame from server should never happen */ }
  };
  ws.onerror = () => { wsErrors++; };
  ws.onclose = () => {
    wsConnected = Math.max(0, wsConnected - 1);
    if (pinger) clearInterval(pinger);
    // Reconnect until the test ends (keeps the fan-out population steady).
    if (!deadlineReached()) setTimeout(() => startWsClient(id), 250);
  };
}

// ---- 2. REST hammer ----
async function restWorker() {
  const paths = ["/health", "/risk", "/markets"];
  let i = 0;
  while (!deadlineReached()) {
    const p = paths[i++ % paths.length]!;
    const t0 = performance.now();
    try {
      const r = await fetch(GATEWAY + p);
      await r.text();
      if (r.ok) restOk++; else restErr++;
      restLat.push(performance.now() - t0);
      cap(restLat);
    } catch {
      restErr++;
    }
  }
}

// ---- 3. MagicBlock ER probe ----
async function erWorker(id: number) {
  let seq = 0;
  while (!deadlineReached()) {
    const body = JSON.stringify({ jsonrpc: "2.0", id: ++seq, method: "getSlot", params: [] });
    const t0 = performance.now();
    try {
      const r = await fetch(ER, { method: "POST", headers: { "content-type": "application/json" }, body });
      const j = await r.json();
      if (r.ok && j && (j.result !== undefined)) erOk++; else erErr++;
      erLat.push(performance.now() - t0);
      cap(erLat);
    } catch {
      erErr++;
    }
    // Small pace so we measure latency, not just hammer to rate-limit instantly.
    await new Promise((res) => setTimeout(res, 50));
  }
}

// ---- reporter ----
let lastFrames = 0;
let lastBytes = 0;
let lastT = Date.now();
const reporter = setInterval(() => {
  const now = Date.now();
  const dt = (now - lastT) / 1000;
  const fps = Math.round((framesRecv - lastFrames) / dt);
  const mbps = ((bytesRecv - lastBytes) / dt / 1e6).toFixed(2);
  lastFrames = framesRecv; lastBytes = bytesRecv; lastT = now;
  const remain = Math.max(0, Math.round((stop - now) / 1000));
  console.log(
    `[t-${remain}s] ws=${wsConnected}/${N_WS} fps=${fps} ${mbps}MB/s ` +
    `pingRTT p50=${pct(pingRtt, 50).toFixed(1)} p95=${pct(pingRtt, 95).toFixed(1)}ms | ` +
    `REST ok=${restOk} err=${restErr} p95=${pct(restLat, 95).toFixed(0)}ms | ` +
    `ER ok=${erOk} err=${erErr} p50=${pct(erLat, 50).toFixed(0)} p95=${pct(erLat, 95).toFixed(0)}ms`,
  );
}, 5000);

// Explicit keep-alive so the process never exits before the deadline even if
// every socket churns.
const keepalive = setInterval(() => {}, 1000);

console.log(JSON.stringify({ GATEWAY, ER, N_WS, N_REST, N_ER, durationSec: DURATION / 1000 }));
for (let i = 0; i < N_WS; i++) setTimeout(() => startWsClient(i), i * 5); // ramp
for (let i = 0; i < N_REST; i++) restWorker();
for (let i = 0; i < N_ER; i++) erWorker(i);

setTimeout(() => {
  clearInterval(reporter);
  clearInterval(keepalive);
  console.log("\n===== FINAL =====");
  console.log(JSON.stringify({
    wsPeakConnected: wsConnected, wsErrors,
    framesRecv, mbRecv: +(bytesRecv / 1e6).toFixed(1),
    pingRtt: { p50: +pct(pingRtt, 50).toFixed(1), p95: +pct(pingRtt, 95).toFixed(1), p99: +pct(pingRtt, 99).toFixed(1), n: pingRtt.length },
    rest: { ok: restOk, err: restErr, p50: Math.round(pct(restLat, 50)), p95: Math.round(pct(restLat, 95)), p99: Math.round(pct(restLat, 99)) },
    er: { ok: erOk, err: erErr, p50: Math.round(pct(erLat, 50)), p95: Math.round(pct(erLat, 95)), p99: Math.round(pct(erLat, 99)), errRate: +(erErr / Math.max(1, erOk + erErr)).toFixed(3) },
  }, null, 2));
  process.exit(0);
}, DURATION + 1000);
