#!/usr/bin/env bash
# Run the CLEAVE synthetic options market under load for a fixed duration and
# capture every output to a timestamped run folder.
#
#   backend/loadtest/run-soak.sh [DURATION_SEC] [WS_CLIENTS] [SYNTH_MARKETS]
#
# Examples:
#   backend/loadtest/run-soak.sh 3600 250 8     # 1-hour market, 250 subscribers
#   backend/loadtest/run-soak.sh 600  100 8     # 10-min smoke
#
# Outputs (under backend/loadtest/runs/<UTC timestamp>/):
#   harness.log    metrics every 5s + FINAL summary (throughput, p50/p95/p99)
#   stats.csv      docker CPU/mem per container, sampled every 30s
#   gateway.log    gateway container logs (JSON lines)
#   indexer.log    indexer container logs
#   meta.txt       run parameters + image/git info
set -euo pipefail

DURATION="${1:-3600}"
WS="${2:-250}"
SYNTH="${3:-8}"
REST="${REST:-20}"
ERC="${ERC:-10}"
SYNTH_MS="${CLEAVE_GATEWAY_SYNTH_MS:-50}"
GATEWAY="${GATEWAY:-http://localhost:8787}"
ER="${CLEAVE_ER_RPC:-https://devnet.magicblock.app}"

cd "$(dirname "$0")/.."                      # -> backend/
ROOT="$(cd .. && pwd)"
TS="$(date -u +%Y%m%dT%H%M%SZ)"
RUN="loadtest/runs/$TS"
mkdir -p "$RUN"

echo ">> run dir: backend/$RUN  (duration=${DURATION}s ws=${WS} synth=${SYNTH} churn=${SYNTH_MS}ms)"

# 0. Build the runtime image if it isn't present locally.
if ! docker image inspect cleave-backend:runtime >/dev/null 2>&1; then
  echo ">> building cleave-backend:runtime (Linux, multi-stage)..."
  DOCKER_BUILDKIT=1 docker build -f Dockerfile -t cleave-backend:runtime "$ROOT"
fi

# 1. Bring up the dockerized prod stack with the synthetic feed.
CLEAVE_GATEWAY_SYNTH="$SYNTH" CLEAVE_GATEWAY_SYNTH_MS="$SYNTH_MS" \
  docker compose -f docker-compose.prod.yml up -d --force-recreate >/dev/null
echo ">> waiting for gateway health..."
until curl -fsS "$GATEWAY/health" >/dev/null 2>&1; do sleep 2; done
curl -fsS "$GATEWAY/health"; echo

# meta
{
  echo "timestamp_utc=$TS duration=$DURATION ws=$WS rest=$REST erc=$ERC synth=$SYNTH churn_ms=$SYNTH_MS"
  echo "gateway=$GATEWAY er=$ER"
  echo "image=$(docker image inspect cleave-backend:runtime --format '{{.Id}}' 2>/dev/null)"
  echo "git=$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null)"
} > "$RUN/meta.txt"

# 2. Background collectors: docker stats (CSV) + container logs (follow).
echo "ts,name,cpu_perc,mem" > "$RUN/stats.csv"
SAMPLES=$(( DURATION / 30 + 2 ))
( for _ in $(seq 1 "$SAMPLES"); do
    now="$(date -u +%H:%M:%S)"
    docker stats --no-stream --format "$now,{{.Name}},{{.CPUPerc}},{{.MemUsage}}" \
      cleave-gateway-prod cleave-indexer-prod cleave-pg-prod >> "$RUN/stats.csv" 2>/dev/null || true
    sleep 30
  done ) &
STATS_PID=$!
docker logs -f cleave-gateway-prod > "$RUN/gateway.log" 2>&1 &
GWLOG_PID=$!
docker logs -f cleave-indexer-prod > "$RUN/indexer.log" 2>&1 &
IXLOG_PID=$!

cleanup() { kill "$STATS_PID" "$GWLOG_PID" "$IXLOG_PID" 2>/dev/null || true; }
trap cleanup EXIT

# 3. Drive the load (raise the FD limit for many concurrent sockets).
ulimit -n 8192 || true
echo ">> driving load for ${DURATION}s - tail -f backend/$RUN/harness.log to watch"
bun run loadtest/harness.ts \
  --gateway "$GATEWAY" --er "$ER" \
  --ws "$WS" --rest "$REST" --erc "$ERC" --duration "$DURATION" \
  | tee "$RUN/harness.log"

echo ">> done. outputs in backend/$RUN/"
echo ">> stack is still UP. stop it with:  docker compose -f backend/docker-compose.prod.yml down"
