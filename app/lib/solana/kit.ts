/**
 * Bridge between `@solana/wallet-adapter-react` (web3.js v1) and `@solana/kit`;
 * the two stacks do not share Connection/Transaction/Signer types.
 */

import {
  type Address,
  type Base64EncodedWireTransaction,
  type ReadonlyUint8Array,
  type Rpc,
  type SolanaRpcApi,
  type TransactionPartialSigner,
  type SignatureBytes,
  address,
  appendTransactionMessageInstruction,
  appendTransactionMessageInstructions,
  compileTransaction,
  createSolanaRpc,
  createTransactionMessage,
  getBase58Decoder,
  getBase64Decoder,
  pipe,
  setTransactionMessageFeePayerSigner,
  setTransactionMessageLifetimeUsingBlockhash,
} from "@solana/kit";
import {
  PublicKey,
  VersionedTransaction,
  type Transaction as Web3Transaction,
} from "@solana/web3.js";
import type { WalletContextState } from "@solana/wallet-adapter-react";

import { clusterEndpoints } from "@/lib/solana/cluster";

// ---------- RPC factories ----------
// Module-level singletons: one kit `Rpc` per endpoint.

let baseRpcSingleton: Rpc<SolanaRpcApi> | null = null;
let erRpcSingleton: Rpc<SolanaRpcApi> | null = null;

export function createBaseRpc(): Rpc<SolanaRpcApi> {
  return (baseRpcSingleton ??= createSolanaRpc(clusterEndpoints.baseRpcUrl));
}

export function createErRpc(): Rpc<SolanaRpcApi> {
  return (erRpcSingleton ??= createSolanaRpc(clusterEndpoints.erRpcUrl));
}

// ---------- Wallet → kit signer adapter ----------

/**
 * A kit signer backed by a wallet-adapter wallet. Beyond the standard
 * `TransactionPartialSigner` (so the generated instruction builders accept it),
 * it exposes `signFullTransaction`, which returns the *exact* wire bytes the
 * wallet signed - the send path must transmit those, never re-serialize its own
 * message and bolt the signature on (a priority-fee injection or any other
 * wallet-side edit would then desync the signature → "signature verification
 * failure").
 */
export type WalletKitSigner = TransactionPartialSigner & {
  signFullTransaction(
    messageBytes: ReadonlyUint8Array | ReadonlyArray<number>
  ): Promise<Uint8Array>;
};

/**
 * Wrap a wallet-adapter `WalletContextState` as a {@link WalletKitSigner}.
 * Throws synchronously if the wallet isn't connected or lacks `signTransaction`.
 */
export function kitSignerFromWallet(
  wallet: WalletContextState
): WalletKitSigner {
  const publicKey = wallet.publicKey;
  const signTx = wallet.signTransaction;
  if (!publicKey) {
    throw new Error("kitSignerFromWallet: wallet is not connected");
  }
  if (!signTx) {
    throw new Error(
      "kitSignerFromWallet: wallet does not expose signTransaction"
    );
  }
  const kitAddress = address(publicKey.toBase58());

  // Reconstruct a v1 tx from the compiled message, have the wallet sign it,
  // and hand back whatever it signed - message AND signatures together.
  async function signWallet(
    messageBytes: ReadonlyUint8Array | ReadonlyArray<number>
  ): Promise<VersionedTransaction> {
    const vtx = VersionedTransaction.deserialize(
      // Fresh buffer so the wallet can't mutate ours.
      new Uint8Array(assembleVersionedTxBytes(messageBytes))
    );
    return signTx!(vtx);
  }

  return {
    address: kitAddress,
    async signTransactions(transactions) {
      const out: Array<Record<Address, SignatureBytes>> = [];
      for (const tx of transactions) {
        const signed = await signWallet(tx.messageBytes);
        const idx = signed.message.staticAccountKeys.findIndex((k) =>
          k.equals(publicKey)
        );
        if (idx < 0) {
          throw new Error(
            "kitSignerFromWallet: signer pubkey not present in tx message"
          );
        }
        const sigBytes = signed.signatures[idx];
        if (!sigBytes || sigBytes.length !== 64) {
          throw new Error(
            "kitSignerFromWallet: missing signature on returned tx"
          );
        }
        out.push({ [kitAddress]: sigBytes as SignatureBytes } as Record<
          Address,
          SignatureBytes
        >);
      }
      return out;
    },
    async signFullTransaction(messageBytes) {
      const signed = await signWallet(messageBytes);
      // The fee payer's slot must hold a real (non-zero) signature; some wallets
      // return the tx unsigned, which the RPC then rejects with the cryptic
      // "Transaction signature verification failure". Fail loudly instead.
      const idx = signed.message.staticAccountKeys.findIndex((k) =>
        k.equals(publicKey)
      );
      const sig = idx >= 0 ? signed.signatures[idx] : undefined;
      if (!sig || sig.length !== 64 || sig.every((b) => b === 0)) {
        throw new Error(
          "wallet returned an unsigned transaction (no fee-payer signature) - " +
            "the wallet may not support signing this transaction, be locked, or " +
            "be on the wrong network"
        );
      }
      return signed.serialize();
    },
  };
}

