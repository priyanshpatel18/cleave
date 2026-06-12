// CLEAVE binary wire protocol, browser client copy. Canonical impl is
// backend/crates/core/src/wire.rs; keep the two byte-identical.

export enum MsgType {
  // server -> client
  OrderbookSnapshot = 0x01,
  OrderbookDelta = 0x02,
  Trade = 0x03,
  Ticker = 0x04,
  Oi = 0x05,
  // client -> server
  Subscribe = 0x10,
  Unsubscribe = 0x11,
  Ping = 0x12,
  Pong = 0x13,
  // either direction
  Error = 0x7f,
}

export enum Channel {
  Orderbook = 1,
  Trades = 2,
  Ticker = 3,
  Oi = 4,
}

export const HEADER_BYTES = 4;
export const PROTOCOL_VERSION = 1;

export interface Header {
  type: MsgType;
  flags: number; // bit0: snapshot. bits1-7: reserved.
  marketIdx: number; // u16 index into the gateway's market table
}

export interface Level {
  price: bigint;
  qty: bigint;
}

export interface OrderbookSnapshot {
  marketIdx: number;
  seq: bigint;
  ts: bigint;
  bids: Level[];
  asks: Level[];
}

export type Side = 0 | 1; // 0 = bid/buy, 1 = ask/sell

export interface LevelChange {
  side: Side;
  price: bigint;
  qty: bigint; // 0 => remove this price level
}

export interface OrderbookDelta {
  marketIdx: number;
  seq: bigint;
  ts: bigint;
  changes: LevelChange[];
}

export interface Trade {
  marketIdx: number;
  seq: bigint;
  ts: bigint;
  price: bigint;
  qty: bigint;
  takerSide: Side;
}

export interface Ticker {
  marketIdx: number;
  spot: bigint;
  markPrice: bigint;
  ivBps: number;
  delta: bigint;
  gamma: bigint;
  vega: bigint;
  theta: bigint;
  slot: bigint;
}

export interface Oi {
  marketIdx: number;
  ts: bigint;
  openInterestLong: bigint;
  openInterestShort: bigint;
}

export interface SubscribeMsg {
  channels: Channel[];
  markets: number[]; // market indices; empty = all
}

// ---------------------------------------------------------------------------
// Growable writer
// ---------------------------------------------------------------------------

class Writer {
  private buf: Uint8Array;
  private view: DataView;
  private pos = 0;
  constructor(initial = 64) {
    this.buf = new Uint8Array(initial);
    this.view = new DataView(this.buf.buffer);
  }
  private ensure(n: number) {
    if (this.pos + n <= this.buf.length) return;
    let cap = this.buf.length * 2;
    while (cap < this.pos + n) cap *= 2;
    const next = new Uint8Array(cap);
    next.set(this.buf);
    this.buf = next;
    this.view = new DataView(this.buf.buffer);
  }
  u8(v: number) { this.ensure(1); this.view.setUint8(this.pos, v & 0xff); this.pos += 1; }
  u16(v: number) { this.ensure(2); this.view.setUint16(this.pos, v & 0xffff, true); this.pos += 2; }
  u32(v: number) { this.ensure(4); this.view.setUint32(this.pos, v >>> 0, true); this.pos += 4; }
  u64(v: bigint) { this.ensure(8); this.view.setBigUint64(this.pos, BigInt.asUintN(64, v), true); this.pos += 8; }
  i64(v: bigint) { this.ensure(8); this.view.setBigInt64(this.pos, BigInt.asIntN(64, v), true); this.pos += 8; }
  i128(v: bigint) {
    this.ensure(16);
    const u = BigInt.asUintN(128, v);
    this.view.setBigUint64(this.pos, u & 0xffffffffffffffffn, true);
    this.view.setBigUint64(this.pos + 8, (u >> 64n) & 0xffffffffffffffffn, true);
    this.pos += 16;
  }
  bytes(): Uint8Array { return this.buf.slice(0, this.pos); }
}

