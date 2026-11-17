#![allow(dead_code)]
//! Blocking Rithmic R|Protocol client (websocket + hand-rolled protobuf, no async runtime).
//!
//! Wire format (per the kit's samples): one websocket *binary* frame == one serialized
//! protobuf message, no length prefix. Every message carries `template_id` (field 154467).
//! Each "plant" is its own websocket + login; this client keeps one worker thread for the
//! TICKER_PLANT (front month, last trade, BBO) and one for the HISTORY_PLANT (bar replays,
//! live time bars). Requests are correlated with responses through the echoed `user_msg`.
//!
//! No reconnect: on any failure the client emits `Error`, shuts both plants down and emits
//! one final `Closed`.

use crate::pb;
use std::collections::{HashMap, VecDeque};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

// ------------------------------------------------------------------ public types

#[derive(Clone)]
pub struct RithmicConfig {
    pub url: String,
    pub system: String,
    pub user: String,
    pub password: String,
    pub app_name: String,
    pub app_version: String,
}

impl std::fmt::Debug for RithmicConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The password is deliberately never printed.
        f.debug_struct("RithmicConfig")
            .field("url", &self.url)
            .field("system", &self.system)
            .field("user", &self.user)
            .field("password", &"<redacted>")
            .field("app_name", &self.app_name)
            .field("app_version", &self.app_version)
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct RBar {
    /// Unix seconds, bar open.
    pub t: i64,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub volume: f64,
    /// Volume traded at the bid (sell-aggressor).
    pub bid_volume: f64,
    /// Volume traded at the ask (buy-aggressor).
    pub ask_volume: f64,
    pub trades: u64,
}

#[derive(Clone, Debug)]
pub struct RTrade {
    /// Unix nanoseconds.
    pub t_ns: i64,
    pub price: f64,
    pub size: f64,
    pub buy_aggressor: Option<bool>,
}

/// One row of a symbol search.
#[derive(Clone, Debug, Default)]
pub struct RSymbol {
    pub symbol: String,
    pub exchange: String,
    pub name: String,
    pub product: String,
    pub kind: String,
    pub expiry: String,
}

