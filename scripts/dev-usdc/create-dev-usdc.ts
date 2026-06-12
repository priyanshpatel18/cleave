// TEMP devnet script (`bun run create`): create the USDC-Dev collateral mint and fund admin + MM wallets.
// Re-running creates a NEW mint, so run once. Env: CLEAVE_KEYPAIR, RPC_URL, METADATA_URI, ADMIN_AMOUNT, MM_AMOUNT.

import fs from "node:fs";
import {
  Connection,
  Keypair,
  PublicKey,
  Transaction,
  sendAndConfirmTransaction,
} from "@solana/web3.js";
import {
  createMint,
  getOrCreateAssociatedTokenAccount,
  mintTo,
} from "@solana/spl-token";
import {
  PROGRAM_ID as TOKEN_METADATA_PROGRAM_ID,
  createCreateMetadataAccountV3Instruction,
} from "@metaplex-foundation/mpl-token-metadata";

const DECIMALS = 6;
const NAME = "USD Coin Dev";
const SYMBOL = "USDC-Dev";
// Off-chain JSON (image inside), served by the app at /token/usdc-dev.json.
const METADATA_URI =
  process.env.METADATA_URI ?? "https://cleave.trade/token/usdc-dev.json";

const MM_WALLETS: Record<string, string> = {
  mm2: "D9WTRVrHK57uULBiyfy5pczUMA68Mq1zzJE7caWGSVhb",
  mm3: "E5vTmvAnKkJ5fLTdiZoSRJ7xtrrxN9m8JrPtXwAFqhSG",
  mm4: "7QxdWs5jsxLUqBdaxGhrQTWKPNAXeSGaYT4V5tmbS1Es",
};

const kpPath = (process.env.CLEAVE_KEYPAIR ?? "~/.config/solana/id.json").replace(
  /^~/,
  process.env.HOME ?? ""
);
const admin = Keypair.fromSecretKey(
  Uint8Array.from(JSON.parse(fs.readFileSync(kpPath, "utf8")))
);
const conn = new Connection(
  process.env.RPC_URL ?? "https://api.devnet.solana.com",
  "confirmed"
);

const adminAmount = BigInt(process.env.ADMIN_AMOUNT ?? "100000");
const mmAmount = BigInt(process.env.MM_AMOUNT ?? "50000");
const unit = 10n ** BigInt(DECIMALS);

console.log(`admin: ${admin.publicKey.toBase58()}`);

// 1. the mint
const mint = await createMint(conn, admin, admin.publicKey, admin.publicKey, DECIMALS);
console.log(`mint:  ${mint.toBase58()}`);

// 2. Metaplex metadata so wallets render name/symbol/logo
const [metadataPda] = PublicKey.findProgramAddressSync(
  [Buffer.from("metadata"), TOKEN_METADATA_PROGRAM_ID.toBuffer(), mint.toBuffer()],
  TOKEN_METADATA_PROGRAM_ID
);
const metaIx = createCreateMetadataAccountV3Instruction(
  {
    metadata: metadataPda,
    mint,
    mintAuthority: admin.publicKey,
    payer: admin.publicKey,
    updateAuthority: admin.publicKey,
  },
  {
    createMetadataAccountArgsV3: {
      data: {
        name: NAME,
        symbol: SYMBOL,
        uri: METADATA_URI,
        sellerFeeBasisPoints: 0,
        creators: null,
        collection: null,
        uses: null,
      },
      isMutable: true, // keep mutable so we can fix the URI post-deploy
      collectionDetails: null,
    },
  }
);
const metaSig = await sendAndConfirmTransaction(conn, new Transaction().add(metaIx), [admin]);
console.log(`metadata: ${metadataPda.toBase58()} (${metaSig})`);

// 3. fund everyone
async function fund(label: string, owner: PublicKey, amountUi: bigint) {
  const ata = await getOrCreateAssociatedTokenAccount(conn, admin, mint, owner);
  await mintTo(conn, admin, mint, ata.address, admin, amountUi * unit);
  console.log(`minted ${amountUi} ${SYMBOL} -> ${label} (${ata.address.toBase58()})`);
  return ata.address.toBase58();
}

const envLines: string[] = [`CLEAVE_COLLATERAL_MINT=${mint.toBase58()}`];
await fund("admin", admin.publicKey, adminAmount);
for (const [label, addr] of Object.entries(MM_WALLETS)) {
  const ata = await fund(label, new PublicKey(addr), mmAmount);
  envLines.push(`CLEAVE_${label.toUpperCase()}_TOKEN=${ata}`);
}

console.log("\n==> update backend/.env:");
console.log(envLines.join("\n"));
console.log(
  "\n(also re-point CLEAVE_MM_TOKEN for the main MM to the admin's new ATA, " +
    "bump CLEAVE_MM_DEPOSIT_MICRO, and CLEAN_DB-restart so fresh markets list " +
    "on the new mint)"
);
