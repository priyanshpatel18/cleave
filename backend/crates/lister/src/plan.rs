//! Listing decisions, pure functions: rolling expiry window + strike ladder.
//! On-chain interaction stays in main.rs; this module only computes what should exist.

const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;
const WEEK: i64 = 7 * DAY;

/// An expiry cadence: expiries land every `period_secs`, offset from the epoch
/// by `anchor_secs` (the epoch was a Thursday; weekly anchors derive from that).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cadence {
    pub period_secs: i64,
    pub anchor_secs: i64,
}

impl Cadence {
    /// Top of every hour.
    pub fn hourly() -> Self {
        Cadence { period_secs: HOUR, anchor_secs: 0 }
    }

    /// Every day at `hour_utc`:00.
    pub fn daily(hour_utc: i64) -> Self {
        Cadence {
            period_secs: DAY,
            anchor_secs: hour_utc.clamp(0, 23) * HOUR,
        }
    }

    /// Every week on `weekday` ("mon".."sun") at `hour_utc`:00.
    pub fn weekly(weekday: &str, hour_utc: i64) -> Self {
        // Days from the epoch's Thursday to the requested weekday.
        let day_offset = match weekday.to_ascii_lowercase().as_str() {
            "thu" | "thursday" => 0,
            "fri" | "friday" => 1,
            "sat" | "saturday" => 2,
            "sun" | "sunday" => 3,
            "mon" | "monday" => 4,
            "tue" | "tuesday" => 5,
            _ => 6, // "wed"
        };
        Cadence {
            period_secs: WEEK,
            anchor_secs: day_offset * DAY + hour_utc.clamp(0, 23) * HOUR,
        }
    }

    /// Parse "hourly" | "daily" | "weekly" (anything else falls back to hourly).
    pub fn parse(s: &str, hour_utc: i64, weekday: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "daily" => Cadence::daily(hour_utc),
            "weekly" => Cadence::weekly(weekday, hour_utc),
            _ => Cadence::hourly(),
        }
    }
}

/// Upcoming expiries on the cadence, all strictly in the future. The nearest
/// expiry is skipped once within `min_horizon_secs` (too late to list).
pub fn next_expiries(now_ts: i64, cadence: Cadence, count: usize, min_horizon_secs: i64) -> Vec<i64> {
    let period = cadence.period_secs.max(1);
    // The cadence point at or before now, then roll forward past the horizon.
    let phase = (now_ts - cadence.anchor_secs).rem_euclid(period);
    let mut first = now_ts - phase;
    while first <= now_ts + min_horizon_secs.max(0) {
        first += period;
    }
    (0..count).map(|i| first + i as i64 * period).collect()
}

/// Strike ladder centred on spot (ATM rounded to `step_usd`), in micro-USDC.
/// Non-positive rungs are dropped, so the ladder can be shorter than `count`.
pub fn strike_ladder(spot_usd: f64, step_usd: f64, count: usize) -> Vec<u64> {
    if !(spot_usd.is_finite() && spot_usd > 0.0) || !(step_usd.is_finite() && step_usd > 0.0) {
        return Vec::new();
    }
    let atm = (spot_usd / step_usd).round() * step_usd;
    let half = (count.saturating_sub(1) / 2) as i64;
    (0..count as i64)
        .filter_map(|i| {
            let strike = atm + (i - half) as f64 * step_usd;
            if strike <= 0.0 {
                return None;
            }
            Some((strike * 1e6).round() as u64)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hourly_top_of_hour() {
        // 2026-01-01 00:00:00 UTC = 1767225600
        let now = 1_767_225_600 + 25 * 60; // 00:25
        let e = next_expiries(now, Cadence::hourly(), 3, 300);
        assert_eq!(
            e,
            vec![
                1_767_225_600 + HOUR,
                1_767_225_600 + 2 * HOUR,
                1_767_225_600 + 3 * HOUR
            ]
        );
    }

    #[test]
    fn hourly_rolls_when_inside_horizon() {
        let now = 1_767_225_600 + 56 * 60; // 00:56, next top-of-hour in 4min
        let e = next_expiries(now, Cadence::hourly(), 1, 300);
        // 4min lead < 5min horizon -> skip to 02:00.
        assert_eq!(e, vec![1_767_225_600 + 2 * HOUR]);
    }

    #[test]
    fn daily_at_hour() {
        let now = 1_767_225_600; // midnight
        let e = next_expiries(now, Cadence::daily(8), 2, HOUR);
        assert_eq!(e, vec![now + 8 * HOUR, now + 8 * HOUR + DAY]);
        // past today's hour -> tomorrow
        let noon = now + 12 * HOUR;
        let e2 = next_expiries(noon, Cadence::daily(8), 1, 0);
        assert_eq!(e2, vec![now + DAY + 8 * HOUR]);
    }

    #[test]
    fn weekly_lands_on_weekday() {
        // 2026-01-01 is a Thursday. Weekly Friday 08:00 from Thu 00:00 -> Fri 08:00.
        let thu = 1_767_225_600;
        let e = next_expiries(thu, Cadence::weekly("fri", 8), 2, HOUR);
        assert_eq!(e, vec![thu + DAY + 8 * HOUR, thu + DAY + 8 * HOUR + WEEK]);
        // verify the day-of-week math: (expiry / DAY) % 7 == 1 (epoch Thu=0 -> Fri=1)
        assert_eq!((e[0] / DAY) % 7, 1);
    }

    #[test]
    fn cadence_parse_fallback() {
        assert_eq!(Cadence::parse("hourly", 8, "fri"), Cadence::hourly());
        assert_eq!(Cadence::parse("daily", 8, "fri"), Cadence::daily(8));
        assert_eq!(Cadence::parse("weekly", 8, "fri"), Cadence::weekly("fri", 8));
        assert_eq!(Cadence::parse("nonsense", 8, "fri"), Cadence::hourly());
    }

    #[test]
    fn expiries_strictly_future() {
        for cadence in [Cadence::hourly(), Cadence::daily(8), Cadence::weekly("sun", 0)] {
            let now = 1_767_225_600 + 12_345;
            for &e in &next_expiries(now, cadence, 3, 600) {
                assert!(e > now + 600);
                assert_eq!((e - cadence.anchor_secs).rem_euclid(cadence.period_secs), 0);
            }
        }
    }

    #[test]
    fn ladder_centred_and_scaled() {
        let l = strike_ladder(151.7, 5.0, 5);
        assert_eq!(
            l,
            vec![140_000_000, 145_000_000, 150_000_000, 155_000_000, 160_000_000]
        );
    }

    #[test]
    fn ladder_drops_non_positive_and_garbage() {
        let l = strike_ladder(4.0, 5.0, 5);
        assert_eq!(l, vec![5_000_000, 10_000_000, 15_000_000]);
        assert!(strike_ladder(0.0, 5.0, 5).is_empty());
        assert!(strike_ladder(f64::NAN, 5.0, 5).is_empty());
        assert!(strike_ladder(150.0, 0.0, 5).is_empty());
    }

    #[test]
    fn single_strike_ladder_is_atm() {
        assert_eq!(strike_ladder(149.0, 5.0, 1), vec![150_000_000]);
    }
}