#[derive(Clone, Debug)]
pub enum RithmicEvent {
    /// Human-readable progress.
    Status(String),
    /// From RequestRithmicSystemInfo (template 16), no login needed.
    Systems(Vec<String>),
    LoggedIn { plant: &'static str, fcm_id: String, ib_id: String, heartbeat_secs: f64 },
    FrontMonth { root: String, exchange: String, symbol: String },
    /// Answer to a symbol search (template 110): every instrument the server matched.
    Symbols { text: String, rows: Vec<RSymbol> },
    /// Complete replay, sorted ascending.
    TimeBars { req: u64, symbol: String, exchange: String, period_secs: i64, bars: Vec<RBar> },
    /// From a tick-bar replay with 1-tick bars, sorted ascending.
    Ticks { req: u64, symbol: String, exchange: String, trades: Vec<RTrade> },
    /// Live last_trade (template 150). Snapshot (database) trades are not forwarded.
    Trade { symbol: String, exchange: String, trade: RTrade },
    /// Live best_bid_offer (template 151); both sides merged from partial updates.
    Bbo { symbol: String, exchange: String, bid: f64, bid_size: f64, ask: f64, ask_size: f64 },
    /// Order book update (template 156). `update_type`: 1 clear, 2 no book, 3 snapshot image,
    /// 4-7 begin / middle / end / solo of an incremental update. Each (price, size) sets that
    /// level; size 0 removes it.
    Book { symbol: String, exchange: String, update_type: i32, bids: Vec<(f64, f64)>, asks: Vec<(f64, f64)> },
    /// Live time bar updates (template 250).
    LiveBar { symbol: String, exchange: String, period_secs: i64, bar: RBar },
    /// Login rejected (with the server's rp_code text), socket errors, request failures.
    Error(String),
    Closed,
}

// ------------------------------------------------------------------ protocol constants

/// `template_version` sent in the login request (latest entry in the kit's proto/change_log,
/// and what the 0.90.0.0 samples send).
pub const TEMPLATE_VERSION: &str = "5.55";

/// The time-bar `marker` field (119100) carries the bar time. It is treated as the bar's
/// *closing* time (the convention used by other R|Protocol clients, which expose it as the
/// bar end); `RBar::t` is therefore `marker - period`. Flip this if a live check with real
/// credentials shows bars shifted by exactly one period (see the probe's live-bar lag line).
pub const TIME_BAR_MARKER_IS_CLOSE: bool = true;

/// Tick replays stop accumulating at about this many trades.
pub const MAX_TICKS: usize = 200_000;

/// A replay page with a "round" row count this large may have been truncated by the server
/// (Reference Guide section 4), so the client asks for the remainder.
const PAGE_ROUND: usize = 1_000;
const MAX_PAGES: u32 = 60;

const INFRA_TICKER: i32 = 1;
const INFRA_HISTORY: i32 = 3;

mod f {
    pub const TEMPLATE_ID: u32 = 154467;
    pub const TEMPLATE_VERSION: u32 = 153634;
    pub const USER_MSG: u32 = 132760;
    pub const RQ_HANDLER_RP_CODE: u32 = 132764;
    pub const RP_CODE: u32 = 132766;
    pub const USER: u32 = 131003;
    pub const PASSWORD: u32 = 130004;
    pub const APP_NAME: u32 = 130002;
    pub const APP_VERSION: u32 = 131803;
    pub const SYSTEM_NAME: u32 = 153628;
    pub const INFRA_TYPE: u32 = 153621;
    pub const FCM_ID: u32 = 154013;
    pub const IB_ID: u32 = 154014;
    pub const HEARTBEAT_INTERVAL: u32 = 153633;
    pub const SYMBOL: u32 = 110100;
    pub const EXCHANGE: u32 = 110101;
    pub const SEARCH_TEXT: u32 = 120008;
    pub const SEARCH_PATTERN: u32 = 155008;
    pub const SYMBOL_NAME: u32 = 100003;
    pub const PRODUCT_CODE: u32 = 100749;
    pub const INSTRUMENT_TYPE: u32 = 110116;
    pub const EXPIRATION_DATE: u32 = 100067;
    pub const NEED_UPDATES: u32 = 154352;
    pub const TRADING_SYMBOL: u32 = 157095;
    pub const TRADING_EXCHANGE: u32 = 157096;
    pub const REQUEST: u32 = 100000;
    pub const UPDATE_BITS: u32 = 154211;
    pub const BAR_TYPE: u32 = 119200;
    pub const BAR_SUB_TYPE: u32 = 119208;
    pub const BAR_TYPE_SPECIFIER: u32 = 148162;
    /// int32 `bar_type_period` in requests, string `period` in responses/updates.
    pub const BAR_PERIOD: u32 = 119112;
    pub const START_INDEX: u32 = 153002;
    pub const FINISH_INDEX: u32 = 153003;
    pub const DIRECTION: u32 = 149253;
    pub const TIME_ORDER: u32 = 149307;
    // time bars
    pub const TB_MARKER: u32 = 119100;
    pub const TB_NUM_TRADES: u32 = 119109;
    pub const TB_VOLUME: u32 = 119110;
    pub const TB_BID_VOLUME: u32 = 119117;
    pub const TB_ASK_VOLUME: u32 = 119118;
    // tick bars
    pub const KB_NUM_TRADES: u32 = 119204;
    pub const KB_VOLUME: u32 = 119205;
    pub const KB_BID_VOLUME: u32 = 119213;
    pub const KB_ASK_VOLUME: u32 = 119214;
    pub const KB_SSBOE: u32 = 119202;
    pub const KB_USECS: u32 = 119203;
    // prices
    pub const OPEN_PRICE: u32 = 100019;
    pub const CLOSE_PRICE: u32 = 100021;
    pub const HIGH_PRICE: u32 = 100012;
    pub const LOW_PRICE: u32 = 100013;
    // last trade / bbo
    pub const PRESENCE_BITS: u32 = 149138;
    pub const IS_SNAPSHOT: u32 = 110121;
    pub const TRADE_PRICE: u32 = 100006;
    pub const TRADE_SIZE: u32 = 100178;
    pub const TRADE_SIZE_64: u32 = 159008;
    pub const AGGRESSOR: u32 = 112003;
    pub const SSBOE: u32 = 150100;
    pub const USECS: u32 = 150101;
    pub const SOURCE_SSBOE: u32 = 150400;
    pub const SOURCE_USECS: u32 = 150401;
    pub const BID_PRICE: u32 = 100022;
    pub const BID_SIZE: u32 = 100030;
    pub const BID_SIZE_64: u32 = 159000;
    pub const ASK_PRICE: u32 = 100025;
    pub const ASK_SIZE: u32 = 100031;
    pub const ASK_SIZE_64: u32 = 159002;
}

// ------------------------------------------------------------------ pure helpers (unit-tested)

/// Maps a bar period in seconds to (RequestTimeBarReplay.BarType, bar_type_period).
/// SECOND_BAR=1, MINUTE_BAR=2, DAILY_BAR=3, WEEKLY_BAR=4.
pub fn bar_type_for(period_secs: i64) -> (i32, i32) {
    let p = period_secs.max(1);
    if p % 604_800 == 0 {
        (4, (p / 604_800) as i32)
    } else if p % 86_400 == 0 {
        (3, (p / 86_400) as i32)
    } else if p % 60 == 0 {
        (2, (p / 60) as i32)
    } else {
        (1, p as i32)
    }
}

/// Inverse of [`bar_type_for`] for the (type, period string) found in time-bar messages.
fn period_secs_of(bar_type: i32, period: &str) -> i64 {
    let n = period.trim().parse::<i64>().unwrap_or(1).max(1);
    n * match bar_type {
        1 => 1,
        2 => 60,
        3 => 86_400,
        4 => 604_800,
        _ => 60,
    }
}

/// Period of a live time bar (template 250). The server does not echo the request's units
/// reliably: on Rithmic Test a 1-minute subscription came back with a period that the plain
/// (type, period) reading turns into an hour. So among the plausible readings — n of the
/// bar type's unit, n seconds, n minutes — the one this client actually subscribed to wins.
fn live_period_secs(bar_type: i32, period: &str, subscribed: &[i64]) -> i64 {
    let plain = period_secs_of(bar_type, period);
    let n = period.trim().parse::<i64>().unwrap_or(1).max(1);
    for cand in [plain, n, n * 60] {
        if subscribed.contains(&cand) {
            return cand;
        }
    }
    match subscribed {
        [only] => *only,
        _ => plain,
    }
}

/// Normalizes a time-bar marker to unix seconds. The marker is unix seconds on the systems
/// this was written against, but magnitudes that can only be minutes or days since the
/// epoch are converted too, so the client is robust to either unit.
fn marker_to_unix_secs(marker: i64) -> i64 {
    if marker <= 0 {
        marker
    } else if marker < 1_000_000 {
        marker * 86_400 // days since epoch (1e6 days ~ year 4707)
    } else if marker < 100_000_000 {
        marker * 60 // minutes since epoch (1e8 secs = 1973, 1e8 minutes = 2160)
    } else {
        marker
    }
}

/// End of a multi-message response: `rp_code` present and no `rq_handler_rp_code`.
fn is_final(m: &pb::Msg) -> bool {
    m.has(f::RP_CODE) && !m.has(f::RQ_HANDLER_RP_CODE)
}

fn rp_ok(m: &pb::Msg) -> bool {
    m.strings(f::RP_CODE).first().map(|s| s == "0").unwrap_or(false)
}

/// "13 permission denied"-style text from the rp_code array (code, then error text).
fn rp_text(m: &pb::Msg) -> String {
    let v = m.strings(f::RP_CODE);
    if v.is_empty() {
        "no rp_code in response".to_string()
    } else {
        format!("rp_code {}", v.join(" "))
    }
}

fn time_bar_from(m: &pb::Msg, period_secs: i64) -> Option<RBar> {
    let marker = marker_to_unix_secs(m.i64(f::TB_MARKER)?);
    let t = if TIME_BAR_MARKER_IS_CLOSE { marker - period_secs } else { marker };
    let c = m.f64(f::CLOSE_PRICE)?;
    Some(RBar {
        t,
        o: m.f64(f::OPEN_PRICE).unwrap_or(c),
        h: m.f64(f::HIGH_PRICE).unwrap_or(c),
        l: m.f64(f::LOW_PRICE).unwrap_or(c),
        c,
        volume: m.u64(f::TB_VOLUME).unwrap_or(0) as f64,
        bid_volume: m.u64(f::TB_BID_VOLUME).unwrap_or(0) as f64,
        ask_volume: m.u64(f::TB_ASK_VOLUME).unwrap_or(0) as f64,
        trades: m.u64(f::TB_NUM_TRADES).unwrap_or(0),
    })
}

/// A 1-tick tick bar is a single trade: price = close, size = volume, and the aggressor is
/// whichever of bid_volume (sell) / ask_volume (buy) is non-zero.
fn tick_from(m: &pb::Msg) -> Option<RTrade> {
    let ssboe = *m.i64_all(f::KB_SSBOE).last()?;
    let usecs = m.i64_all(f::KB_USECS).last().copied().unwrap_or(0);
    let price = m.f64(f::CLOSE_PRICE)?;
    let bid = m.u64(f::KB_BID_VOLUME).unwrap_or(0);
    let ask = m.u64(f::KB_ASK_VOLUME).unwrap_or(0);
    let buy_aggressor = match (bid > 0, ask > 0) {
        (false, true) => Some(true),
        (true, false) => Some(false),
        _ => None,
    };
    Some(RTrade {
        t_ns: ssboe * 1_000_000_000 + usecs * 1_000,
        price,
        size: m.u64(f::KB_VOLUME).unwrap_or(bid + ask) as f64,
        buy_aggressor,
    })
}

fn last_trade_from(m: &pb::Msg) -> Option<RTrade> {
    // presence bit 1 = LAST_TRADE; other LastTrade messages only carry volume/vwap/net change.
    if m.u32(f::PRESENCE_BITS).unwrap_or(0) & 1 == 0 {
        return None;
    }
    let price = m.f64(f::TRADE_PRICE)?;
    let size = m.u64(f::TRADE_SIZE_64).or_else(|| m.i64(f::TRADE_SIZE).map(|v| v.max(0) as u64)).unwrap_or(0);
    let (ssboe, usecs) = match m.i64(f::SSBOE) {
        Some(s) => (s, m.i64(f::USECS).unwrap_or(0)),
        None => (m.i64(f::SOURCE_SSBOE).unwrap_or(0), m.i64(f::SOURCE_USECS).unwrap_or(0)),
    };
    Some(RTrade {
        t_ns: ssboe * 1_000_000_000 + usecs * 1_000,
        price,
        size: size as f64,
        buy_aggressor: match m.i32(f::AGGRESSOR) {
            Some(1) => Some(true),
            Some(2) => Some(false),
            _ => None,
        },
    })
}

// ------------------------------------------------------------------ message builders

fn base(template_id: i32, user_msg: &str) -> pb::Writer {
    let mut w = pb::Writer::new();
    w.int32(f::TEMPLATE_ID, template_id);
    if !user_msg.is_empty() {
        w.string(f::USER_MSG, user_msg);
    }
    w
}

fn msg_system_info() -> Vec<u8> {
    base(16, "systems").finish()
}

fn msg_login(cfg: &RithmicConfig, infra: i32) -> Vec<u8> {
    let mut w = base(10, "login");
    w.string(f::TEMPLATE_VERSION, TEMPLATE_VERSION)
        .string(f::USER, &cfg.user)
        .string(f::PASSWORD, &cfg.password)
        .string(f::APP_NAME, &cfg.app_name)
        .string(f::APP_VERSION, &cfg.app_version)
        .string(f::SYSTEM_NAME, &cfg.system)
        .int32(f::INFRA_TYPE, infra);
    w.finish()
}

fn msg_heartbeat() -> Vec<u8> {
    base(18, "").finish()
}

fn msg_logout() -> Vec<u8> {
    base(12, "logout").finish()
}

fn msg_front_month(key: &str, root: &str, exchange: &str) -> Vec<u8> {
    let mut w = base(113, key);
    w.string(f::SYMBOL, root).string(f::EXCHANGE, exchange).bool(f::NEED_UPDATES, false);
    w.finish()
}

/// RequestSearchSymbols (109); pattern CONTAINS = 2. An empty exchange searches all of them.
fn msg_search(key: &str, text: &str, exchange: &str) -> Vec<u8> {
    let mut w = base(109, key);
    w.string(f::SEARCH_TEXT, text);
    if !exchange.is_empty() {
        w.string(f::EXCHANGE, exchange);
    }
    w.int32(f::SEARCH_PATTERN, 2);
    w.finish()
}

/// update_bits: LAST_TRADE (1) | BBO (2). request: SUBSCRIBE=1 / UNSUBSCRIBE=2.
fn msg_market_data(key: &str, symbol: &str, exchange: &str, subscribe: bool) -> Vec<u8> {
    let mut w = base(100, key);
    w.string(f::SYMBOL, symbol)
        .string(f::EXCHANGE, exchange)
        .int32(f::REQUEST, if subscribe { 1 } else { 2 })
        .uint32(f::UPDATE_BITS, 1 | 2 | 4);
    w.finish()
}

fn msg_time_bar_update(key: &str, symbol: &str, exchange: &str, period_secs: i64, subscribe: bool) -> Vec<u8> {
    let (bar_type, period) = bar_type_for(period_secs);
    let mut w = base(200, key);
    w.string(f::SYMBOL, symbol)
        .string(f::EXCHANGE, exchange)
        .int32(f::REQUEST, if subscribe { 1 } else { 2 })
        .int32(f::BAR_TYPE, bar_type)
        .int32(f::BAR_PERIOD, period);
    w.finish()
}

fn clamp_i32(v: i64) -> i32 {
    v.clamp(0, i32::MAX as i64) as i32
}

/// direction FIRST(1) + time_order FORWARDS(1): oldest bars first, starting at `from`.
fn msg_time_bar_replay(key: &str, symbol: &str, exchange: &str, period_secs: i64, from: i64, to: i64) -> Vec<u8> {
    let (bar_type, period) = bar_type_for(period_secs);
    let mut w = base(202, key);
    w.string(f::SYMBOL, symbol)
        .string(f::EXCHANGE, exchange)
        .int32(f::BAR_TYPE, bar_type)
        .int32(f::BAR_PERIOD, period)
        .int32(f::START_INDEX, clamp_i32(from))
        .int32(f::FINISH_INDEX, clamp_i32(to))
        .int32(f::DIRECTION, 1)
        .int32(f::TIME_ORDER, 1);
    w.finish()
}

/// TICK_BAR(1), REGULAR(1), specifier "1" => one bar per trade.
fn msg_tick_bar_replay(key: &str, symbol: &str, exchange: &str, from: i64, to: i64) -> Vec<u8> {
    let mut w = base(206, key);
    w.string(f::SYMBOL, symbol)
        .string(f::EXCHANGE, exchange)
        .int32(f::BAR_TYPE, 1)
        .int32(f::BAR_SUB_TYPE, 1)
        .string(f::BAR_TYPE_SPECIFIER, "1")
        .int32(f::START_INDEX, clamp_i32(from))
        .int32(f::FINISH_INDEX, clamp_i32(to))
        .int32(f::DIRECTION, 1)
        .int32(f::TIME_ORDER, 1);
    w.finish()
}

// ------------------------------------------------------------------ websocket plumbing

pub(crate) type Ws = WebSocket<MaybeTlsStream<TcpStream>>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(25);
const POLL: Duration = Duration::from_millis(100);

fn tcp_of(ws: &Ws) -> Option<&TcpStream> {
    match ws.get_ref() {
        MaybeTlsStream::Plain(s) => Some(s),
        MaybeTlsStream::NativeTls(s) => Some(s.get_ref()),
        _ => None,
    }
}

pub(crate) fn set_read_timeout(ws: &Ws, d: Duration) {
    if let Some(s) = tcp_of(ws) {
        let _ = s.set_read_timeout(Some(d));
    }
}

pub(crate) fn open_ws(url: &str) -> Result<Ws, String> {
    let uri: tungstenite::http::Uri = url.trim().parse().map_err(|e| format!("invalid url {url}: {e}"))?;
    let tls = match uri.scheme_str() {
        Some("wss") => true,
        Some("ws") => false,
        other => return Err(format!("unsupported url scheme {:?} (expected ws:// or wss://)", other.unwrap_or(""))),
    };
    let host = uri.host().ok_or_else(|| format!("no host in url {url}"))?.to_string();
    let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
    let addrs = (host.as_str(), port).to_socket_addrs().map_err(|e| format!("cannot resolve {host}: {e}"))?;
    let mut last_err = format!("no addresses for {host}");
    let mut tcp = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(s) => {
                tcp = Some(s);
                break;
            }
            Err(e) => last_err = format!("connect to {addr} failed: {e}"),
        }
    }
    let tcp = tcp.ok_or(last_err)?;
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(HANDSHAKE_TIMEOUT));
    let _ = tcp.set_write_timeout(Some(HANDSHAKE_TIMEOUT));
    // TLS (OS trust store via native-tls) + websocket upgrade.
    let (ws, _response) =
        tungstenite::client_tls(url.trim(), tcp).map_err(|e| format!("websocket handshake with {host} failed: {e}"))?;
    Ok(ws)
}

