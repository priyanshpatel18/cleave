//! Health derivations - pure functions, unit-tested. The monitor records raw
//! numbers; thresholds and display states belong to the dashboard.

use cleave_sdk::types::Obs;

/// Samples whose publish_time falls in `[now - window, now]` - the count the
/// program's `settle_expiry` would accept if expiry were now (before the
/// confidence filter).
pub fn samples_in_window(samples: &[Obs], now_ts: i64, window_secs: i64) -> u32 {
    let lo = now_ts.saturating_sub(window_secs.max(0));
    samples
        .iter()
        .filter(|s| s.publish_time >= lo && s.publish_time <= now_ts)
        .count() as u32
}

/// ER slots since the book last committed to base. None when the book has
/// never committed (not yet in ER mode).
pub fn commit_lag(er_slot: u64, last_commit_slot: u64) -> Option<u64> {
    if last_commit_slot == 0 {
        return None;
    }
    Some(er_slot.saturating_sub(last_commit_slot))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obs(publish_time: i64) -> Obs {
        Obs { price: 1, conf: 0, publish_time }
    }

    #[test]
    fn window_counts_inclusive_bounds() {
        let s = [obs(100), obs(160), obs(220), obs(290)];
        // window [100, 220]
        assert_eq!(samples_in_window(&s, 220, 120), 3);
        // future samples (clock skew) are excluded
        assert_eq!(samples_in_window(&s, 220, 0), 1);
        assert_eq!(samples_in_window(&[], 220, 120), 0);
    }

    #[test]
    fn commit_lag_semantics() {
        assert_eq!(commit_lag(1_000, 0), None);
        assert_eq!(commit_lag(1_000, 900), Some(100));
        // commit observed ahead of our slot read -> clamp, not underflow
        assert_eq!(commit_lag(900, 1_000), Some(0));
    }
}
