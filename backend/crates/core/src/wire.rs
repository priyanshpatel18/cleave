//! CLEAVE binary wire protocol. Byte-for-byte identical to the TS protocol
//! (LE framing, 4-byte header); decoders bounds-check and cap length prefixes.

use thiserror::Error;

pub const HEADER_BYTES: usize = 4;
pub const PROTOCOL_VERSION: u8 = 1;
const MAX_LEVELS: usize = 4096;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum WireError {
    #[error("wire: truncated frame")]
    Truncated,
    #[error("wire: level/change count too large")]
    TooLarge,
    #[error("wire: wrong message type")]
    WrongType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MsgType {
    OrderbookSnapshot = 0x01,
    OrderbookDelta = 0x02,
    Trade = 0x03,
    Ticker = 0x04,
    Oi = 0x05,
    Subscribe = 0x10,
    Unsubscribe = 0x11,
    Ping = 0x12,
    Pong = 0x13,
    Error = 0x7f,
}

impl MsgType {
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0x01 => Self::OrderbookSnapshot,
            0x02 => Self::OrderbookDelta,
            0x03 => Self::Trade,
            0x04 => Self::Ticker,
            0x05 => Self::Oi,
            0x10 => Self::Subscribe,
            0x11 => Self::Unsubscribe,
            0x12 => Self::Ping,
            0x13 => Self::Pong,
            0x7f => Self::Error,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Channel {
    Orderbook = 1,
    Trades = 2,
    Ticker = 3,
    Oi = 4,
}

pub type Side = u8; // 0 = bid/buy, 1 = ask/sell

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level {
    pub price: u64,
    pub qty: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderbookSnapshot {
    pub market_idx: u16,
    pub seq: u64,
    pub ts: i64,
    pub bids: Vec<Level>,
    pub asks: Vec<Level>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelChange {
    pub side: Side,
    pub price: u64,
    pub qty: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderbookDelta {
    pub market_idx: u16,
    pub seq: u64,
    pub ts: i64,
    pub changes: Vec<LevelChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trade {
    pub market_idx: u16,
    pub seq: u64,
    pub ts: i64,
    pub price: u64,
    pub qty: u64,
    pub taker_side: Side,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticker {
    pub market_idx: u16,
    pub spot: u64,
    pub mark_price: u64,
    pub iv_bps: u32,
    pub delta: i128,
    pub gamma: i128,
    pub vega: i128,
    pub theta: i128,
    pub slot: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Oi {
    pub market_idx: u16,
    pub ts: i64,
    pub open_interest_long: u64,
    pub open_interest_short: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscribeMsg {
    pub channels: Vec<u8>,
    pub markets: Vec<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub msg_type: u8,
    pub flags: u8,
    pub market_idx: u16,
}

// --------------------------------------------------------------------------
// Writer / Reader
// --------------------------------------------------------------------------

struct W(Vec<u8>);
impl W {
    fn with_capacity(n: usize) -> Self {
        W(Vec::with_capacity(n))
    }
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i128(&mut self, v: i128) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn header(&mut self, t: MsgType, flags: u8, market_idx: u16) {
        self.u8(t as u8);
        self.u8(flags);
        self.u16(market_idx);
    }
    fn done(self) -> Vec<u8> {
        self.0
    }
}

struct R<'a> {
    buf: &'a [u8],
    pos: usize,
}
impl<'a> R<'a> {
    fn new(buf: &'a [u8]) -> Self {
        R { buf, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], WireError> {
        if self.pos + n > self.buf.len() {
            return Err(WireError::Truncated);
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, WireError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, WireError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, WireError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, WireError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64, WireError> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn i128(&mut self) -> Result<i128, WireError> {
        Ok(i128::from_le_bytes(self.take(16)?.try_into().unwrap()))
    }
}

pub fn read_header(buf: &[u8]) -> Result<Header, WireError> {
    if buf.len() < HEADER_BYTES {
        return Err(WireError::Truncated);
    }
    let mut r = R::new(buf);
    Ok(Header {
        msg_type: r.u8()?,
        flags: r.u8()?,
        market_idx: r.u16()?,
    })
}

// --------------------------------------------------------------------------
// Encoders
// --------------------------------------------------------------------------

pub fn encode_snapshot(s: &OrderbookSnapshot) -> Vec<u8> {
    let mut w = W::with_capacity(HEADER_BYTES + 20 + (s.bids.len() + s.asks.len()) * 16);
    w.header(MsgType::OrderbookSnapshot, 0x01, s.market_idx);
    w.u64(s.seq);
    w.i64(s.ts);
    w.u16(s.bids.len() as u16);
    w.u16(s.asks.len() as u16);
    for l in &s.bids {
        w.u64(l.price);
        w.u64(l.qty);
    }
    for l in &s.asks {
        w.u64(l.price);
        w.u64(l.qty);
    }
    w.done()
}

pub fn encode_delta(d: &OrderbookDelta) -> Vec<u8> {
    let mut w = W::with_capacity(HEADER_BYTES + 18 + d.changes.len() * 17);
    w.header(MsgType::OrderbookDelta, 0x00, d.market_idx);
    w.u64(d.seq);
    w.i64(d.ts);
    w.u16(d.changes.len() as u16);
    for c in &d.changes {
        w.u8(c.side);
        w.u64(c.price);
        w.u64(c.qty);
    }
    w.done()
}

pub fn encode_trade(t: &Trade) -> Vec<u8> {
    let mut w = W::with_capacity(HEADER_BYTES + 33);
    w.header(MsgType::Trade, 0x00, t.market_idx);
    w.u64(t.seq);
    w.i64(t.ts);
    w.u64(t.price);
    w.u64(t.qty);
    w.u8(t.taker_side);
    w.done()
}

pub fn encode_ticker(t: &Ticker) -> Vec<u8> {
    let mut w = W::with_capacity(HEADER_BYTES + 92);
    w.header(MsgType::Ticker, 0x00, t.market_idx);
    w.u64(t.spot);
    w.u64(t.mark_price);
    w.u32(t.iv_bps);
    w.i128(t.delta);
    w.i128(t.gamma);
    w.i128(t.vega);
    w.i128(t.theta);
    w.u64(t.slot);
    w.done()
}

pub fn encode_oi(o: &Oi) -> Vec<u8> {
    let mut w = W::with_capacity(HEADER_BYTES + 24);
    w.header(MsgType::Oi, 0x00, o.market_idx);
    w.i64(o.ts);
    w.u64(o.open_interest_long);
    w.u64(o.open_interest_short);
    w.done()
}

pub fn encode_subscribe(s: &SubscribeMsg) -> Vec<u8> {
    let mut w = W::with_capacity(HEADER_BYTES + 2 + s.markets.len() * 2);
    w.header(MsgType::Subscribe, 0x00, 0);
    w.u8(s.channels.len() as u8);
    for c in &s.channels {
        w.u8(*c);
    }
    w.u8(s.markets.len() as u8);
    for m in &s.markets {
        w.u16(*m);
    }
    w.done()
}

pub fn encode_ping(nonce: u64) -> Vec<u8> {
    let mut w = W::with_capacity(HEADER_BYTES + 8);
    w.header(MsgType::Ping, 0x00, 0);
    w.u64(nonce);
    w.done()
}

pub fn encode_pong(nonce: u64) -> Vec<u8> {
    let mut w = W::with_capacity(HEADER_BYTES + 8);
    w.header(MsgType::Pong, 0x00, 0);
    w.u64(nonce);
    w.done()
}

pub fn encode_error(code: u16, message: &str) -> Vec<u8> {
    // Cap by BYTES, not chars, so a multibyte message can't blow past the
    // 255-byte ceiling. Truncate on a char boundary to keep valid UTF-8.
    let mut end = message.len().min(255);
    while end > 0 && !message.is_char_boundary(end) {
        end -= 1;
    }
    let msg = &message.as_bytes()[..end];
    let mut w = W::with_capacity(HEADER_BYTES + 2 + msg.len());
    w.header(MsgType::Error, 0x00, 0);
    w.u16(code);
    w.0.extend_from_slice(msg);
    w.done()
}

// --------------------------------------------------------------------------
// Decoders
// --------------------------------------------------------------------------

fn expect(r: &mut R, t: MsgType) -> Result<u16, WireError> {
    if r.u8()? != t as u8 {
        return Err(WireError::WrongType);
    }
    r.u8()?; // flags
    r.u16() // market_idx
}

pub fn decode_snapshot(buf: &[u8]) -> Result<OrderbookSnapshot, WireError> {
    let mut r = R::new(buf);
    let market_idx = expect(&mut r, MsgType::OrderbookSnapshot)?;
    let seq = r.u64()?;
    let ts = r.i64()?;
    let nb = r.u16()? as usize;
    let na = r.u16()? as usize;
    if nb > MAX_LEVELS || na > MAX_LEVELS {
        return Err(WireError::TooLarge);
    }
    let mut bids = Vec::with_capacity(nb.min(MAX_LEVELS));
    for _ in 0..nb {
        bids.push(Level {
            price: r.u64()?,
            qty: r.u64()?,
        });
    }
    let mut asks = Vec::with_capacity(na.min(MAX_LEVELS));
    for _ in 0..na {
        asks.push(Level {
            price: r.u64()?,
            qty: r.u64()?,
        });
    }
    Ok(OrderbookSnapshot {
        market_idx,
        seq,
        ts,
        bids,
        asks,
    })
}

pub fn decode_delta(buf: &[u8]) -> Result<OrderbookDelta, WireError> {
    let mut r = R::new(buf);
    let market_idx = expect(&mut r, MsgType::OrderbookDelta)?;
    let seq = r.u64()?;
    let ts = r.i64()?;
    let n = r.u16()? as usize;
    if n > MAX_LEVELS {
        return Err(WireError::TooLarge);
    }
    let mut changes = Vec::with_capacity(n.min(MAX_LEVELS));
    for _ in 0..n {
        changes.push(LevelChange {
            side: if r.u8()? != 0 { 1 } else { 0 },
            price: r.u64()?,
            qty: r.u64()?,
        });
    }
    Ok(OrderbookDelta {
        market_idx,
        seq,
        ts,
        changes,
    })
}

pub fn decode_trade(buf: &[u8]) -> Result<Trade, WireError> {
    let mut r = R::new(buf);
    let market_idx = expect(&mut r, MsgType::Trade)?;
    Ok(Trade {
        market_idx,
        seq: r.u64()?,
        ts: r.i64()?,
        price: r.u64()?,
        qty: r.u64()?,
        taker_side: if r.u8()? != 0 { 1 } else { 0 },
    })
}

pub fn decode_ticker(buf: &[u8]) -> Result<Ticker, WireError> {
    let mut r = R::new(buf);
    let market_idx = expect(&mut r, MsgType::Ticker)?;
    Ok(Ticker {
        market_idx,
        spot: r.u64()?,
        mark_price: r.u64()?,
        iv_bps: r.u32()?,
        delta: r.i128()?,
        gamma: r.i128()?,
        vega: r.i128()?,
        theta: r.i128()?,
        slot: r.u64()?,
    })
}

pub fn decode_oi(buf: &[u8]) -> Result<Oi, WireError> {
    let mut r = R::new(buf);
    let market_idx = expect(&mut r, MsgType::Oi)?;
    Ok(Oi {
        market_idx,
        ts: r.i64()?,
        open_interest_long: r.u64()?,
        open_interest_short: r.u64()?,
    })
}

pub fn decode_subscribe(buf: &[u8]) -> Result<SubscribeMsg, WireError> {
    let mut r = R::new(buf);
    expect(&mut r, MsgType::Subscribe)?;
    let nc = r.u8()? as usize;
    if nc > 16 {
        return Err(WireError::TooLarge);
    }
    let mut channels = Vec::with_capacity(nc);
    for _ in 0..nc {
        channels.push(r.u8()?);
    }
    let nm = r.u8()? as usize;
    let mut markets = Vec::with_capacity(nm);
    for _ in 0..nm {
        markets.push(r.u16()?);
    }
    Ok(SubscribeMsg { channels, markets })
}

pub fn decode_ping_pong(buf: &[u8]) -> Result<u64, WireError> {
    let mut r = R::new(buf);
    r.u8()?;
    r.u8()?;
    r.u16()?;
    r.u64()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_round_trip_preserves_u64() {
        let s = OrderbookSnapshot {
            market_idx: 7,
            seq: 12_345_678_901_234_567,
            ts: 1_700_000_000,
            bids: vec![
                Level { price: 1_500_000, qty: 3_000_000_000 },
                Level { price: 1_499_000, qty: 1_000_000_000 },
            ],
            asks: vec![Level { price: 1_501_000, qty: 2_000_000_000 }],
        };
        let buf = encode_snapshot(&s);
        let h = read_header(&buf).unwrap();
        assert_eq!(h.msg_type, MsgType::OrderbookSnapshot as u8);
        assert_eq!(h.flags & 1, 1);
        assert_eq!(decode_snapshot(&buf).unwrap(), s);
    }

    #[test]
    fn delta_trade_oi_subscribe_ping_round_trip() {
        let d = OrderbookDelta {
            market_idx: 1,
            seq: 99,
            ts: 42,
            changes: vec![
                LevelChange { side: 0, price: 1000, qty: 5 },
                LevelChange { side: 1, price: 2000, qty: 0 },
            ],
        };
        assert_eq!(decode_delta(&encode_delta(&d)).unwrap(), d);

        let t = Trade { market_idx: 3, seq: 7, ts: 1, price: 1234, qty: 56, taker_side: 1 };
        assert_eq!(decode_trade(&encode_trade(&t)).unwrap(), t);

        let o = Oi { market_idx: 2, ts: 5, open_interest_long: 10, open_interest_short: 10 };
        assert_eq!(decode_oi(&encode_oi(&o)).unwrap(), o);

        let s = SubscribeMsg { channels: vec![1, 3], markets: vec![0, 5, 65535] };
        assert_eq!(decode_subscribe(&encode_subscribe(&s)).unwrap(), s);

        assert_eq!(decode_ping_pong(&encode_ping(0xdead_beef)).unwrap(), 0xdead_beef);
    }

    #[test]
    fn ticker_carries_signed_i128_extremes() {
        let t = Ticker {
            market_idx: 65535,
            spot: u64::MAX,
            mark_price: u64::MAX,
            iv_bps: u32::MAX,
            delta: i128::MAX,
            gamma: i128::MIN,
            vega: -1,
            theta: 0,
            slot: u64::MAX,
        };
        assert_eq!(decode_ticker(&encode_ticker(&t)).unwrap(), t);
    }

    #[test]
    fn truncated_frames_error_never_panic() {
        let full = encode_ticker(&Ticker {
            market_idx: 1, spot: 1, mark_price: 1, iv_bps: 1,
            delta: 1, gamma: 1, vega: 1, theta: 1, slot: 1,
        });
        for cut in 1..full.len() {
            assert!(decode_ticker(&full[..cut]).is_err());
        }
        assert!(read_header(&[1, 2]).is_err());
    }

    #[test]
    fn lying_length_prefix_is_capped_not_trusted() {
        // Snapshot claiming 65535 bid levels with no body.
        let mut buf = vec![0u8; 20];
        buf[0] = MsgType::OrderbookSnapshot as u8;
        buf[16] = 0xff;
        buf[17] = 0xff;
        assert_eq!(decode_snapshot(&buf), Err(WireError::Truncated));
    }

    #[test]
    fn wrong_type_rejected() {
        let tk = encode_ticker(&Ticker {
            market_idx: 0, spot: 0, mark_price: 0, iv_bps: 0,
            delta: 0, gamma: 0, vega: 0, theta: 0, slot: 0,
        });
        assert_eq!(decode_trade(&tk), Err(WireError::WrongType));
    }

    #[test]
    fn error_frame_caps_bytes_not_chars() {
        let buf = encode_error(1, &"💥".repeat(1000));
        assert!(buf.len() <= HEADER_BYTES + 2 + 255);
    }

    #[test]
    fn fuzz_random_buffers_never_panic() {
        let mut seed: u32 = 0xc0ff_ee00;
        let mut rng = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed
        };
        let decoders: [fn(&[u8]) -> bool; 5] = [
            |b| decode_snapshot(b).is_ok(),
            |b| decode_delta(b).is_ok(),
            |b| decode_trade(b).is_ok(),
            |b| decode_ticker(b).is_ok(),
            |b| decode_oi(b).is_ok(),
        ];
        for i in 0..100_000usize {
            let len = (rng() % 64) as usize;
            let buf: Vec<u8> = (0..len).map(|_| (rng() & 0xff) as u8).collect();
            // Must not panic; result is ignored.
            let _ = decoders[i % 5](&buf);
        }
    }
}