pub(crate) fn is_timeout(e: &tungstenite::Error) -> bool {
    matches!(e, tungstenite::Error::Io(io)
        if matches!(io.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut))
}

enum Incoming {
    Msg(pb::Msg),
    Idle,
    Closed(String),
}

fn read_one(ws: &mut Ws) -> Incoming {
    match ws.read() {
        Ok(Message::Binary(b)) => match pb::Msg::decode(&b) {
            Ok(m) => Incoming::Msg(m),
            Err(_) => Incoming::Idle, // undecodable frame: skip it
        },
        Ok(Message::Close(frame)) => Incoming::Closed(match frame {
            Some(cf) if !cf.reason.is_empty() => format!("server closed the connection: {}", cf.reason),
            _ => "server closed the connection".to_string(),
        }),
        Ok(_) => Incoming::Idle, // ping/pong/text
        Err(e) if is_timeout(&e) => Incoming::Idle,
        Err(tungstenite::Error::ConnectionClosed) | Err(tungstenite::Error::AlreadyClosed) => {
            Incoming::Closed("connection closed".to_string())
        }
        Err(e) => Incoming::Closed(format!("socket error: {e}")),
    }
}

// ------------------------------------------------------------------ worker

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Plant {
    Ticker,
    History,
}

impl Plant {
    fn name(self) -> &'static str {
        match self {
            Plant::Ticker => "ticker",
            Plant::History => "history",
        }
    }
    fn infra(self) -> i32 {
        match self {
            Plant::Ticker => INFRA_TICKER,
            Plant::History => INFRA_HISTORY,
        }
    }
}