/**
 * Kit `messageBytes` is just the compiled message; prepend zeroed signature
 * slots so `VersionedTransaction.deserialize` parses (wallet fills them on sign).
 */
function assembleVersionedTxBytes(
  messageBytes: ReadonlyUint8Array | ReadonlyArray<number>
): Uint8Array {
  // Writable copy so v1's deserializer never sees a read-only view.
  const msg = new Uint8Array(messageBytes as ArrayLike<number>);
  // `numRequiredSignatures` sits at offset 1 in a v0 message, offset 0 in legacy.
  const versionPrefix = msg[0];
  const isVersioned = versionPrefix !== undefined && (versionPrefix & 0x80) !== 0;
  const numRequiredSigs = isVersioned ? msg[1] : msg[0];
  if (numRequiredSigs === undefined) {
    throw new Error("assembleVersionedTxBytes: message bytes empty");
  }
  // Encode signature count as a single-byte short-vec (works for <128).
  if (numRequiredSigs >= 128) {
    throw new Error(
      "assembleVersionedTxBytes: short-vec for >=128 sigs not supported"
    );
  }
  const out = new Uint8Array(1 + 64 * numRequiredSigs + msg.length);
  out[0] = numRequiredSigs;
  // sig slots are already zero-filled by Uint8Array init.
  out.set(msg, 1 + 64 * numRequiredSigs);
  return out;
}

// ---------- Blockhash helper ----------

export async function getRecentBlockhashForBase(rpc: Rpc<SolanaRpcApi>) {
  const { value } = await rpc.getLatestBlockhash({ commitment: "confirmed" }).send();
  return value;
}

export async function getRecentBlockhashForEr(rpc: Rpc<SolanaRpcApi>) {
  const { value } = await rpc.getLatestBlockhash({ commitment: "confirmed" }).send();
  return value;
}

// ---------- Single-instruction send helpers ----------

type AnyInstruction = Parameters<typeof appendTransactionMessageInstruction>[0];

/**
 * `JSON.stringify` that won't throw on BigInt. Kit RPC error `context` and a
 * transaction's `status.err` carry BigInt fields (slots, codes); the default
 * serializer throws "Do not know how to serialize a BigInt", which would mask
 * the real revert reason. Render BigInts as strings instead.
 */
function safeJson(value: unknown): string {
  return JSON.stringify(value, (_k, v) =>
    typeof v === "bigint" ? v.toString() : v
  );
}

