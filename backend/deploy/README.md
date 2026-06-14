# Deploying the CLEAVE backend + MM on AWS EC2

The backend is a set of always-on daemons (gateway WS server, 1s crank loops,
RPC subscriptions). It needs a box that never sleeps — an EC2 instance, not a
serverless platform (scale-to-zero would miss a keeper crank and **wedge a
market**). Postgres runs locally on the box; only the faucet uses Supabase.

## 0. Launch the instance

- **AMI:** Ubuntu 24.04 LTS
- **Type:** `t3.small` (2 GB, comfortable) — or free-tier `t2.micro` (1 GB), in
  which case `aws-setup.sh` adds a 4 GB swapfile so the Rust build doesn't OOM.
- **Storage:** 20 GB gp3.
- **Security group:** inbound **SSH (22) from your IP only**. Nothing else —
  the gateway is exposed via Cloudflare Tunnel (outbound), so no inbound 8787.

SSH in as `ubuntu`.

## 1. Provision

```bash
curl -fsSL https://raw.githubusercontent.com/priyanshpatel18/cleavemarkets/main/backend/deploy/aws-setup.sh -o aws-setup.sh
bash aws-setup.sh
newgrp docker        # pick up docker group without re-login
```

Installs apt deps, Docker, Rust, clones the repo to `~/cleave`, and warms the build.

## 2. Configure `backend/.env`

```bash
cp ~/cleave/backend/.env.example ~/cleave/backend/.env
nano ~/cleave/backend/.env
```

Fill in (keypairs can be **inline JSON arrays** — no keyfiles to upload):

- `CLEAVE_BASE_RPC` = your Helius devnet URL (public endpoint rate-limits discovery)
- `CLEAVE_KEYPAIR=[12,130,...]` = admin/MM signer (inline array or path)
- `CLEAVE_COLLATERAL_MINT=USDMM2SgXy4JhpLqeM7jbL2LKeTAGNLMnZV6fKXci1g`
- `CLEAVE_MINT_AUTHORITY_KEYPAIR=[...]` = the faucet wallet (preflight mints MM top-ups with it)
- `CLEAVE_MM_DEPOSIT_MICRO=50000000000`
- extra MMs: `CLEAVE_MM2_KEYPAIR=[...]`, etc.

> **Prerequisite:** each MM wallet must already have an **ATA for the new mint**
> on-chain (preflight mints *into* it but doesn't create it). Create them once
> from your local machine:
> `spl-token create-account USDMM2… --owner <each MM pubkey> --url devnet`

## 3. Install the systemd services

```bash
sudo cp ~/cleave/backend/deploy/cleave-backend.service /etc/systemd/system/
sudo cp ~/cleave/backend/deploy/cleave-mm.service      /etc/systemd/system/
# If you cloned somewhere other than /home/ubuntu/cleave or use another user,
# edit WorkingDirectory / User / PATH in both unit files first.
sudo systemctl daemon-reload
sudo systemctl enable --now cleave-backend
# wait for the venue to come up, then:
sudo systemctl enable --now cleave-mm
```

Logs: `journalctl -u cleave-backend -f` and `journalctl -u cleave-mm -f`.
Both restart on crash/reboot — this replaces `caffeinate`; a VM doesn't sleep.

> First boot of an empty program? Wipe the DB once:
> `sudo systemctl stop cleave-backend && CLEAN_DB=true bash ~/cleave/backend/run-all.sh`
> (Ctrl-C once healthy, then start via systemctl.) The old-market **nuke** is a
> one-time op from your local machine with the old-mint env — don't run it here.

## 4. Expose the gateway via Cloudflare Tunnel

Needs a domain on Cloudflare (a named tunnel; an ephemeral `trycloudflare.com`
URL changes on every restart and is unusable for the frontend).

```bash
# install cloudflared
curl -fsSL https://pkg.cloudflare.com/cloudflare-main.gpg | sudo tee /usr/share/keyrings/cloudflare-main.gpg >/dev/null
echo "deb [signed-by=/usr/share/keyrings/cloudflare-main.gpg] https://pkg.cloudflare.com/cloudflared any main" | sudo tee /etc/apt/sources.list.d/cloudflared.list
sudo apt-get update && sudo apt-get install -y cloudflared

cloudflared tunnel login                      # browser auth, pick your domain
cloudflared tunnel create cleave              # prints TUNNEL_ID + writes creds json
cloudflared tunnel route dns cleave gateway.YOUR_DOMAIN

sudo mkdir -p /etc/cloudflared
sudo cp ~/cleave/backend/deploy/cloudflared-config.yml /etc/cloudflared/config.yml
# edit /etc/cloudflared/config.yml: replace TUNNEL_ID (x2) and YOUR_DOMAIN,
# and move the creds json: sudo cp ~/.cloudflared/<TUNNEL_ID>.json /etc/cloudflared/
sudo cloudflared service install
sudo systemctl enable --now cloudflared
```

Gateway is now at `wss://gateway.YOUR_DOMAIN`.

## 5. Point the frontend at it

In Vercel project env:
```
NEXT_PUBLIC_CLEAVE_GATEWAY_WS=wss://gateway.YOUR_DOMAIN
```
Redeploy. Must be `wss://` — the site is https and browsers block `ws://` (mixed content).

## 6. Verify

- `journalctl -u cleave-backend -f` — keeper recording oracle samples, pricing pushing marks.
- `/admin` on the frontend — TWAP cover ≥ 3, MM quoting a two-way book, `venue_health` green.

## Operating

| Action | Command |
|---|---|
| Restart backend | `sudo systemctl restart cleave-backend` |
| Pause MM | `sudo systemctl stop cleave-mm` |
| Tail logs | `journalctl -u cleave-backend -u cleave-mm -f` |
| Update code | `cd ~/cleave && git pull && sudo systemctl restart cleave-backend cleave-mm` |

Restart the backend early in the hour, never across the top of the hour — a
restart spanning expiry misses the TWAP window and wedges the live market.