enum Cmd {
    FrontMonth { root: String, exchange: String },
    Search { text: String, exchange: String },
    TimeBars { req: u64, symbol: String, exchange: String, period_secs: i64, from: i64, to: i64 },
    Ticks { req: u64, symbol: String, exchange: String, from: i64, to: i64 },
    MarketData { symbol: String, exchange: String, subscribe: bool },
    BarUpdates { symbol: String, exchange: String, period_secs: i64, subscribe: bool },
    Disconnect,
}

enum Pending {
    FrontMonth { root: String, exchange: String },
    Search { text: String, rows: Vec<RSymbol> },
    Bars {
        req: u64,
        symbol: String,
        exchange: String,
        period_secs: i64,
        to: i64,
        bars: Vec<RBar>,
        page_rows: usize,
        pages: u32,
        last_max_t: i64,
    },
    Ticks {
        req: u64,
        symbol: String,
        exchange: String,
        to: i64,
        trades: Vec<RTrade>,
        page_rows: usize,
        pages: u32,
        last_max_sec: i64,
    },
    /// Subscribe/unsubscribe acknowledgements: only reported when they fail.
    Ack { what: String },
}

struct Shared {
    stop: AtomicBool,
    live: AtomicUsize,
}

struct Worker {
    plant: Plant,
    ws: Ws,
    ev: Sender<RithmicEvent>,
    pending: HashMap<String, Pending>,
    /// (symbol, exchange) -> [bid, bid_size, ask, ask_size]
    bbo: HashMap<(String, String), [f64; 4]>,
    /// (symbol, exchange) -> bar periods (seconds) with live updates switched on.
    bar_subs: HashMap<(String, String), Vec<i64>>,
    seq: u64,
    last_send: Instant,
}

fn sort_dedup_bars(bars: &mut Vec<RBar>) {
    bars.sort_by_key(|b| b.t);
    // Keep the last received bar for a duplicated timestamp (overlapping pages).
    bars.reverse();
    bars.dedup_by_key(|b| b.t);
    bars.reverse();
}

impl Worker {
    fn emit(&self, e: RithmicEvent) {
        let _ = self.ev.send(e);
    }

    fn send(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.last_send = Instant::now();
        self.ws.send(Message::Binary(bytes.into())).map_err(|e| format!("send failed: {e}"))
    }

    fn key(&mut self, prefix: &str) -> String {
        self.seq += 1;
        format!("{prefix}{}", self.seq)
    }

    /// The pending-request key a response belongs to: the echoed user_msg, or (if the
    /// server did not echo it) the only pending request of the matching kind.
    fn pending_key(&self, m: &pb::Msg, kind: fn(&Pending) -> bool) -> Option<String> {
        if let Some(k) = m.strings(f::USER_MSG).into_iter().find(|k| self.pending.contains_key(k)) {
            return Some(k);
        }
        let mut it = self.pending.iter().filter(|(_, p)| kind(p));
        match (it.next(), it.next()) {
            (Some((k, _)), None) => Some(k.clone()),
            _ => None,
        }
    }

    fn handle_cmd(&mut self, cmd: Cmd) -> Result<(), String> {
        match cmd {
            Cmd::FrontMonth { root, exchange } => {
                let key = self.key("fm");
                let bytes = msg_front_month(&key, &root, &exchange);
                self.pending.insert(key, Pending::FrontMonth { root, exchange });
                self.send(bytes)
            }
            Cmd::Search { text, exchange } => {
                let key = self.key("ss");
                let bytes = msg_search(&key, &text, &exchange);
                self.pending.insert(key, Pending::Search { text, rows: Vec::new() });
                self.send(bytes)
            }
            Cmd::TimeBars { req, symbol, exchange, period_secs, from, to } => {
                let key = self.key("tb");
                let period_secs = period_secs.max(1);
                let bytes = msg_time_bar_replay(&key, &symbol, &exchange, period_secs, from, to);
                self.pending.insert(
                    key,
                    Pending::Bars {
                        req,
                        symbol,
                        exchange,
                        period_secs,
                        to,
                        bars: Vec::new(),
                        page_rows: 0,
                        pages: 1,
                        last_max_t: i64::MIN,
                    },
                );
                self.send(bytes)
            }
            Cmd::Ticks { req, symbol, exchange, from, to } => {
                let key = self.key("tk");
                let bytes = msg_tick_bar_replay(&key, &symbol, &exchange, from, to);
                self.pending.insert(
                    key,
                    Pending::Ticks {
                        req,
                        symbol,
                        exchange,
                        to,
                        trades: Vec::new(),
                        page_rows: 0,
                        pages: 1,
                        last_max_sec: i64::MIN,
                    },
                );
                self.send(bytes)
            }
            Cmd::MarketData { symbol, exchange, subscribe } => {
                let key = self.key("md");
                let what = format!("{} {symbol}@{exchange}", if subscribe { "subscribe" } else { "unsubscribe" });
                if !subscribe {
                    self.bbo.remove(&(symbol.clone(), exchange.clone()));
                }
                let bytes = msg_market_data(&key, &symbol, &exchange, subscribe);
                self.pending.insert(key, Pending::Ack { what });
                self.send(bytes)
            }
            Cmd::BarUpdates { symbol, exchange, period_secs, subscribe } => {
                let key = self.key("bu");
                let what = format!(
                    "{} {period_secs}s bars {symbol}@{exchange}",
                    if subscribe { "subscribe" } else { "unsubscribe" }
                );
                let subs = self.bar_subs.entry((symbol.clone(), exchange.clone())).or_default();
                subs.retain(|p| *p != period_secs);
                if subscribe {
                    subs.push(period_secs);
                }
                let bytes = msg_time_bar_update(&key, &symbol, &exchange, period_secs, subscribe);
                self.pending.insert(key, Pending::Ack { what });
                self.send(bytes)
            }
            Cmd::Disconnect => Ok(()),
        }
    }