class WireReader {
  pos = 0;
  private view: DataView;
  constructor(public buf: Uint8Array) {
    this.view = new DataView(buf.buffer, buf.byteOffset, buf.byteLength);
  }
  private need(n: number) {
    if (this.pos + n > this.buf.length) throw new RangeError("wire: truncated frame");
  }
  u8() { this.need(1); return this.view.getUint8(this.pos++); }
  u16() { this.need(2); const v = this.view.getUint16(this.pos, true); this.pos += 2; return v; }
  u32() { this.need(4); const v = this.view.getUint32(this.pos, true); this.pos += 4; return v; }
  u64() { this.need(8); const v = this.view.getBigUint64(this.pos, true); this.pos += 8; return v; }
  i64() { this.need(8); const v = this.view.getBigInt64(this.pos, true); this.pos += 8; return v; }
  i128() {
    this.need(16);
    const lo = this.view.getBigUint64(this.pos, true);
    const hi = this.view.getBigInt64(this.pos + 8, true);
    this.pos += 16;
    return (hi << 64n) | lo;
  }
}

function header(w: Writer, type: MsgType, flags: number, marketIdx: number) {
  w.u8(type);
  w.u8(flags);
  w.u16(marketIdx);
}

export function readHeader(buf: Uint8Array): Header {
  if (buf.length < HEADER_BYTES) throw new RangeError("wire: frame shorter than header");
  const r = new WireReader(buf);
  return { type: r.u8(), flags: r.u8(), marketIdx: r.u16() };
}

// ---------------------------------------------------------------------------
// Encoders
// ---------------------------------------------------------------------------

const MAX_LEVELS = 4096; // sanity cap so a hostile/buggy peer can't allocate forever

export function encodeSnapshot(s: OrderbookSnapshot): Uint8Array {
  const w = new Writer(HEADER_BYTES + 20 + (s.bids.length + s.asks.length) * 16);
  header(w, MsgType.OrderbookSnapshot, 0x01, s.marketIdx);
  w.u64(s.seq);
  w.i64(s.ts);
  w.u16(s.bids.length);
  w.u16(s.asks.length);
  for (const l of s.bids) { w.u64(l.price); w.u64(l.qty); }
  for (const l of s.asks) { w.u64(l.price); w.u64(l.qty); }
  return w.bytes();
}

export function encodeDelta(d: OrderbookDelta): Uint8Array {
  const w = new Writer(HEADER_BYTES + 18 + d.changes.length * 17);
  header(w, MsgType.OrderbookDelta, 0x00, d.marketIdx);
  w.u64(d.seq);
  w.i64(d.ts);
  w.u16(d.changes.length);
  for (const c of d.changes) { w.u8(c.side); w.u64(c.price); w.u64(c.qty); }
  return w.bytes();
}

export function encodeTrade(t: Trade): Uint8Array {
  const w = new Writer(HEADER_BYTES + 33);
  header(w, MsgType.Trade, 0x00, t.marketIdx);
  w.u64(t.seq);
  w.i64(t.ts);
  w.u64(t.price);
  w.u64(t.qty);
  w.u8(t.takerSide);
  return w.bytes();
}

export function encodeTicker(t: Ticker): Uint8Array {
  const w = new Writer(HEADER_BYTES + 92);
  header(w, MsgType.Ticker, 0x00, t.marketIdx);
  w.u64(t.spot);
  w.u64(t.markPrice);
  w.u32(t.ivBps);
  w.i128(t.delta);
  w.i128(t.gamma);
  w.i128(t.vega);
  w.i128(t.theta);
  w.u64(t.slot);
  return w.bytes();
}

export function encodeOi(o: Oi): Uint8Array {
  const w = new Writer(HEADER_BYTES + 24);
  header(w, MsgType.Oi, 0x00, o.marketIdx);
  w.i64(o.ts);
  w.u64(o.openInterestLong);
  w.u64(o.openInterestShort);
  return w.bytes();
}

export function encodeSubscribe(s: SubscribeMsg): Uint8Array {
  const w = new Writer(HEADER_BYTES + 2 + s.markets.length * 2);
  header(w, MsgType.Subscribe, 0x00, 0);
  w.u8(s.channels.length);
  for (const c of s.channels) w.u8(c);
  w.u8(s.markets.length);
  for (const m of s.markets) w.u16(m);
  return w.bytes();
}

export function encodePing(nonce: bigint): Uint8Array {
  const w = new Writer(HEADER_BYTES + 8);
  header(w, MsgType.Ping, 0x00, 0);
  w.u64(nonce);
  return w.bytes();
}

export function encodePong(nonce: bigint): Uint8Array {
  const w = new Writer(HEADER_BYTES + 8);
  header(w, MsgType.Pong, 0x00, 0);
  w.u64(nonce);
  return w.bytes();
}

