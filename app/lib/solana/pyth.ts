/**
 * Pyth Lazer SOL/USD push-feed decode: quantized `i64` LE at byte offset 73,
 * divided by 1e8 for a USD float. See `docs/oracles/README.md`.
 */

export const PYTH_PRICE_OFFSET = 73;
export const PYTH_PRICE_SCALE = 100_000_000; // 1e8

/**
 * Decode the quantized price from a Pyth Lazer account's raw data.
 * Returns `null` when the buffer is too short or the price is non-positive.
 */
export function decodePythLazerPrice(data: Uint8Array): number | null {
  if (data.length < PYTH_PRICE_OFFSET + 8) return null;
  const view = new DataView(
    data.buffer,
    data.byteOffset + PYTH_PRICE_OFFSET,
    8
  );
  const raw = Number(view.getBigInt64(0, true));
  if (raw <= 0) return null;
  return raw / PYTH_PRICE_SCALE;
}