/** Compile the message, have the wallet sign it, and send those exact bytes. */
async function signAndSend(
  rpc: Rpc<SolanaRpcApi>,
  signer: WalletKitSigner,
  ixs: AnyInstruction[],
  // ER sends MUST skip preflight: the MagicBlock ER's preflight simulation
  // rejects otherwise-valid txs with "signature verification failure" (-32003).
  // All MagicBlock examples (and our backend) send to the ER with skipPreflight.
  // Base sends keep preflight on so real program errors surface before send.
  skipPreflight = false
): Promise<string> {
  const { value: blockhash } = await rpc
    .getLatestBlockhash({ commitment: "confirmed" })
    .send();

  // LEGACY, not v0: the MagicBlock ER validator misreads a v0 message's `0x80`
  // version-prefix byte as a 128-signature count, desyncs sigverify, and rejects
  // the tx with "Transaction signature verification failure" (-32003). The
  // backend signs legacy txs to the same ER and they land; match that. No
  // address-lookup tables are used here, so legacy costs us nothing.
  const message = pipe(
    createTransactionMessage({ version: "legacy" }),
    (m) => setTransactionMessageFeePayerSigner(signer, m),
    (m) => setTransactionMessageLifetimeUsingBlockhash(blockhash, m),
    (m) => appendTransactionMessageInstructions(ixs, m)
  );

  // Compile (no signing) → wallet signs the reconstructed tx → send the exact
  // signed bytes. Sending kit's own message with a bolted-on signature breaks
  // if the wallet edits the tx, so we transmit what was actually signed.
  const compiled = compileTransaction(message);
  const signedBytes = await signer.signFullTransaction(compiled.messageBytes);
  const wireBase64 = getBase64Decoder().decode(
    signedBytes
  ) as Base64EncodedWireTransaction;

  // Build marker proves the new signing path is live; if you still see
  // "Transaction signature verification failure" without this log, the bundle
  // is stale (hard-refresh / restart the dev server).
  console.debug(
    "[cleave tx] signAndSend v4 (legacy) - reqSigs=%d wireBytes=%d skipPreflight=%s",
    compiled.messageBytes[0],
    signedBytes.length,
    skipPreflight
  );

  const signature = await rpc
    .sendTransaction(wireBase64, {
      encoding: "base64",
      preflightCommitment: "confirmed",
      skipPreflight,
    })
    .send()
    .catch((e: unknown) => {
      // Surface the validator's real reason (program logs / instruction error)
      // instead of the bare top-line message.
      const detail = safeJson((e as { context?: unknown })?.context ?? {});
      console.error("[cleave tx] sendTransaction failed", e);
      throw new Error(
        `${e instanceof Error ? e.message : String(e)}${
          detail !== "{}" ? ` - ${detail}` : ""
        }`
      );
    });

  // Plain status polling; the kit confirm factory needs a WS client.
  await pollSignatureConfirmed(rpc, signature);
  return signature as string;
}

export function sendIxToBase(
  rpc: Rpc<SolanaRpcApi>,
  signer: WalletKitSigner,
  ix: AnyInstruction
): Promise<string> {
  return signAndSend(rpc, signer, [ix]);
}

/** Several instructions in ONE transaction (one wallet signature). */
export function sendIxsToBase(
  rpc: Rpc<SolanaRpcApi>,
  signer: WalletKitSigner,
  ixs: AnyInstruction[]
): Promise<string> {
  return signAndSend(rpc, signer, ixs);
}

export function sendIxToEr(
  rpc: Rpc<SolanaRpcApi>,
  signer: WalletKitSigner,
  ix: AnyInstruction
): Promise<string> {
  // ER → skipPreflight: true (see signAndSend). On-chain reverts still surface
  // via pollSignatureConfirmed's status.err check after the tx lands.
  return signAndSend(rpc, signer, [ix], true);
}

/** Several instructions in ONE ER transaction (one wallet signature). */
export function sendIxsToEr(
  rpc: Rpc<SolanaRpcApi>,
  signer: WalletKitSigner,
  ixs: AnyInstruction[]
): Promise<string> {
  return signAndSend(rpc, signer, ixs, true);
}

// ---------- internals ----------

async function pollSignatureConfirmed(
  rpc: Rpc<SolanaRpcApi>,
  signature: Parameters<typeof rpc.getSignatureStatuses>[0][number],
  timeoutMs = 30_000
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  let delay = 250;
  while (Date.now() < deadline) {
    const { value } = await rpc.getSignatureStatuses([signature]).send();
    const status = value[0];
    if (
      status?.confirmationStatus === "confirmed" ||
      status?.confirmationStatus === "finalized"
    ) {
      if (status.err) {
        throw new Error(
          `Transaction ${signature} failed: ${safeJson(status.err)}`
        );
      }
      return;
    }
    await new Promise((r) => setTimeout(r, delay));
    delay = Math.min(delay * 1.5, 2000);
  }
  throw new Error(
    `Transaction ${signature} not confirmed within ${timeoutMs}ms`
  );
}

// ---------- exports for convenience ----------

export type { Rpc, SolanaRpcApi, TransactionPartialSigner };

/** Construct an `Address` from a v1 `PublicKey` or base58 string. */
export function pkToAddress(pk: PublicKey | string): Address {
  const s = typeof pk === "string" ? pk : pk.toBase58();
  return address(s);
}

/**
 * Base58-encode a raw 32-byte address. Useful for debugging.
 */
export function addressFromBytes(bytes: Uint8Array): Address {
  if (bytes.length !== 32) {
    throw new Error(
      `addressFromBytes: expected 32 bytes, got ${bytes.length}`
    );
  }
  const s = getBase58Decoder().decode(bytes);
  return address(s);
}

// Re-export `address` so consumers don't need to import @solana/kit
// directly for the most common need.
export { address };

// Helper to silence "unused" lint when a tx ref is needed.
export type Web3TxAlias = Web3Transaction;
