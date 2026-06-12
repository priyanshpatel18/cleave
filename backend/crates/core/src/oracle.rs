//! Off-chain reader for the Pyth pull `PriceUpdateV2` account (same layout the
//! program validates on-chain). Hand-rolled decode: short buffers return None, never panic.

use solana_address::Address;

use crate::rpc::Rpc;

/// One decoded Pyth observation, in human units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotSample {
    /// Price in float USD (exponent applied).
    pub price_usd: f64,
    /// Confidence interval in float USD.
    pub conf_usd: f64,
    pub publish_time: i64,
    pub feed_id: [u8; 32],
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        if end > self.data.len() {
            return None;
        }
        let out = &self.data[self.pos..end];
        self.pos = end;
        Some(out)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn i32_le(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn i64_le(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn u64_le(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

/// Decode a Pyth `PriceUpdateV2` account. Returns None on any structural
/// mismatch or non-positive price.
pub fn decode_price_update_v2(data: &[u8]) -> Option<SpotSample> {
    let mut c = Cursor { data, pos: 0 };
    c.take(8)?; // anchor discriminator
    c.take(32)?; // write_authority
    match c.u8()? {
        0 => {
            c.u8()?; // Partial { num_signatures }
        }
        1 => {} // Full
        _ => return None,
    }
    let feed_id: [u8; 32] = c.take(32)?.try_into().ok()?;
    let price = c.i64_le()?;
    let conf = c.u64_le()?;
    let exponent = c.i32_le()?;
    let publish_time = c.i64_le()?;
    if price <= 0 || !(-18..=18).contains(&exponent) {
        return None;
    }
    let scale = 10f64.powi(exponent);
    Some(SpotSample {
        price_usd: price as f64 * scale,
        conf_usd: conf as f64 * scale,
        publish_time,
        feed_id,
    })
}

/// Fetch + decode the oracle account a `Market` points at (`market.oracle`).
/// Returns None when the account is missing or undecodable.
pub async fn read_spot(rpc: &Rpc, oracle: &Address) -> Option<SpotSample> {
    let acc = rpc.account(oracle).await.ok()??;
    decode_price_update_v2(&acc.data)
}

/// A sample older than `max_age_secs` should not drive quoting.
pub fn is_fresh(sample: &SpotSample, now_ts: i64, max_age_secs: i64) -> bool {
    now_ts.saturating_sub(sample.publish_time) <= max_age_secs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(price: i64, conf: u64, expo: i32, publish_time: i64, full: bool) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&[0u8; 8]); // discriminator
        v.extend_from_slice(&[7u8; 32]); // write_authority
        if full {
            v.push(1);
        } else {
            v.push(0);
            v.push(3); // num_signatures
        }
        v.extend_from_slice(&[9u8; 32]); // feed_id
        v.extend_from_slice(&price.to_le_bytes());
        v.extend_from_slice(&conf.to_le_bytes());
        v.extend_from_slice(&expo.to_le_bytes());
        v.extend_from_slice(&publish_time.to_le_bytes());
        v.extend_from_slice(&publish_time.to_le_bytes()); // prev_publish_time
        v.extend_from_slice(&price.to_le_bytes()); // ema_price
        v.extend_from_slice(&conf.to_le_bytes()); // ema_conf
        v.extend_from_slice(&0u64.to_le_bytes()); // posted_slot
        v
    }

    #[test]
    fn decodes_full_and_partial_verification() {
        // 150.25 USD with expo -8
        let full = encode(15_025_000_000, 5_000_000, -8, 1_700_000_000, true);
        let s = decode_price_update_v2(&full).unwrap();
        assert!((s.price_usd - 150.25).abs() < 1e-9);
        assert!((s.conf_usd - 0.05).abs() < 1e-9);
        assert_eq!(s.publish_time, 1_700_000_000);
        assert_eq!(s.feed_id, [9u8; 32]);

        let partial = encode(15_025_000_000, 5_000_000, -8, 1_700_000_000, false);
        assert_eq!(decode_price_update_v2(&partial).unwrap(), s);
    }

    #[test]
    fn rejects_garbage() {
        assert!(decode_price_update_v2(&[]).is_none());
        assert!(decode_price_update_v2(&[0u8; 40]).is_none());
        // truncated right before the price
        let full = encode(1, 1, -8, 1, true);
        assert!(decode_price_update_v2(&full[..80]).is_none());
        // non-positive price
        let neg = encode(-5, 1, -8, 1, true);
        assert!(decode_price_update_v2(&neg).is_none());
        // absurd exponent
        let expo = encode(1, 1, 99, 1, true);
        assert!(decode_price_update_v2(&expo).is_none());
        // unknown verification tag
        let mut bad = encode(1, 1, -8, 1, true);
        bad[40] = 2;
        assert!(decode_price_update_v2(&bad).is_none());
    }

    #[test]
    fn freshness_window() {
        let s = decode_price_update_v2(&encode(1_000, 1, -2, 1_000, true)).unwrap();
        assert!(is_fresh(&s, 1_060, 120));
        assert!(is_fresh(&s, 1_120, 120));
        assert!(!is_fresh(&s, 1_121, 120));
    }
}