    /// Returns Err when the connection must be torn down.
    fn handle_msg(&mut self, m: pb::Msg) -> Result<(), String> {
        let symbol = || m.string(f::SYMBOL);
        let exchange = || m.string(f::EXCHANGE);
        match m.i32(f::TEMPLATE_ID).unwrap_or(0) {
            13 | 19 => {} // logout / heartbeat responses
            75 => self.emit(RithmicEvent::Error(format!("{} plant rejected a request: {}", self.plant.name(), rp_text(&m)))),
            77 => return Err(format!("forced logout from the {} plant", self.plant.name())),
            101 | 201 | 205 => {
                if let Some(k) = self.pending_key(&m, |p| matches!(p, Pending::Ack { .. })) {
                    if let Some(Pending::Ack { what }) = self.pending.remove(&k) {
                        if !rp_ok(&m) {
                            self.emit(RithmicEvent::Error(format!("{what} failed: {}", rp_text(&m))));
                        }
                    }
                } else if !rp_ok(&m) {
                    self.emit(RithmicEvent::Error(format!("market data request failed: {}", rp_text(&m))));
                }
            }
            110 => {
                let Some(k) = self.pending_key(&m, |p| matches!(p, Pending::Search { .. })) else { return Ok(()) };
                if !is_final(&m) {
                    if let Some(Pending::Search { rows, .. }) = self.pending.get_mut(&k) {
                        rows.push(RSymbol {
                            symbol: m.string(f::SYMBOL),
                            exchange: m.string(f::EXCHANGE),
                            name: m.string(f::SYMBOL_NAME),
                            product: m.string(f::PRODUCT_CODE),
                            kind: m.string(f::INSTRUMENT_TYPE),
                            expiry: m.string(f::EXPIRATION_DATE),
                        });
                    }
                    return Ok(());
                }
                if let Some(Pending::Search { text, rows }) = self.pending.remove(&k) {
                    if !rp_ok(&m) && rows.is_empty() {
                        self.emit(RithmicEvent::Error(format!("symbol search for {text} failed: {}", rp_text(&m))));
                    }
                    self.emit(RithmicEvent::Symbols { text, rows });
                }
            }
            114 => {
                let Some(k) = self.pending_key(&m, |p| matches!(p, Pending::FrontMonth { .. })) else { return Ok(()) };
                let Some(Pending::FrontMonth { root, exchange: rq_exchange }) = self.pending.remove(&k) else {
                    return Ok(());
                };
                let trading_symbol = m.string(f::TRADING_SYMBOL);
                if rp_ok(&m) && !trading_symbol.is_empty() {
                    let ex = Some(m.string(f::TRADING_EXCHANGE)).filter(|s| !s.is_empty()).unwrap_or(rq_exchange);
                    self.emit(RithmicEvent::FrontMonth { root, exchange: ex, symbol: trading_symbol });
                } else {
                    self.emit(RithmicEvent::Error(format!(
                        "front month lookup for {root}@{rq_exchange} failed: {}",
                        rp_text(&m)
                    )));
                }
            }
            150 => {
                if m.bool(f::IS_SNAPSHOT).unwrap_or(false) {
                    return Ok(()); // last trade from the database, not a new print
                }
                if let Some(trade) = last_trade_from(&m) {
                    self.emit(RithmicEvent::Trade { symbol: symbol(), exchange: exchange(), trade });
                }
            }
            151 => {
                let bits = m.u32(f::PRESENCE_BITS).unwrap_or(3);
                let (s, e) = (symbol(), exchange());
                let st = self.bbo.entry((s.clone(), e.clone())).or_insert([f64::NAN, 0.0, f64::NAN, 0.0]);
                let mut changed = false;
                if bits & 1 != 0 {
                    if let Some(p) = m.f64(f::BID_PRICE) {
                        st[0] = p;
                        st[1] = m.u64(f::BID_SIZE_64).or_else(|| m.i64(f::BID_SIZE).map(|v| v.max(0) as u64)).unwrap_or(0) as f64;
                        changed = true;
                    }
                }
                if bits & 2 != 0 {
                    if let Some(p) = m.f64(f::ASK_PRICE) {
                        st[2] = p;
                        st[3] = m.u64(f::ASK_SIZE_64).or_else(|| m.i64(f::ASK_SIZE).map(|v| v.max(0) as u64)).unwrap_or(0) as f64;
                        changed = true;
                    }
                }
                if changed {
                    let st = *st;
                    self.emit(RithmicEvent::Bbo { symbol: s, exchange: e, bid: st[0], bid_size: st[1], ask: st[2], ask_size: st[3] });
                }
            }
            156 => {
                // field numbers from order_book.proto (64-bit sizes first, the deprecated 32-bit ones as a fall-back)
                let side = |price: u32, size64: u32, size32: u32| -> Vec<(f64, f64)> {
                    let prices = m.f64_all(price);
                    let mut sizes: Vec<f64> = m.u64_all(size64).into_iter().map(|v| v as f64).collect();
                    if sizes.len() != prices.len() {
                        sizes = m.i64_all(size32).into_iter().map(|v| v.max(0) as f64).collect();
                    }
                    prices.into_iter().zip(sizes).collect()
                };
                let (bids, asks) = (side(154282, 159004, 154283), side(154284, 159006, 154285));
                self.emit(RithmicEvent::Book { symbol: symbol(), exchange: exchange(), update_type: m.i32(157608).unwrap_or(7), bids, asks });
            }
            250 => {
                let subscribed = self.bar_subs.get(&(symbol(), exchange())).cloned().unwrap_or_default();
                let period_secs = live_period_secs(m.i32(f::BAR_TYPE).unwrap_or(2), &m.string(f::BAR_PERIOD), &subscribed);
                if let Some(bar) = time_bar_from(&m, period_secs) {
                    self.emit(RithmicEvent::LiveBar { symbol: symbol(), exchange: exchange(), period_secs, bar });
                }
            }
            203 => return self.on_time_bar_replay(&m),
            207 => return self.on_tick_bar_replay(&m),
            _ => {}
        }
        Ok(())
    }

    fn on_time_bar_replay(&mut self, m: &pb::Msg) -> Result<(), String> {
        let Some(k) = self.pending_key(m, |p| matches!(p, Pending::Bars { .. })) else { return Ok(()) };
        let done = is_final(m);
        let mut next: Option<Vec<u8>> = None;
        {
            let Some(Pending::Bars { symbol, exchange, period_secs, to, bars, page_rows, pages, last_max_t, .. }) =
                self.pending.get_mut(&k)
            else {
                return Ok(());
            };
            if !done {
                if let Some(bar) = time_bar_from(m, *period_secs) {
                    bars.push(bar);
                    *page_rows += 1;
                }
                return Ok(());
            }
            // End of this page. A full "round" page may have been truncated by the server:
            // continue from the last bar received (overlap is de-duplicated).
            let max_t = bars.iter().map(|b| b.t).max().unwrap_or(i64::MIN);
            let truncated = rp_ok(m) && *page_rows >= PAGE_ROUND && *page_rows % PAGE_ROUND == 0;
            if truncated && *pages < MAX_PAGES && max_t > *last_max_t && max_t + *period_secs < *to {
                *last_max_t = max_t;
                *pages += 1;
                *page_rows = 0;
                next = Some(msg_time_bar_replay(&k, symbol, exchange, *period_secs, max_t + 1, *to));
            }
        }
        if let Some(bytes) = next {
            return self.send(bytes);
        }
        if let Some(Pending::Bars { req, symbol, exchange, period_secs, mut bars, .. }) = self.pending.remove(&k) {
            if !rp_ok(m) && bars.is_empty() {
                self.emit(RithmicEvent::Error(format!(
                    "time bar replay for {symbol}@{exchange} failed: {}",
                    rp_text(m)
                )));
            }
            sort_dedup_bars(&mut bars);
            self.emit(RithmicEvent::TimeBars { req, symbol, exchange, period_secs, bars });
        }
        Ok(())
    }

