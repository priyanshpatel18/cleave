use anchor_lang::prelude::*;

use crate::constants::MAX_OBS;

/// One oracle observation, prices in collateral base units (micro-USDC).
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default)]
pub struct Obs {
    pub price: u64,
    pub conf: u64,
    pub publish_time: i64,
}

impl Obs {
    pub const SIZE: usize = 8 + 8 + 8;
}

/// Per-market ring buffer of oracle samples recorded by the crank, averaged
/// into a settlement TWAP at expiry.
#[account]
pub struct OracleObservations {
    pub market: Pubkey,
    /// Next write index into `samples` (ring).
    pub head: u16,
    /// `publish_time` of the most recent recorded sample (dedupe guard).
    pub last_publish_time: i64,
    pub bump: u8,
    pub samples: Vec<Obs>,
}

impl OracleObservations {
    pub const SIZE: usize = 8 + 32 + 2 + 8 + 1 + (4 + MAX_OBS * Obs::SIZE);

    pub fn record(&mut self, obs: Obs) {
        if self.samples.len() < MAX_OBS {
            self.samples.push(obs);
        } else {
            self.samples[self.head as usize] = obs;
        }
        self.head = ((self.head as usize + 1) % MAX_OBS) as u16;
        self.last_publish_time = obs.publish_time;
    }
}
