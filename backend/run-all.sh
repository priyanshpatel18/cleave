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
  echo "warn: backend/.env not found — using defaults (cp .env.example .env)" >&2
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
  echo "==> CLEAN_DB=${CLEAN_DB} — dropping schema 'public'"
  docker exec cleave-postgres psql -U cleave -d cleave -q -c \
    "DROP SCHEMA public CASCADE; CREATE SCHEMA public; GRANT ALL ON SCHEMA public TO cleave, public;"
  echo "    db wiped; schema re-applies on service boot"
fi

# ---------- build ----------
echo "==> cargo build (workspace)"
cargo build --quiet

# ---------- MM funding pre-flight ----------
# Verifies every MM token account exists, holds the active collateral mint, and
# has enough USDC for the configured per-market deposits (also sanity-checks
# CLEAVE_KEEPER_TOKEN's mint). Catches funding problems before the services
# start spewing on-chain reverts. Skip with CLEAVE_SKIP_PREFLIGHT=1.
if [[ "${CLEAVE_RUN_MM:-0}" == "1" && "${CLEAVE_SKIP_PREFLIGHT:-0}" != "1" ]]; then
  echo "==> MM funding pre-flight"
  if ! ./target/debug/cleave-preflight; then
    echo "error: pre-flight failed — fund the MM token accounts (or set CLEAVE_SKIP_PREFLIGHT=1 to bypass)" >&2
    exit 1
  fi
fi

# ---------- optional on-chain market nuke ----------
# NUKE_MARKETS=true|1|yes closes every on-chain market before starting services
# (cancels orders, undelegates ER accounts, reclaims collateral, deletes PDAs).
# DESTRUCTIVE — for local/devnet debug resets only. Never use on mainnet.
if [[ "${NUKE_MARKETS:-}" =~ ^(1|true|yes)$ ]]; then
  echo ""
  echo "  ╔══════════════════════════════════════════════════════════╗"
  echo "  ║  ⚠   WARNING: NUKE_MARKETS — DESTROYING ALL MARKETS ⚠  ║"
  echo "  ║  This is a DEBUG-ONLY flag. Do NOT use on mainnet.      ║"
  echo "  ╚══════════════════════════════════════════════════════════╝"
  echo ""
  echo "==> NUKE_MARKETS=${NUKE_MARKETS} — closing all on-chain markets"
  ./target/debug/cleave-nuke --confirm
  echo "    nuke complete"
  echo ""
fi

# ---------- services ----------
SERVICES=(gateway indexer monitor keeper pricing settlement liquidator lister)
# The hedger pair is MM-only plumbing: cleave-hedger computes the book's net
# delta (read-only), hedger-flash maintains the offsetting Flash Trade perp
# (paper unless FLASH_HEDGE_LIVE=1). Neither runs without the MM.
[[ "${CLEAVE_RUN_MM:-0}" == "1" ]] && SERVICES+=(mm hedger)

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

if [[ "${CLEAVE_RUN_MM:-0}" == "1" ]]; then
  (cd hedger-flash && exec bun run index.ts) 2>&1 | prefix_logs "hedge-exec" &
  pid=$!
  PIDS+=("$pid")
  echo "==> started hedge-exec (pid $pid, $([[ "${FLASH_HEDGE_LIVE:-0}" == "1" ]] && echo live || echo paper) mode)"

  # Extra market makers (mm2..mm4): one cleave-mm instance per configured
  # CLEAVE_MM{n}_KEYPAIR (see setup-mms.sh). Per-instance overrides fall back
  # to the global CLEAVE_MM_* values; MODE=taker turns one into a flow bot.
  for n in 2 3 4 5 6; do
    kp_var="CLEAVE_MM${n}_KEYPAIR"
    [[ -n "${!kp_var:-}" ]] || continue
    tok_var="CLEAVE_MM${n}_TOKEN"; spread_var="CLEAVE_MM${n}_SPREAD_BPS"
    size_var="CLEAVE_MM${n}_SIZE_MICRO"; mode_var="CLEAVE_MM${n}_MODE"
    dep_var="CLEAVE_MM${n}_DEPOSIT_MICRO"; int_var="CLEAVE_MM${n}_INTERVAL_MS"
    lvl_var="CLEAVE_MM${n}_LEVELS"; tick_var="CLEAVE_MM${n}_TICK_BPS"
    env CLEAVE_KEYPAIR="${!kp_var}" \
        CLEAVE_MM_TOKEN="${!tok_var:-${CLEAVE_MM_TOKEN:-}}" \
        CLEAVE_MM_SPREAD_BPS="${!spread_var:-${CLEAVE_MM_SPREAD_BPS:-}}" \
        CLEAVE_MM_SIZE_MICRO="${!size_var:-${CLEAVE_MM_SIZE_MICRO:-}}" \
        CLEAVE_MM_MODE="${!mode_var:-maker}" \
        CLEAVE_MM_DEPOSIT_MICRO="${!dep_var:-${CLEAVE_MM_DEPOSIT_MICRO:-}}" \
        CLEAVE_MM_INTERVAL_MS="${!int_var:-${CLEAVE_MM_INTERVAL_MS:-}}" \
        CLEAVE_MM_LEVELS="${!lvl_var:-${CLEAVE_MM_LEVELS:-}}" \
        CLEAVE_MM_TICK_BPS="${!tick_var:-${CLEAVE_MM_TICK_BPS:-}}" \
      "./target/debug/cleave-mm" 2>&1 | prefix_logs "mm$n" &
    pid=$!
    PIDS+=("$pid")
    echo "==> started mm$n (pid $pid, ${!mode_var:-maker})"
  done
fi

echo
echo "==> all services up. gateway :${CLEAVE_GATEWAY_PORT:-8787} · admin data at /admin/health"
echo "    Ctrl-C to stop everything."
wait