    fn on_tick_bar_replay(&mut self, m: &pb::Msg) -> Result<(), String> {
        let Some(k) = self.pending_key(m, |p| matches!(p, Pending::Ticks { .. })) else { return Ok(()) };
        let done = is_final(m);
        let mut next: Option<Vec<u8>> = None;
        {
            let Some(Pending::Ticks { symbol, exchange, to, trades, page_rows, pages, last_max_sec, .. }) =
                self.pending.get_mut(&k)
            else {
                return Ok(());
            };
            if !done {
                if let Some(t) = tick_from(m) {
                    trades.push(t);
                    // the replay runs oldest first: past the cap the oldest go, so the tape
                    // stays whole up to the first live trade
                    if trades.len() > MAX_TICKS + MAX_TICKS / 10 {
                        trades.drain(..MAX_TICKS / 10);
                    }
                }
                *page_rows += 1;
                return Ok(());
            }
            let max_sec = trades.iter().map(|t| t.t_ns.div_euclid(1_000_000_000)).max().unwrap_or(i64::MIN);
            let truncated = rp_ok(m) && *page_rows >= PAGE_ROUND && *page_rows % PAGE_ROUND == 0;
            if truncated && *pages < MAX_PAGES && max_sec > *last_max_sec && max_sec < *to {
                // Re-request from the last (possibly partial) second and drop what we had of it,
                // so that second is neither duplicated nor cut short.
                trades.retain(|t| t.t_ns.div_euclid(1_000_000_000) < max_sec);
                *last_max_sec = max_sec;
                *pages += 1;
                *page_rows = 0;
                next = Some(msg_tick_bar_replay(&k, symbol, exchange, max_sec, *to));
            }
        }
        if let Some(bytes) = next {
            return self.send(bytes);
        }
        if let Some(Pending::Ticks { req, symbol, exchange, mut trades, .. }) = self.pending.remove(&k) {
            if !rp_ok(m) && trades.is_empty() {
                self.emit(RithmicEvent::Error(format!(
                    "tick replay for {symbol}@{exchange} failed: {}",
                    rp_text(m)
                )));
            }
            trades.sort_by_key(|t| t.t_ns); // stable: keeps server order within a timestamp
            self.emit(RithmicEvent::Ticks { req, symbol, exchange, trades });
        }
        Ok(())
    }
}

/// Connects, logs in and returns the worker plus the heartbeat interval in seconds.
fn connect_and_login(plant: Plant, cfg: &RithmicConfig, ev: &Sender<RithmicEvent>, shared: &Shared) -> Result<(Worker, f64), String> {
    let name = plant.name();
    let _ = ev.send(RithmicEvent::Status(format!("Connecting to {name} plant…")));
    let ws = open_ws(&cfg.url)?;
    set_read_timeout(&ws, POLL);
    let mut w = Worker {
        plant,
        ws,
        ev: ev.clone(),
        pending: HashMap::new(),
        bbo: HashMap::new(),
        bar_subs: HashMap::new(),
        seq: 0,
        last_send: Instant::now(),
    };
    let _ = ev.send(RithmicEvent::Status(format!("Logging in to {name} plant…")));
    w.send(msg_login(cfg, plant.infra()))?;
    let deadline = Instant::now() + LOGIN_TIMEOUT;
    loop {
        if shared.stop.load(Ordering::Relaxed) {
            let _ = w.ws.close(None);
            return Err(String::new()); // cancelled: the cause was reported elsewhere
        }
        if Instant::now() > deadline {
            return Err(format!("login to {name} plant timed out"));
        }
        match read_one(&mut w.ws) {
            Incoming::Idle => {}
            Incoming::Closed(why) => return Err(format!("{name} plant: {why} during login")),
            Incoming::Msg(m) => match m.i32(f::TEMPLATE_ID) {
                Some(11) => {
                    if !rp_ok(&m) {
                        let _ = w.ws.close(None);
                        return Err(format!("login to {name} plant rejected: {}", rp_text(&m)));
                    }
                    let hb = m.f64(f::HEARTBEAT_INTERVAL).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(60.0);
                    let _ = ev.send(RithmicEvent::LoggedIn {
                        plant: name,
                        fcm_id: m.string(f::FCM_ID),
                        ib_id: m.string(f::IB_ID),
                        heartbeat_secs: hb,
                    });
                    let _ = ev.send(RithmicEvent::Status(format!("Logged in to {name} plant")));
                    return Ok((w, hb));
                }
                Some(75) => return Err(format!("login to {name} plant rejected: {}", rp_text(&m))),
                Some(77) => return Err(format!("forced logout from the {name} plant during login")),
                _ => {}
            },
        }
    }
}

fn run_session(plant: Plant, cfg: &RithmicConfig, cmds: &Receiver<Cmd>, ev: &Sender<RithmicEvent>, shared: &Shared) -> Result<(), String> {
    let (mut w, hb_secs) = connect_and_login(plant, cfg, ev, shared)?;
    // The server drops links that stay silent for the heartbeat interval; send well inside it.
    let hb_every = Duration::from_secs_f64((hb_secs * 0.5).clamp(2.0, 30.0));
    let mut queue: VecDeque<Cmd> = VecDeque::new();
    let result = 'outer: loop {
        if shared.stop.load(Ordering::Relaxed) {
            break Ok(());
        }
        loop {
            match cmds.try_recv() {
                Ok(c) => queue.push_back(c),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    queue.push_back(Cmd::Disconnect); // client handle dropped
                    break;
                }
            }
        }
        while let Some(cmd) = queue.pop_front() {
            if matches!(cmd, Cmd::Disconnect) {
                break 'outer Ok(());
            }
            if let Err(e) = w.handle_cmd(cmd) {
                break 'outer Err(format!("{} plant: {e}", plant.name()));
            }
        }
        if w.last_send.elapsed() >= hb_every {
            if let Err(e) = w.send(msg_heartbeat()) {
                break 'outer Err(format!("{} plant: {e}", plant.name()));
            }
        }
        // Drain what is readable (bounded, so commands and heartbeats stay serviced).
        for _ in 0..512 {
            match read_one(&mut w.ws) {
                Incoming::Idle => break,
                Incoming::Closed(why) => break 'outer Err(format!("{} plant: {why}", plant.name())),
                Incoming::Msg(m) => {
                    if let Err(e) = w.handle_msg(m) {
                        break 'outer Err(e);
                    }
                }
            }
        }
    };
    // Graceful logout + close (best effort), then give the close handshake a moment.
    if result.is_ok() {
        let _ = w.send(msg_logout());
    }
    let _ = w.ws.close(None);
    let until = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < until {
        match w.ws.read() {
            Ok(_) => {}
            Err(e) if is_timeout(&e) => {}
            Err(_) => break,
        }
    }
    result
}

