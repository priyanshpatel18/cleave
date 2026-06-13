#!/usr/bin/env bash
# Run the whole CLEAVE backend in one go: Postgres (docker) + every service as
# a host process with prefixed logs. Ctrl-C stops everything.
#
#   bun run backend:all            # from the repo root, or:
#   backend/run-all.sh
#   CLEAN_DB=true bun run backend:all   # wipe Postgres first (fresh program)
#
# Env comes from backend/.env (copy backend/.env.example first). The lister
# needs CLEAVE_KEYPAIR to be the market ADMIN key; everything else works with
# any funded low-privilege key. Set CLEAVE_RUN_MM=1 to also run the reference
# market maker.
#
# Portable to macOS bash 3.2: no negative array subscripts, no GNU sed.
set -euo pipefail

BACKEND_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$BACKEND_DIR"

# ---------- env ----------
if [[ -f .env ]]; then
  set -a
  # shellcheck disable=SC1091
  source .env
  set +a
else
  echo "warn: backend/.env not found - using defaults (cp .env.example .env)" >&2
fi

# ---------- postgres ----------
echo "==> postgres (docker compose)"
docker compose -f docker-compose.yml up -d
until docker exec cleave-postgres pg_isready -U cleave -d cleave >/dev/null 2>&1; do
  sleep 1
done
echo "    postgres ready on :5433"

# ---------- optional DB reset ----------
# CLEAN_DB=true|1|yes nukes every indexed table (markets, fills, candles, …)
# so a freshly deployed program starts from a clean slate. Services re-apply
# the schema on boot (db::migrate), so nothing else is needed.
if [[ "${CLEAN_DB:-}" =~ ^(1|true|yes)$ ]]; then
  echo "==> CLEAN_DB=${CLEAN_DB} - dropping schema 'public'"
  docker exec cleave-postgres psql -U cleave -d cleave -q -c \
    "DROP SCHEMA public CASCADE; CREATE SCHEMA public; GRANT ALL ON SCHEMA public TO cleave, public;"
  echo "    db wiped; schema re-applies on service boot"
fi

# ---------- build ----------
echo "==> cargo build (workspace)"
cargo build --quiet

# NOTE: the market makers run SEPARATELY now - see backend/run-mm.sh
# (bun run mm:all). This script runs only the venue backend: ws stream
# (gateway), oracle feed + mark (pricing), oracle/crank/delegation (keeper),
# undelegate + settle (settlement), the daily market roll crank (lister),
# plus indexer, monitor, and liquidator.

# ---------- optional on-chain market nuke ----------
# NUKE_MARKETS=true|1|yes closes every on-chain market before starting services
# (cancels orders, undelegates ER accounts, reclaims collateral, deletes PDAs).
# DESTRUCTIVE - for local/devnet debug resets only. Never use on mainnet.
if [[ "${NUKE_MARKETS:-}" =~ ^(1|true|yes)$ ]]; then
  echo ""
  echo "  ╔══════════════════════════════════════════════════════════╗"
  echo "  ║  ⚠   WARNING: NUKE_MARKETS - DESTROYING ALL MARKETS ⚠  ║"
  echo "  ║  This is a DEBUG-ONLY flag. Do NOT use on mainnet.      ║"
  echo "  ╚══════════════════════════════════════════════════════════╝"
  echo ""
  echo "==> NUKE_MARKETS=${NUKE_MARKETS} - closing all on-chain markets"
  ./target/debug/cleave-nuke --confirm
  echo "    nuke complete"
  echo ""
fi

# ---------- services ----------
SERVICES=(gateway indexer monitor keeper pricing settlement liquidator lister)
# The market maker(s) are NOT part of the backend - run them with run-mm.sh.

# Job control on: each background pipeline gets its own process group, so
# killing -PID takes down the service binary AND its log-prefixer together.
set -m

PIDS=()
cleanup() {
  trap - INT TERM EXIT
  echo
  echo "==> stopping services"
  for pid in ${PIDS[@]+"${PIDS[@]}"}; do
    kill -- -"$pid" 2>/dev/null || true
  done
  wait 2>/dev/null || true
}
trap cleanup INT TERM EXIT

prefix_logs() {
  local tag="$1" line
  while IFS= read -r line; do
    printf '[%s] %s\n' "$tag" "$line"
  done
}

for svc in "${SERVICES[@]}"; do
  "./target/debug/cleave-$svc" 2>&1 | prefix_logs "$svc" &
  pid=$!
  PIDS+=("$pid")
  echo "==> started $svc (pid $pid)"
done

echo
echo "==> all services up. gateway :${CLEAVE_GATEWAY_PORT:-8787} · admin data at /admin/health"
echo "    Ctrl-C to stop everything."
wait