export function encodeError(code: number, message: string): Uint8Array {
  // Cap by BYTES, not chars: a char-based slice of a multibyte string can
  // exceed the 255-byte ceiling. A split trailing codepoint is fine here.
  const msg = new TextEncoder().encode(message).subarray(0, 255);
  const w = new Writer(HEADER_BYTES + 2 + msg.length);
  header(w, MsgType.Error, 0x00, 0);
  w.u16(code);
  for (const b of msg) w.u8(b);
  return w.bytes();
}

// ---------------------------------------------------------------------------
// Decoders
// ---------------------------------------------------------------------------

export function decodeSnapshot(buf: Uint8Array): OrderbookSnapshot {
  const r = new WireReader(buf);
  if (r.u8() !== MsgType.OrderbookSnapshot) throw new Error("wire: not a snapshot");
  r.u8();
  const marketIdx = r.u16();
  const seq = r.u64();
  const ts = r.i64();
  const nb = r.u16();
  const na = r.u16();
  if (nb > MAX_LEVELS || na > MAX_LEVELS) throw new RangeError("wire: level count too large");
  const bids: Level[] = new Array(nb);
  const asks: Level[] = new Array(na);
  for (let i = 0; i < nb; i++) bids[i] = { price: r.u64(), qty: r.u64() };
  for (let i = 0; i < na; i++) asks[i] = { price: r.u64(), qty: r.u64() };
  return { marketIdx, seq, ts, bids, asks };
}

export function decodeDelta(buf: Uint8Array): OrderbookDelta {
  const r = new WireReader(buf);
  if (r.u8() !== MsgType.OrderbookDelta) throw new Error("wire: not a delta");
  r.u8();
  const marketIdx = r.u16();
  const seq = r.u64();
  const ts = r.i64();
  const n = r.u16();
  if (n > MAX_LEVELS) throw new RangeError("wire: change count too large");
  const changes: LevelChange[] = new Array(n);
  for (let i = 0; i < n; i++) changes[i] = { side: (r.u8() ? 1 : 0) as Side, price: r.u64(), qty: r.u64() };
  return { marketIdx, seq, ts, changes };
}

export function decodeTrade(buf: Uint8Array): Trade {
  const r = new WireReader(buf);
  if (r.u8() !== MsgType.Trade) throw new Error("wire: not a trade");
  r.u8();
  const marketIdx = r.u16();
  const seq = r.u64();
  const ts = r.i64();
  const price = r.u64();
  const qty = r.u64();
  const takerSide = (r.u8() ? 1 : 0) as Side;
  return { marketIdx, seq, ts, price, qty, takerSide };
}

export function decodeTicker(buf: Uint8Array): Ticker {
  const r = new WireReader(buf);
  if (r.u8() !== MsgType.Ticker) throw new Error("wire: not a ticker");
  r.u8();
  const marketIdx = r.u16();
  const spot = r.u64();
  const markPrice = r.u64();
  const ivBps = r.u32();
  const delta = r.i128();
  const gamma = r.i128();
  const vega = r.i128();
  const theta = r.i128();
  const slot = r.u64();
  return { marketIdx, spot, markPrice, ivBps, delta, gamma, vega, theta, slot };
}

export function decodeOi(buf: Uint8Array): Oi {
  const r = new WireReader(buf);
  if (r.u8() !== MsgType.Oi) throw new Error("wire: not an oi frame");
  r.u8();
  const marketIdx = r.u16();
  const ts = r.i64();
  return { marketIdx, ts, openInterestLong: r.u64(), openInterestShort: r.u64() };
}

export function decodeSubscribe(buf: Uint8Array): SubscribeMsg {
  const r = new WireReader(buf);
  if (r.u8() !== MsgType.Subscribe) throw new Error("wire: not a subscribe");
  r.u8();
  r.u16();
  const nc = r.u8();
  if (nc > 16) throw new RangeError("wire: too many channels");
  const channels: Channel[] = new Array(nc);
  for (let i = 0; i < nc; i++) channels[i] = r.u8() as Channel;
  const nm = r.u8();
  const markets: number[] = new Array(nm);
  for (let i = 0; i < nm; i++) markets[i] = r.u16();
  return { channels, markets };
}

export function decodePingPong(buf: Uint8Array): bigint {
  const r = new WireReader(buf);
  r.u8(); r.u8(); r.u16();
  return r.u64();
}