fn plant_thread(plant: Plant, cfg: RithmicConfig, cmds: Receiver<Cmd>, ev: Sender<RithmicEvent>, shared: Arc<Shared>) {
    let result = run_session(plant, &cfg, &cmds, &ev, &shared);
    if let Err(e) = result {
        if !e.is_empty() {
            let _ = ev.send(RithmicEvent::Error(e));
        }
    }
    // One plant going down takes the whole client down (no reconnect).
    shared.stop.store(true, Ordering::Relaxed);
    if shared.live.fetch_sub(1, Ordering::SeqCst) == 1 {
        let _ = ev.send(RithmicEvent::Status("Disconnected".to_string()));
        let _ = ev.send(RithmicEvent::Closed);
    }
}

// ------------------------------------------------------------------ client

pub struct RithmicClient {
    pub rx: Receiver<RithmicEvent>,
    ticker: Sender<Cmd>,
    history: Sender<Cmd>,
}

impl RithmicClient {
    /// Blocking (about 10-30 s worst case): asks the server for its system names
    /// (template 16/17). No login needed; the server closes the socket afterwards.
    pub fn list_systems(url: &str) -> Result<Vec<String>, String> {
        let mut ws = open_ws(url)?;
        set_read_timeout(&ws, Duration::from_millis(500));
        ws.send(Message::Binary(msg_system_info().into())).map_err(|e| format!("send failed: {e}"))?;
        let deadline = Instant::now() + Duration::from_secs(12);
        let result = loop {
            if Instant::now() > deadline {
                break Err("timed out waiting for the system list".to_string());
            }
            match read_one(&mut ws) {
                Incoming::Idle => {}
                Incoming::Closed(why) => break Err(why),
                Incoming::Msg(m) => match m.i32(f::TEMPLATE_ID) {
                    Some(17) => {
                        break if rp_ok(&m) {
                            Ok(m.strings(f::SYSTEM_NAME))
                        } else {
                            Err(format!("system list request failed: {}", rp_text(&m)))
                        };
                    }
                    Some(75) => break Err(format!("system list request rejected: {}", rp_text(&m))),
                    _ => {}
                },
            }
        };
        let _ = ws.close(None);
        result
    }

    /// Spawns one worker thread per plant (ticker + history). Each logs in, keeps heartbeats
    /// (template 18) going and reports through `rx`: Status / LoggedIn / Error / ... / Closed.
    /// Commands issued before login completes are queued.
    pub fn connect(cfg: RithmicConfig) -> RithmicClient {
        let (ev_tx, rx) = mpsc::channel();
        let (ticker, ticker_rx) = mpsc::channel();
        let (history, history_rx) = mpsc::channel();
        let shared = Arc::new(Shared { stop: AtomicBool::new(false), live: AtomicUsize::new(2) });
        for (plant, cmds) in [(Plant::Ticker, ticker_rx), (Plant::History, history_rx)] {
            let (cfg, ev, shared) = (cfg.clone(), ev_tx.clone(), shared.clone());
            let ev_fallback = ev_tx.clone();
            let shared_fallback = shared.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("rithmic-{}", plant.name()))
                .spawn(move || plant_thread(plant, cfg, cmds, ev, shared));
            if let Err(e) = spawned {
                let _ = ev_fallback.send(RithmicEvent::Error(format!("cannot start {} worker: {e}", plant.name())));
                shared_fallback.stop.store(true, Ordering::Relaxed);
                if shared_fallback.live.fetch_sub(1, Ordering::SeqCst) == 1 {
                    let _ = ev_fallback.send(RithmicEvent::Closed);
                }
            }
        }
        RithmicClient { rx, ticker, history }
    }

    /// RequestFrontMonthContract (113) for a product root such as "GC"/"ES" -> `FrontMonth`.
    pub fn front_month(&self, root: &str, exchange: &str) {
        let _ = self.ticker.send(Cmd::FrontMonth { root: root.to_string(), exchange: exchange.to_string() });
    }

    /// RequestSearchSymbols (109) on the ticker plant -> one `Symbols` event.
    pub fn search(&self, text: &str, exchange: &str) {
        let _ = self.ticker.send(Cmd::Search { text: text.to_string(), exchange: exchange.to_string() });
    }

    /// RequestTimeBarReplay (202) -> one `TimeBars` event with every bar in [from, to].
    pub fn time_bars(&self, req: u64, symbol: &str, exchange: &str, period_secs: i64, from_unix: i64, to_unix: i64) {
        let _ = self.history.send(Cmd::TimeBars {
            req,
            symbol: symbol.to_string(),
            exchange: exchange.to_string(),
            period_secs,
            from: from_unix,
            to: to_unix,
        });
    }

    /// RequestTickBarReplay (206) with 1-tick bars -> one `Ticks` event (capped at MAX_TICKS).
    pub fn ticks(&self, req: u64, symbol: &str, exchange: &str, from_unix: i64, to_unix: i64) {
        let _ = self.history.send(Cmd::Ticks {
            req,
            symbol: symbol.to_string(),
            exchange: exchange.to_string(),
            from: from_unix,
            to: to_unix,
        });
    }

    /// RequestMarketDataUpdate (100), LAST_TRADE | BBO -> `Trade` / `Bbo` events.
    pub fn subscribe(&self, symbol: &str, exchange: &str) {
        let _ = self.ticker.send(Cmd::MarketData { symbol: symbol.to_string(), exchange: exchange.to_string(), subscribe: true });
    }

    pub fn unsubscribe(&self, symbol: &str, exchange: &str) {
        let _ = self.ticker.send(Cmd::MarketData { symbol: symbol.to_string(), exchange: exchange.to_string(), subscribe: false });
    }

    /// RequestTimeBarUpdate (200) on the history plant -> `LiveBar` events.
    pub fn subscribe_bars(&self, symbol: &str, exchange: &str, period_secs: i64) {
        let _ = self.history.send(Cmd::BarUpdates {
            symbol: symbol.to_string(),
            exchange: exchange.to_string(),
            period_secs,
            subscribe: true,
        });
    }

    pub fn unsubscribe_bars(&self, symbol: &str, exchange: &str, period_secs: i64) {
        let _ = self.history.send(Cmd::BarUpdates {
            symbol: symbol.to_string(),
            exchange: exchange.to_string(),
            period_secs,
            subscribe: false,
        });
    }

    /// Logout (12) + close on both plants; `Closed` follows on `rx`.
    pub fn disconnect(&self) {
        let _ = self.ticker.send(Cmd::Disconnect);
        let _ = self.history.send(Cmd::Disconnect);
    }
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_type_mapping() {
        assert_eq!(bar_type_for(1), (1, 1));
        assert_eq!(bar_type_for(30), (1, 30));
        assert_eq!(bar_type_for(90), (1, 90));
        assert_eq!(bar_type_for(60), (2, 1));
        assert_eq!(bar_type_for(300), (2, 5));
        assert_eq!(bar_type_for(14_400), (2, 240));
        assert_eq!(bar_type_for(86_400), (3, 1));
        assert_eq!(bar_type_for(604_800), (4, 1));
        assert_eq!(period_secs_of(2, "5"), 300);
        assert_eq!(period_secs_of(1, "30"), 30);
        assert_eq!(period_secs_of(3, "1"), 86_400);
    }

    #[test]
    fn live_bar_period_follows_the_subscription() {
        // seen on Rithmic Test: 1-minute subscription, the update read as 60 minutes
        assert_eq!(live_period_secs(2, "60", &[60]), 60);
        assert_eq!(live_period_secs(2, "1", &[60]), 60);
        assert_eq!(live_period_secs(2, "5", &[60, 300]), 300);
        assert_eq!(live_period_secs(1, "30", &[30]), 30);
        assert_eq!(live_period_secs(2, "60", &[3600]), 3600);
        assert_eq!(live_period_secs(2, "1", &[]), 60);
    }

    #[test]
    fn marker_units() {
        assert_eq!(marker_to_unix_secs(1_794_000_000), 1_794_000_000);
        assert_eq!(marker_to_unix_secs(29_900_000), 29_900_000 * 60);
        assert_eq!(marker_to_unix_secs(20_700), 20_700 * 86_400);
    }

    #[test]
    fn login_message_fields() {
        let cfg = RithmicConfig {
            url: "wss://example.invalid".into(),
            system: "Rithmic Test".into(),
            user: "u".into(),
            password: "secret-pw".into(),
            app_name: "app".into(),
            app_version: "1.0".into(),
        };
        let m = pb::Msg::decode(&msg_login(&cfg, INFRA_HISTORY)).unwrap();
        assert_eq!(m.i32(f::TEMPLATE_ID), Some(10));
        assert_eq!(m.string(f::TEMPLATE_VERSION), TEMPLATE_VERSION);
        assert_eq!(m.string(f::USER), "u");
        assert_eq!(m.string(f::PASSWORD), "secret-pw");
        assert_eq!(m.string(f::SYSTEM_NAME), "Rithmic Test");
        assert_eq!(m.i32(f::INFRA_TYPE), Some(3));
        assert!(!format!("{cfg:?}").contains("secret-pw"));
    }

    #[test]
    fn replay_request_fields() {
        let m = pb::Msg::decode(&msg_time_bar_replay("tb1", "GCZ6", "COMEX", 300, 1_700_000_000, 1_700_100_000)).unwrap();
        assert_eq!(m.i32(f::TEMPLATE_ID), Some(202));
        assert_eq!(m.strings(f::USER_MSG), vec!["tb1".to_string()]);
        assert_eq!(m.i32(f::BAR_TYPE), Some(2));
        assert_eq!(m.i32(f::BAR_PERIOD), Some(5));
        assert_eq!(m.i32(f::START_INDEX), Some(1_700_000_000));
        assert_eq!(m.i32(f::FINISH_INDEX), Some(1_700_100_000));
        let m = pb::Msg::decode(&msg_tick_bar_replay("tk1", "ESZ6", "CME", 1, 2)).unwrap();
        assert_eq!(m.i32(f::TEMPLATE_ID), Some(206));
        assert_eq!(m.string(f::BAR_TYPE_SPECIFIER), "1");
        let m = pb::Msg::decode(&msg_market_data("md1", "ESZ6", "CME", true)).unwrap();
        assert_eq!((m.i32(f::REQUEST), m.u32(f::UPDATE_BITS)), (Some(1), Some(7)));
    }

    #[test]
    fn response_parsing() {
        // time bar row (rq_handler_rp_code present => more to come)
        let mut w = pb::Writer::new();
        w.int32(f::TEMPLATE_ID, 203)
            .string(f::USER_MSG, "tb1")
            .string(f::RQ_HANDLER_RP_CODE, "0")
            .int32(f::BAR_TYPE, 2)
            .string(f::BAR_PERIOD, "1")
            .int32(f::TB_MARKER, 1_700_000_060)
            .uint64(f::TB_NUM_TRADES, 7)
            .uint64(f::TB_VOLUME, 30)
            .uint64(f::TB_BID_VOLUME, 12)
            .uint64(f::TB_ASK_VOLUME, 18)
            .double(f::OPEN_PRICE, 10.0)
            .double(f::HIGH_PRICE, 12.0)
            .double(f::LOW_PRICE, 9.5)
            .double(f::CLOSE_PRICE, 11.0);
        let m = pb::Msg::decode(&w.finish()).unwrap();
        assert!(!is_final(&m));
        let b = time_bar_from(&m, 60).unwrap();
        assert_eq!(b.t, if TIME_BAR_MARKER_IS_CLOSE { 1_700_000_000 } else { 1_700_000_060 });
        assert_eq!((b.o, b.h, b.l, b.c), (10.0, 12.0, 9.5, 11.0));
        assert_eq!((b.volume, b.bid_volume, b.ask_volume, b.trades), (30.0, 12.0, 18.0, 7));

        // terminating message
        let mut w = pb::Writer::new();
        w.int32(f::TEMPLATE_ID, 203).string(f::USER_MSG, "tb1").string(f::RP_CODE, "0");
        let m = pb::Msg::decode(&w.finish()).unwrap();
        assert!(is_final(&m) && rp_ok(&m));

        // rejected login
        let mut w = pb::Writer::new();
        w.int32(f::TEMPLATE_ID, 11).string(f::RP_CODE, "13").string(f::RP_CODE, "permission denied");
        let m = pb::Msg::decode(&w.finish()).unwrap();
        assert!(!rp_ok(&m));
        assert_eq!(rp_text(&m), "rp_code 13 permission denied");

        // 1-tick bar => trade
        let mut w = pb::Writer::new();
        w.int32(f::TEMPLATE_ID, 207)
            .string(f::RQ_HANDLER_RP_CODE, "0")
            .uint64(f::KB_VOLUME, 3)
            .uint64(f::KB_ASK_VOLUME, 3)
            .double(f::CLOSE_PRICE, 4500.25)
            .int32(f::KB_SSBOE, 1_700_000_000)
            .int32(f::KB_USECS, 250_000);
        let t = tick_from(&pb::Msg::decode(&w.finish()).unwrap()).unwrap();
        assert_eq!(t.t_ns, 1_700_000_000_250_000_000);
        assert_eq!((t.price, t.size, t.buy_aggressor), (4500.25, 3.0, Some(true)));

        // live last trade
        let mut w = pb::Writer::new();
        w.int32(f::TEMPLATE_ID, 150)
            .uint32(f::PRESENCE_BITS, 1 | 8)
            .double(f::TRADE_PRICE, 99.5)
            .uint64(f::TRADE_SIZE_64, 2)
            .int32(f::AGGRESSOR, 2)
            .int32(f::SSBOE, 1_700_000_001)
            .int32(f::USECS, 5);
        let t = last_trade_from(&pb::Msg::decode(&w.finish()).unwrap()).unwrap();
        assert_eq!((t.t_ns, t.price, t.size, t.buy_aggressor), (1_700_000_001_000_005_000, 99.5, 2.0, Some(false)));
    }

    #[test]
    fn bars_sorted_and_deduped() {
        let bar = |t: i64, c: f64| RBar { t, o: c, h: c, l: c, c, volume: 0.0, bid_volume: 0.0, ask_volume: 0.0, trades: 0 };
        let mut v = vec![bar(120, 1.0), bar(60, 2.0), bar(120, 3.0), bar(0, 4.0)];
        sort_dedup_bars(&mut v);
        assert_eq!(v.iter().map(|b| b.t).collect::<Vec<_>>(), vec![0, 60, 120]);
        assert_eq!(v[2].c, 3.0); // later duplicate wins
    }
}
