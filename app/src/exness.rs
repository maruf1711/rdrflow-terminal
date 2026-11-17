//! Exness Trader API (docs: exness-api.com, keys from my.exness.com → Settings → API management).
//! Market data (instruments, candles, the live bid / ask stream) and, further down, trading:
//! account snapshot, market orders with optional stop / target, and closing a position. Nothing
//! here sends an order on its own: the functions are called only from the trade panel after
//! the person confirms.
//!
//! Facts it is built on (documentation and OpenAPI v1.0.2, read 2026-11-13):
//! - every request is signed. Headers: EXN-API-KEY, EXN-IDEMPOTENCY-KEY (empty on GET),
//!   EXN-TIMESTAMP (unix ms), EXN-SIGN-VERSION: 1, EXN-DATA, EXN-SIGN.
//!   EXN-DATA is base64url (no padding) of the compact JSON
//!   {"api_key","idempotency_key","timestamp","sign_version","method","path","body_hash"} in that
//!   key order; `path` carries the query string exactly as sent; `body_hash` is base64url SHA-256
//!   of the body. EXN-SIGN is the base64url Ed25519 signature of those JSON bytes;
//! - the private key from Key Management is 128 hex characters: 32-byte seed + 32-byte public key;
//! - `GET {gateway}/v1/trading/access-point?account_id=` gives the host all other calls go to;
//! - candles: `/v1/market-data/accounts/{id}/candles?instrument=&timeframe=&from=&count=&price_type=bid`,
//!   time is the candle's open time in UTC, at most about 1000 candles per request;
//! - ticks: websocket `/v1/server-events/accounts/{id}/ws/ticks`, subprotocol `exness-ws-protocol`,
//!   signed as a GET; subscribe with {"id","subscribe":{"event":"ticks","instruments":[…]}}.
//! - indices and stocks are not offered through the API.

use crate::data::{Bar, Instrument, Timeframe};
use crate::feeds::{CfdSource, FeedMsg};
use base64::Engine;
use ed25519_dalek::Signer;
use sha2::Digest;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;
const AGENT: &str = concat!("rdrflow-terminal/", env!("CARGO_PKG_VERSION"));

#[derive(Clone)]
pub struct Creds {
    pub key_id: String,
    /// Ed25519 seed (the first 32 bytes of the private key).
    seed: [u8; 32],
    pub account: String,
    pub gateway: String,
}

impl Creds {
    /// `private_key`: the hex string from Key Management (128 characters, or the 64-character seed).
    pub fn new(key_id: &str, private_key: &str, account: &str, gateway: &str) -> Result<Creds, String> {
        let hex: String = private_key.chars().filter(|c| !c.is_whitespace()).collect();
        if hex.len() != 128 && hex.len() != 64 {
            return Err("the private key should be 128 hex characters (as shown in Key Management)".into());
        }
        let mut seed = [0u8; 32];
        for (i, b) in seed.iter_mut().enumerate() {
            *b = u8::from_str_radix(hex.get(i * 2..i * 2 + 2).ok_or("bad private key")?, 16).map_err(|_| "the private key must be hexadecimal")?;
        }
        let gateway = gateway.trim().trim_end_matches('/').to_string();
        if !gateway.starts_with("https://") {
            return Err("the gateway address should start with https://".into());
        }
        // the key and the account only ever go to Exness's own hosts
        if !is_exness_host(&gateway) {
            return Err("the gateway must be an exness.com address (copy it from Key Management)".into());
        }
        if key_id.trim().is_empty() || account.trim().is_empty() {
            return Err("enter the API key id and the trading account number".into());
        }
        Ok(Creds { key_id: key_id.trim().to_string(), seed, account: account.trim().to_string(), gateway })
    }
}

/// Whether an https address is on one of Exness's own domains.
pub fn is_exness_host(url: &str) -> bool {
    let host = url.trim_start_matches("https://").split(['/', ':', '?', '#']).next().unwrap_or("");
    // letters, digits, dots and dashes only: no "user@host" and no escapes
    let plain = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    plain && (host.ends_with(".exness.com") || host.ends_with(".exness-api.com"))
}

/// The signed header values for one request: (EXN-DATA, EXN-SIGN).
pub fn sign(key_id: &str, seed: &[u8; 32], method: &str, path_and_query: &str, body: &[u8], idempotency_key: &str, timestamp_ms: i64) -> (String, String) {
    let body_hash = B64.encode(sha2::Sha256::digest(body));
    // written by hand: the key order is part of what is signed
    let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let payload = format!(
        "{{\"api_key\":{},\"idempotency_key\":{},\"timestamp\":{},\"sign_version\":1,\"method\":{},\"path\":{},\"body_hash\":{}}}",
        q(key_id),
        q(idempotency_key),
        timestamp_ms,
        q(method),
        q(path_and_query),
        q(&body_hash)
    );
    let key = ed25519_dalek::SigningKey::from_bytes(seed);
    let sig = key.sign(payload.as_bytes());
    (B64.encode(payload.as_bytes()), B64.encode(sig.to_bytes()))
}

fn headers(c: &Creds, path_and_query: &str) -> Vec<(&'static str, String)> {
    headers_for(c, "GET", path_and_query, b"", "")
}

fn headers_for(c: &Creds, method: &str, path_and_query: &str, body: &[u8], idempotency_key: &str) -> Vec<(&'static str, String)> {
    let ts = chrono::Utc::now().timestamp_millis();
    let (data, sig) = sign(&c.key_id, &c.seed, method, path_and_query, body, idempotency_key, ts);
    vec![("EXN-API-KEY", c.key_id.clone()), ("EXN-IDEMPOTENCY-KEY", idempotency_key.to_string()), ("EXN-TIMESTAMP", ts.to_string()), ("EXN-SIGN-VERSION", "1".into()), ("EXN-DATA", data), ("EXN-SIGN", sig), ("User-Agent", AGENT.into())]
}

/// A fresh idempotency key for one trading request (5..128 characters of [A-Za-z0-9._~-]).
fn idempotency_key() -> String {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!("rdrflow-{}-{}", chrono::Utc::now().timestamp_millis(), N.fetch_add(1, Ordering::Relaxed))
}

/// Turns the service's SCREAMING_SNAKE error names into words.
fn plain(msg: &str) -> String {
    let m = msg.trim_start_matches("TRADING_RULE_").trim_start_matches("MARKET_").trim_start_matches("EXECUTION_").trim_start_matches("REQUEST_");
    m.replace('_', " ").to_lowercase()
}

/// A signed request that changes something (POST with a JSON body, or DELETE).
fn mutate(c: &Creds, host: &str, method: &str, path_and_query: &str, body: &str) -> Result<serde_json::Value, String> {
    let mut req = crate::feeds::agent()?.request(method, &format!("{}{}", host, path_and_query));
    for (k, v) in headers_for(c, method, path_and_query, body.as_bytes(), &idempotency_key()) {
        req = req.set(k, &v);
    }
    let res = if body.is_empty() { req.call() } else { req.set("Content-Type", "application/json").send_string(body) };
    match res {
        // accepted: an answer that cannot be read is not a failure of the request
        Ok(r) => Ok(r.into_json().unwrap_or(serde_json::Value::Null)),
        Err(ureq::Error::Status(status, r)) => {
            let text = r.into_string().unwrap_or_default();
            match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(v) if v["code"].is_number() => {
                    let (code, msg) = (v["code"].as_i64().unwrap_or(0), v["error_message"].as_str().unwrap_or(""));
                    Err(if (1000..3000).contains(&code) || code == 3015 { explain(code, msg) } else { plain(msg) })
                }
                _ if status == 408 || status >= 500 => Err(format!("HTTP {} from Exness: the outcome is unknown — check positions and orders before sending again", status)),
                _ => Err(format!("HTTP {} from Exness", status)),
            }
        }
        // the request may have reached the broker before the connection failed
        Err(e) => Err(format!("no answer from the broker ({}): the outcome is unknown — check positions and orders before sending again", e)),
    }
}

fn explain(code: i64, msg: &str) -> String {
    match code {
        1000 => "the API key was not accepted".into(),
        1001 => "the signature was not accepted (check the private key, and that this computer's clock is right)".into(),
        1002 => "this key has no permission for that (check the key's account and rights)".into(),
        1003 | 3015 => "request limit reached — wait a little".into(),
        2000..=2002 => format!("account problem ({}): is this an Exness Terminal trading account bound to the key?", msg),
        _ => format!("error {} {}", code, msg),
    }
}

fn get(c: &Creds, host: &str, path_and_query: &str) -> Result<serde_json::Value, String> {
    let mut req = crate::feeds::agent()?.get(&format!("{}{}", host, path_and_query));
    for (k, v) in headers(c, path_and_query) {
        req = req.set(k, &v);
    }
    match req.call() {
        Ok(r) => r.into_json().map_err(|e| e.to_string()),
        Err(ureq::Error::Status(status, r)) => {
            let body = r.into_string().unwrap_or_default();
            match serde_json::from_str::<serde_json::Value>(&body) {
                Ok(v) if v["code"].is_number() => Err(explain(v["code"].as_i64().unwrap_or(0), v["error_message"].as_str().unwrap_or(""))),
                // the edge answers some refusals with an HTML page instead of JSON
                _ => Err(format!("HTTP {} from the Exness gateway (is the gateway address right, and this IP allowed for the key?)", status)),
            }
        }
        Err(e) => Err(e.to_string()),
    }
}

fn timeframe(tf: Timeframe) -> &'static str {
    match tf {
        Timeframe::M1 => "M1",
        Timeframe::M5 => "M5",
        Timeframe::M15 => "M15",
        Timeframe::M30 => "M30",
        Timeframe::H1 => "H1",
        Timeframe::H4 => "H4",
        Timeframe::D1 => "D1",
        Timeframe::W1 => "W1",
    }
}

/// Finds the account's own name for one of our CFDs in its instrument list (account types add
/// suffixes such as `m`, `c`, `z`). Indices are not offered through the API.
pub fn symbol_for(list: &[String], inst: &Instrument) -> Option<String> {
    let aliases: &[&str] = match inst.cfd {
        "XAUUSD" => &["XAUUSD", "GOLD"],
        "XAGUSD" => &["XAGUSD", "SILVER"],
        "US500" => &["US500", "SPX500"],
        "NAS100" => &["USTEC", "NAS100", "US100"],
        "US30" => &["US30", "DJ30"],
        "US2000" => &["US2000"],
        "BTCUSD" => &["BTCUSD"],
        other => return pick(list, &[other]),
    };
    pick(list, aliases)
}

fn pick(list: &[String], aliases: &[&str]) -> Option<String> {
    let mut best: Option<(usize, usize, &String)> = None;
    for (rank, a) in aliases.iter().enumerate() {
        for s in list {
            let up = s.to_uppercase();
            if !up.starts_with(a) {
                continue;
            }
            // what is left must look like an account-type suffix, not another symbol
            let rest = &up[a.len()..];
            if rest.len() > 3 || rest.chars().any(|ch| ch.is_ascii_digit()) {
                continue;
            }
            if best.map(|b| (rank, rest.len()) < (b.0, b.1)).unwrap_or(true) {
                best = Some((rank, rest.len(), s));
            }
        }
    }
    best.map(|b| b.2.clone())
}

fn iso(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0).unwrap_or_default().format("%Y-%m-%dT%H:%M:%S+00:00").to_string()
}

fn encode_query(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{:02X}", b) }).collect()
}

fn parse_time(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp())
}

/// Bars from a candles answer (bid prices; time is the candle's open time, UTC).
pub fn parse_candles(v: &serde_json::Value) -> Vec<Bar> {
    let num = |x: &serde_json::Value| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse::<f64>().ok()));
    let mut out: Vec<Bar> = v["candles"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    // with price_type=both the prices sit under "bid"
                    let src = if c["bid"].is_object() { &c["bid"] } else { c };
                    let px = |long: &str, short: &str| num(&src[long]).or_else(|| num(&src[short]));
                    Some(Bar { t: parse_time(c["time"].as_str()?)?, o: px("open", "o")?, h: px("high", "h")?, l: px("low", "l")?, c: px("close", "c")?, v: num(&c["volume"]).unwrap_or(0.0), delta: 0.0, delta_is_real: false })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|b| b.t);
    out.dedup_by_key(|b| b.t);
    out
}

/// About 900 calendar bars back from now, asked forward from that point (at most 1000 come back).
/// The 1-hour chart adds two years of older hours in front; every chart adds more with each
/// `depth` (the chart was scrolled back to its first bar): see `older_bars`.
pub fn candles(c: &Creds, access_point: &str, symbol: &str, tf: Timeframe, depth: u32) -> Result<Vec<Bar>, String> {
    let now = chrono::Utc::now().timestamp();
    let from = tf.bucket(now - tf.secs() * 900);
    let path = format!(
        "/v1/market-data/accounts/{}/candles?instrument={}&timeframe={}&price_type=bid&from={}&count=1000",
        encode_query(&c.account),
        encode_query(symbol),
        timeframe(tf),
        encode_query(&iso(from))
    );
    let mut bars = parse_candles(&get(c, access_point, &path)?);
    for b in bars.iter_mut() {
        b.t = tf.bucket(b.t);
    }
    if let (Some(start), Some(first)) = (older_start(tf, now, depth), bars.first().map(|b| b.t)) {
        if let Some(old) = older_bars(c, access_point, symbol, tf, start, first) {
            bars = join_older(old, bars);
        }
    }
    Ok(bars)
}

/// Where the history of a chart begins: the 1-hour chart goes two years back (its levels live
/// until they are broken) and a year more per step; the others take about a thousand trading
/// bars more per step, and nothing older than the newest page without one.
pub fn older_start(tf: Timeframe, now: i64, depth: u32) -> Option<i64> {
    match tf {
        Timeframe::H1 => Some(tf.bucket(now - HOURS_BACK_SECS - depth as i64 * 365 * 86400)),
        _ if depth > 0 => Some(tf.bucket(now - tf.secs() * (900 + 1400 * depth as i64))),
        _ => None,
    }
}

/// How far back the 1-hour chart reaches.
pub const HOURS_BACK_SECS: i64 = 730 * 86400;
/// Pause between the requests for older pages (the request limit is per second).
const PAGE_PAUSE: Duration = Duration::from_millis(350);

/// Older bars in front of the newest page, without doubles.
pub fn join_older(mut old: Vec<Bar>, newest: Vec<Bar>) -> Vec<Bar> {
    let first = newest.first().map(|b| b.t).unwrap_or(i64::MAX);
    old.retain(|b| b.t < first);
    old.extend(newest);
    old
}

fn hours_file(symbol: &str) -> std::path::PathBuf {
    let name: String = symbol.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' }).collect();
    crate::feeds::app_dir().join("cache").join("exness").join(format!("{}_H1.json", name))
}

/// Hourly bars kept on disk from earlier loads (prices only: nothing of the account is in the file).
fn read_hours(symbol: &str) -> Vec<Bar> {
    let Ok(text) = std::fs::read_to_string(hours_file(symbol)) else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    let mut out: Vec<Bar> = v
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| {
                    let f = |k: usize| r.get(k).and_then(|x| x.as_f64());
                    Some(Bar { t: r.get(0)?.as_i64()?, o: f(1)?, h: f(2)?, l: f(3)?, c: f(4)?, v: f(5).unwrap_or(0.0), delta: 0.0, delta_is_real: false })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|b| b.t);
    out.dedup_by_key(|b| b.t);
    out
}

fn write_hours(symbol: &str, bars: &[Bar]) {
    let path = hours_file(symbol);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let rows: Vec<serde_json::Value> = bars.iter().map(|b| serde_json::json!([b.t, b.o, b.h, b.l, b.c, b.v])).collect();
    let _ = std::fs::write(path, serde_json::Value::Array(rows).to_string());
}

/// The bars from `start` up to `upto` (the first bar of the newest page). What earlier loads
/// brought is kept (hours on disk, the other timeframes in memory for this run); the rest is
/// asked page by page, oldest first, with a pause between the requests. `None` when a page
/// failed: the chart then shows the newest page alone, and what did come is kept, so the next
/// load goes on from there.
fn older_bars(c: &Creds, access_point: &str, symbol: &str, tf: Timeframe, start: i64, upto: i64) -> Option<Vec<Bar>> {
    let step = tf.secs();
    let id = format!("{}|{}", symbol, timeframe(tf));
    static MEM: std::sync::Mutex<Vec<(String, Vec<Bar>)>> = std::sync::Mutex::new(Vec::new());
    // what this run has already asked: (chart, back to, up to). It is not asked again (a weekend
    // before the newest page, or a start older than the broker's first bar, would otherwise cost
    // requests on every refresh)
    static ASKED: std::sync::Mutex<Vec<(String, i64, i64)>> = std::sync::Mutex::new(Vec::new());
    let mut kept = if tf == Timeframe::H1 { read_hours(symbol) } else { MEM.lock().ok().and_then(|m| m.iter().find(|x| x.0 == id).map(|x| x.1.clone())).unwrap_or_default() };
    kept.retain(|b| b.t < upto);
    let (back, to) = ASKED.lock().ok().and_then(|a| a.iter().find(|x| x.0 == id).map(|x| (x.1, x.2))).unwrap_or((i64::MAX, i64::MIN));
    // the stretches still to ask: in front of what is kept, and between it and the newest page
    let mut gaps: Vec<(i64, i64)> = Vec::new();
    let front_end = kept.first().map(|b| b.t).unwrap_or(upto).min(back);
    if start < front_end {
        gaps.push((start, front_end));
    }
    let tail_from = kept.last().map(|b| b.t + step).unwrap_or(upto).max(to);
    if tail_from < upto {
        gaps.push((tail_from, upto));
    }
    let mut ok = true;
    let mut asked = 0;
    // (a page is at most 1000 bars; 40 pages is more than two years of hours)
    'gaps: for (mut from, end) in gaps {
        while from < end && asked < 40 {
            if asked > 0 {
                std::thread::sleep(PAGE_PAUSE);
            }
            asked += 1;
            let path = format!(
                "/v1/market-data/accounts/{}/candles?instrument={}&timeframe={}&price_type=bid&from={}&count=1000",
                encode_query(&c.account),
                encode_query(symbol),
                timeframe(tf),
                encode_query(&iso(from))
            );
            match get(c, access_point, &path) {
                Ok(v) => {
                    let page: Vec<Bar> = parse_candles(&v).into_iter().map(|b| Bar { t: tf.bucket(b.t), ..b }).filter(|b| b.t >= from && b.t < end).collect();
                    // nothing that far back: step a page of bars on
                    from = page.last().map(|b| b.t + step).unwrap_or(from + 1000 * step);
                    kept.extend(page);
                }
                Err(_) => {
                    ok = false;
                    break 'gaps;
                }
            }
        }
        if from < end {
            // out of requests for this load: the rest waits for the next one
            ok = false;
            break;
        }
    }
    kept.sort_by_key(|b| b.t);
    kept.dedup_by_key(|b| b.t);
    if asked > 0 {
        if tf == Timeframe::H1 {
            write_hours(symbol, &kept);
        } else if let Ok(mut m) = MEM.lock() {
            m.retain(|x| x.0 != id);
            m.push((id.clone(), kept.clone()));
        }
    }
    if ok {
        if let Ok(mut a) = ASKED.lock() {
            a.retain(|x| x.0 != id);
            a.push((id, back.min(start), to.max(upto)));
        }
    }
    kept.retain(|b| b.t >= start);
    ok.then_some(kept)
}

/// A tick message → (instrument, bid, ask, unix seconds).
pub fn parse_tick(text: &str) -> Option<(String, f64, f64, i64)> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let num = |x: &serde_json::Value| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse::<f64>().ok()));
    let t = v["timestamp"].as_str().and_then(parse_time).unwrap_or_else(|| chrono::Utc::now().timestamp());
    let px = |x: &serde_json::Value| num(x).filter(|p| p.is_finite() && *p > 0.0);
    Some((v["instrument"].as_str()?.to_string(), px(&v["bid"])?, px(&v["ask"])?, t))
}

fn open_stream(c: &Creds, access_point: &str) -> Result<crate::rithmic::Ws, String> {
    use std::net::ToSocketAddrs;
    use tungstenite::client::IntoClientRequest;
    let path = format!("/v1/server-events/accounts/{}/ws/ticks", encode_query(&c.account));
    let host = access_point.trim_start_matches("https://").trim_end_matches('/');
    let mut req = format!("wss://{}{}", host, path).into_client_request().map_err(|e| e.to_string())?;
    for (k, v) in headers(c, &path) {
        req.headers_mut().insert(k, v.parse().map_err(|_| "bad header value")?);
    }
    req.headers_mut().insert("Sec-WebSocket-Protocol", "exness-ws-protocol".parse().map_err(|_| "bad header value")?);
    let host_only = host.split(':').next().unwrap_or(host);
    let port = host.split(':').nth(1).and_then(|p| p.parse::<u16>().ok()).unwrap_or(443);
    let addr = (host_only, port).to_socket_addrs().map_err(|e| format!("cannot resolve {}: {}", host_only, e))?.next().ok_or("no address")?;
    let tcp = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(10)).map_err(|e| e.to_string())?;
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(15)));
    let (ws, _) = tungstenite::client_tls(req, tcp).map_err(|e| format!("stream handshake failed: {}", e))?;
    Ok(ws)
}

fn wait(stop: &AtomicBool, d: Duration) {
    let until = Instant::now() + d;
    while Instant::now() < until && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Finds the access point and the account's instruments, reports them, then keeps the tick
/// stream running until `stop` is set.
pub fn run(c: &Creds, insts: &[Instrument], stop: &AtomicBool, tx: &Sender<FeedMsg>) {
    let fail = |m: String| {
        let _ = tx.send(FeedMsg::Exness(Err(m)));
    };
    let ap = match get(c, &c.gateway, &format!("/v1/trading/access-point?account_id={}", encode_query(&c.account))) {
        Ok(v) => match v["access_point"].as_str() {
            Some(s) if s.starts_with("https://") && is_exness_host(s) => s.trim_end_matches('/').to_string(),
            Some(_) => return fail("the gateway returned an access point that is not an Exness address; nothing was sent to it".into()),
            _ => return fail("the gateway did not return an access point".into()),
        },
        Err(e) => return fail(e),
    };
    let list: Vec<String> = match get(c, &ap, &format!("/v1/configuration/accounts/{}/instruments", encode_query(&c.account))) {
        Ok(v) => v["instruments"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default(),
        Err(e) => return fail(e),
    };
    let map: Vec<(&'static str, String)> = insts.iter().filter_map(|i| symbol_for(&list, i).map(|s| (i.cfd, s))).collect();
    if map.is_empty() {
        return fail(format!("the account lists {} instruments, none of them the terminal's", list.len()));
    }
    let missing: Vec<&str> = insts.iter().filter(|i| !map.iter().any(|m| m.0 == i.cfd)).map(|i| i.cfd).collect();
    let note = if missing.is_empty() { String::new() } else { format!(" · not offered here: {}", missing.join(", ")) };
    if stop.load(Ordering::Relaxed) {
        return;
    }
    let _ = tx.send(FeedMsg::ExnessInfo { account: c.account.clone(), access_point: ap.clone(), symbols: map.clone() });
    let _ = tx.send(FeedMsg::Exness(Ok(format!("Connected · account {}{} · live prices: connecting…", c.account, note))));

    // The card's status line always says what the live stream is doing, so a refused or silent
    // stream is visible instead of looking like a frozen chart.
    let base = format!("Connected · account {}{}", c.account, note);
    let say = |stream: &str| {
        let _ = tx.send(FeedMsg::Exness(Ok(format!("{} · live prices: {}", base, stream))));
    };
    let mut failures = 0u32;
    while !stop.load(Ordering::Relaxed) {
        match open_stream(c, &ap) {
            Ok(mut ws) => {
                crate::rithmic::set_read_timeout(&ws, Duration::from_millis(300));
                say("stream open, subscribing…");
                // one instrument per message, spaced out: a batch counts as many operations
                // against the subscription rate limit
                let mut pending: std::collections::VecDeque<&str> = map.iter().map(|m| m.1.as_str()).collect();
                let mut last_sub = Instant::now() - Duration::from_secs(5);
                let mut last_ping = Instant::now();
                let (mut ticks, mut seq) = (0u64, 0u32);
                let mut refused: Option<String> = None;
                let opened = Instant::now();
                let mut warned_silent = false;
                let dropped = loop {
                    if stop.load(Ordering::Relaxed) {
                        let _ = ws.close(None);
                        return;
                    }
                    if !pending.is_empty() && last_sub.elapsed() > Duration::from_millis(1500) {
                        let name = pending.pop_front().unwrap();
                        seq += 1;
                        last_sub = Instant::now();
                        let sub = serde_json::json!({"id": format!("rdrflow-ticks-{}", seq), "subscribe": {"event": "ticks", "instruments": [name]}});
                        if let Err(e) = ws.send(tungstenite::Message::Text(sub.to_string())) {
                            break e.to_string();
                        }
                    }
                    if last_ping.elapsed() > Duration::from_secs(25) {
                        last_ping = Instant::now();
                        if let Err(e) = ws.send(tungstenite::Message::Ping(Vec::new())) {
                            break e.to_string();
                        }
                    }
                    if ticks == 0 && refused.is_none() && !warned_silent && opened.elapsed() > Duration::from_secs(20) {
                        warned_silent = true;
                        say("the stream is open but has sent no prices yet");
                    }
                    // a frame can arrive as text or as bytes: both carry the same JSON
                    let text = match ws.read() {
                        Ok(tungstenite::Message::Text(t)) => t,
                        Ok(tungstenite::Message::Binary(b)) => String::from_utf8_lossy(&b).into_owned(),
                        Ok(tungstenite::Message::Close(f)) => break f.map(|f| format!("closed by the server ({} {})", u16::from(f.code), f.reason)).unwrap_or_else(|| "closed by the server".into()),
                        Ok(_) => continue,
                        Err(e) if crate::rithmic::is_timeout(&e) => continue,
                        Err(e) => break e.to_string(),
                    };
                    // several JSON objects may share one frame, one per line
                    for part in text.lines().filter(|l| !l.trim().is_empty()) {
                        if let Some((name, bid, ask, t)) = parse_tick(part) {
                            if let Some((cfd, _)) = map.iter().find(|m| m.1 == name) {
                                ticks += 1;
                                if ticks == 1 {
                                    failures = 0;
                                    say("on");
                                }
                                if tx.send(FeedMsg::Tick { src: CfdSource::Exness, cfd, bid, ask, t }).is_err() {
                                    return;
                                }
                            }
                        } else if let Ok(v) = serde_json::from_str::<serde_json::Value>(part) {
                            if v["code"].is_number() {
                                let why = explain(v["code"].as_i64().unwrap_or(0), v["error_message"].as_str().unwrap_or(""));
                                if refused.as_deref() != Some(why.as_str()) {
                                    say(&format!("a subscription was refused — {}", why));
                                    refused = Some(why);
                                }
                            }
                        }
                    }
                };
                failures += 1;
                say(&format!("stream dropped ({}), reconnecting…", dropped));
            }
            Err(e) => {
                failures += 1;
                say(&format!("cannot open the stream ({}){}", e, if failures >= 4 { "; candles refresh every minute" } else { ", retrying…" }));
            }
        }
        if stop.load(Ordering::Relaxed) {
            return;
        }
        wait(stop, Duration::from_secs((3 * failures.max(1)).min(30) as u64));
    }
}

// ---------------------------------------------------------------- trading

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExPosition {
    pub id: String,
    pub instrument: String,
    pub buy: bool,
    pub volume: f64,
    pub open_price: f64,
    pub sl: Option<f64>,
    pub tp: Option<f64>,
    /// The active order that holds this position's stop / target, if there is one.
    pub sltp_order: Option<String>,
    pub commission: f64,
    pub swap: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub balance: f64,
    pub equity: f64,
    pub used_margin: f64,
    pub positions: Vec<ExPosition>,
    /// Limit and stop orders waiting to be filled.
    pub pending: usize,
    pub orders: Vec<ExOrder>,
}

/// Where a position's stop should be moved at the broker, if anywhere. A move is sent only when
/// it is worth a request: a first stop, or one better by a fifth of the trailing distance (and
/// never by less than two points).
pub fn auto_stop(pos: &ExPosition, rule: &crate::trade::ExitRule, bid: f64, ask: f64, digits: usize) -> Option<f64> {
    use crate::trade::Side;
    let side = if pos.buy { Side::Buy } else { Side::Sell };
    // a long leaves at the bid, a short at the ask
    let px = if pos.buy { bid } else { ask };
    if !(px > 0.0) || !(pos.open_price > 0.0) {
        return None;
    }
    let q = 10f64.powi(digits as i32);
    let new = (crate::trade::managed_stop(side, pos.open_price, pos.sl, rule, px)? * q).round() / q;
    if (px - new) * side.sign() <= 0.0 {
        return None;
    }
    if let Some(old) = pos.sl {
        let step = (rule.trail_by * 0.2).max(2.0 / q);
        if (new - old) * side.sign() < step - 1e-12 {
            return None;
        }
    }
    Some(new)
}

/// Which broker positions have a stop that moves by itself, and which orders will hand one on.
#[derive(Default)]
pub struct AutoStops {
    pub account: String,
    pub pos: std::collections::HashMap<String, crate::trade::ExitRule>,
    /// Waiting order → (instrument, buy, rule).
    pub ord: std::collections::HashMap<String, (String, bool, crate::trade::ExitRule)>,
    /// Orders just sent with a rule, not yet seen in the account: (instrument, buy, rule, is a waiting order, give up at).
    waits: Vec<(String, bool, crate::trade::ExitRule, bool, Instant)>,
    seen_pos: std::collections::HashSet<String>,
    seen_ord: std::collections::HashSet<String>,
}

impl AutoStops {
    /// An order with a rule was sent: the position (or waiting order) it makes takes the rule.
    pub fn expect(&mut self, instrument: String, buy: bool, rule: crate::trade::ExitRule, order: bool, now: Instant) {
        self.waits.push((instrument, buy, rule, order, now + Duration::from_secs(90)));
    }

    /// The order just sent was refused: nothing will come of it.
    pub fn forget_expected(&mut self) {
        self.waits.clear();
    }

    pub fn is_idle(&self) -> bool {
        self.pos.is_empty() && self.ord.is_empty() && self.waits.is_empty()
    }

    /// The account as just read: rules find their positions, and those of closed positions go.
    pub fn on_snapshot(&mut self, account: &str, sn: &Snapshot, now: Instant) {
        if self.account != account {
            *self = AutoStops { account: account.to_string(), ..Default::default() };
        }
        self.waits.retain(|w| w.4 > now);
        for o in sn.orders.iter().filter(|o| !self.seen_ord.contains(&o.id)) {
            if let Some(k) = self.waits.iter().position(|w| w.3 && w.0 == o.instrument && w.1 == o.buy) {
                let w = self.waits.remove(k);
                self.ord.insert(o.id.clone(), (o.instrument.clone(), o.buy, w.2));
            }
        }
        let mut gone: Vec<String> = self.ord.keys().filter(|id| !sn.orders.iter().any(|o| &o.id == *id)).cloned().collect();
        for p in sn.positions.iter().filter(|p| !self.seen_pos.contains(&p.id)) {
            if self.pos.contains_key(&p.id) {
                continue;
            }
            if let Some(k) = self.waits.iter().position(|w| !w.3 && w.0 == p.instrument && w.1 == p.buy) {
                self.pos.insert(p.id.clone(), self.waits.remove(k).2);
            } else if let Some(k) = gone.iter().position(|id| self.ord.get(id).map(|x| x.0 == p.instrument && x.1 == p.buy).unwrap_or(false)) {
                // a waiting order that is gone while a position of its kind appeared: it filled
                if let Some(x) = self.ord.remove(&gone.remove(k)) {
                    self.pos.insert(p.id.clone(), x.2);
                }
            }
        }
        // a cancelled order takes its rule with it; so does a closed position
        for id in gone {
            self.ord.remove(&id);
        }
        self.pos.retain(|id, _| sn.positions.iter().any(|p| &p.id == id));
        self.seen_pos = sn.positions.iter().map(|p| p.id.clone()).collect();
        self.seen_ord = sn.orders.iter().map(|o| o.id.clone()).collect();
    }

    pub fn to_json(&self) -> serde_json::Value {
        let pos: serde_json::Map<String, serde_json::Value> = self.pos.iter().map(|(k, r)| (k.clone(), crate::trade::rule_json(&Some(*r)))).collect();
        let ord: serde_json::Map<String, serde_json::Value> = self.ord.iter().map(|(k, x)| (k.clone(), serde_json::json!([x.0, x.1, crate::trade::rule_json(&Some(x.2))]))).collect();
        serde_json::json!({"account": self.account, "pos": pos, "ord": ord})
    }

    pub fn from_json(v: &serde_json::Value) -> AutoStops {
        let mut a = AutoStops { account: v["account"].as_str().unwrap_or("").to_string(), ..Default::default() };
        for (k, r) in v["pos"].as_object().into_iter().flatten() {
            if let Some(r) = crate::trade::rule_of(r) {
                a.pos.insert(k.clone(), r);
            }
        }
        for (k, x) in v["ord"].as_object().into_iter().flatten() {
            if let (Some(i), Some(b), Some(r)) = (x[0].as_str(), x[1].as_bool(), crate::trade::rule_of(&x[2])) {
                a.ord.insert(k.clone(), (i.to_string(), b, r));
            }
        }
        a
    }
}

/// A limit or stop order waiting to be filled.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExOrder {
    pub id: String,
    pub instrument: String,
    pub buy: bool,
    /// A stop order; otherwise a limit.
    pub stop: bool,
    pub volume: f64,
    pub price: f64,
    pub sl: Option<f64>,
    pub tp: Option<f64>,
}

fn dec(x: &serde_json::Value) -> Option<f64> {
    x.as_str().and_then(|s| s.trim().parse::<f64>().ok()).or_else(|| x.as_f64())
}

fn id_of(x: &serde_json::Value) -> String {
    x.as_str().map(|s| s.to_string()).or_else(|| x.as_u64().map(|n| n.to_string())).unwrap_or_default()
}

/// Account state and open positions. A position's stop and target live in a separate `sltp`
/// order that names the position; they are attached here.
pub fn parse_snapshot(v: &serde_json::Value) -> Snapshot {
    let v = if v["payload"].is_object() { &v["payload"] } else { v };
    let st = &v["account_state"];
    // "buy" / "BUY", under "direction" or "side"
    // a row whose side cannot be read is left out: guessing would show a long as a short
    let is_buy = |x: &serde_json::Value| x["direction"].as_str().or(x["side"].as_str()).and_then(|s| if s.eq_ignore_ascii_case("buy") || s.eq_ignore_ascii_case("long") { Some(true) } else if s.eq_ignore_ascii_case("sell") || s.eq_ignore_ascii_case("short") { Some(false) } else { None });
    let mut out = Snapshot { balance: dec(&st["balance"]).unwrap_or(0.0), equity: dec(&st["equity"]).unwrap_or(0.0), used_margin: dec(&st["used_margin"]).unwrap_or(0.0), ..Default::default() };
    for p in v["positions"].as_array().into_iter().flatten() {
        if p["state"].as_str().unwrap_or("open") != "open" {
            continue;
        }
        out.positions.push(ExPosition {
            id: id_of(&p["position_id"]),
            instrument: p["instrument"].as_str().unwrap_or("").to_string(),
            buy: match is_buy(p) {
                Some(b) => b,
                None => continue,
            },
            volume: dec(&p["volume"]).unwrap_or(0.0),
            open_price: dec(&p["open_price"]).unwrap_or(0.0),
            sl: None,
            tp: None,
            sltp_order: None,
            commission: dec(&p["commission"]).unwrap_or(0.0),
            swap: dec(&p["swap"]).unwrap_or(0.0),
        });
    }
    for o in v["orders"].as_array().into_iter().flatten() {
        let active = matches!(o["state"].as_str(), Some("placed") | Some("pending_new") | None);
        if !active {
            continue;
        }
        if o["order_type"].as_str() == Some("sltp") {
            let pid = id_of(&o["position_id"]);
            if let Some(p) = out.positions.iter_mut().find(|p| p.id == pid) {
                p.sltp_order = Some(id_of(&o["order_id"])).filter(|x| !x.is_empty()).or(p.sltp_order.take());
                p.sl = dec(&o["stop_loss_price"]).filter(|x| *x > 0.0).or(p.sl);
                p.tp = dec(&o["take_profit_price"]).filter(|x| *x > 0.0).or(p.tp);
            }
        } else {
            out.pending += 1;
            if matches!(o["order_type"].as_str(), Some("limit") | Some("stop")) {
                out.orders.push(ExOrder {
                    id: id_of(&o["order_id"]),
                    instrument: o["instrument"].as_str().unwrap_or("").to_string(),
                    buy: match is_buy(o) {
                        Some(b) => b,
                        None => continue,
                    },
                    stop: o["order_type"].as_str() == Some("stop"),
                    volume: dec(&o["volume"]).unwrap_or(0.0),
                    price: dec(&o["price"]).unwrap_or(0.0),
                    sl: dec(&o["stop_loss_price"]).filter(|x| *x > 0.0),
                    tp: dec(&o["take_profit_price"]).filter(|x| *x > 0.0),
                });
            }
        }
    }
    out
}

pub fn snapshot(c: &Creds, access_point: &str) -> Result<Snapshot, String> {
    get(c, access_point, &format!("/v1/trading/accounts/{}/snapshot", encode_query(&c.account))).map(|v| parse_snapshot(&v))
}

/// What the account allows for one instrument.
#[derive(Clone, Debug, PartialEq)]
pub struct Conditions {
    /// Instant execution: the request must carry a price.
    pub instant: bool,
    pub digits: usize,
    pub volume_min: f64,
    pub volume_max: f64,
    pub volume_step: f64,
}

pub fn parse_conditions(v: &serde_json::Value) -> Conditions {
    Conditions {
        instant: v["exec_mode"].as_str() == Some("instant"),
        digits: v["point_digits"].as_u64().or_else(|| v["point_digits"].as_str().and_then(|s| s.parse().ok())).unwrap_or(5) as usize,
        volume_min: dec(&v["volume_min"]).unwrap_or(0.01),
        volume_max: dec(&v["volume_max"]).unwrap_or(1000.0),
        volume_step: dec(&v["volume_step"]).filter(|x| *x > 0.0).unwrap_or(0.01),
    }
}

/// The volume as the API wants it: at least the minimum, a whole number of steps above it,
/// written with the step's number of decimals. Too small or too large is an error, not a guess.
pub fn volume_string(lots: f64, cond: &Conditions) -> Result<String, String> {
    if !(lots > 0.0) || !lots.is_finite() {
        return Err("volume must be above zero".into());
    }
    if lots < cond.volume_min - 1e-9 {
        return Err(format!("the smallest volume for this instrument is {}", cond.volume_min));
    }
    if lots > cond.volume_max + 1e-9 {
        return Err(format!("the largest volume for this instrument is {}", cond.volume_max));
    }
    let steps = ((lots - cond.volume_min) / cond.volume_step + 1e-6).floor();
    let v = cond.volume_min + steps * cond.volume_step;
    let decimals = (0..=8).find(|d| ((cond.volume_step * 10f64.powi(*d)).round() - cond.volume_step * 10f64.powi(*d)).abs() < 1e-9).unwrap_or(2) as usize;
    Ok(format!("{:.*}", decimals, v))
}

/// The JSON body of a market order.
pub fn order_body(symbol: &str, buy: bool, volume: &str, sl: Option<f64>, tp: Option<f64>, price: Option<f64>, digits: usize) -> String {
    let mut m = serde_json::Map::new();
    m.insert("instrument".into(), symbol.into());
    m.insert("side".into(), if buy { "buy" } else { "sell" }.into());
    m.insert("volume".into(), volume.into());
    if let Some(p) = price {
        m.insert("price".into(), format!("{:.*}", digits, p).into());
        // instant execution: accept up to 30 points of slippage instead of a requote
        m.insert("deviation".into(), "30".into());
    }
    if let Some(x) = sl {
        m.insert("stop_loss_price".into(), format!("{:.*}", digits, x).into());
    }
    if let Some(x) = tp {
        m.insert("take_profit_price".into(), format!("{:.*}", digits, x).into());
    }
    m.insert("comment".into(), "rdrflow".into());
    serde_json::Value::Object(m).to_string()
}

/// Waits for the final word on an accepted request (it is processed after the acknowledgement).
fn await_operation(c: &Creds, access_point: &str, ack: &serde_json::Value) -> Result<String, String> {
    let op = id_of(&ack["operation_id"]);
    if op.is_empty() {
        return Ok("accepted".into());
    }
    let path = format!("/v1/trading/accounts/{}/operations/{}", encode_query(&c.account), encode_query(&op));
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(12) {
        std::thread::sleep(Duration::from_millis(450));
        if let Ok(v) = get(c, access_point, &path) {
            match v["status"].as_str().map(|s| s.to_lowercase()).as_deref() {
                Some("confirmed") => return Ok("confirmed".into()),
                Some(s @ ("rejected" | "failed" | "cancelled" | "canceled" | "expired" | "error")) => return Err(format!("{} by Exness: {}", if s == "rejected" || s == "failed" { "refused" } else { s }, plain(v["error_message"].as_str().unwrap_or("no reason given")))),
                _ => {}
            }
        }
    }
    Ok("accepted, not confirmed yet: check the positions list".into())
}

/// Sends one market order and waits for its outcome. `bid` / `ask` are used only for instant
/// execution, where the request has to name a price.
#[allow(clippy::too_many_arguments)]
pub fn open_position(c: &Creds, access_point: &str, symbol: &str, buy: bool, lots: f64, sl: Option<f64>, tp: Option<f64>, bid: f64, ask: f64) -> Result<String, String> {
    let cond = parse_conditions(&get(c, access_point, &format!("/v1/configuration/accounts/{}/instruments/{}/conditions", encode_query(&c.account), encode_query(symbol)))?);
    let volume = volume_string(lots, &cond)?;
    let price = cond.instant.then_some(if buy { ask } else { bid });
    let body = order_body(symbol, buy, &volume, sl, tp, price, cond.digits);
    let ack = mutate(c, access_point, "POST", &format!("/v1/trading/accounts/{}/positions", encode_query(&c.account)), &body)?;
    await_operation(c, access_point, &ack).map(|s| format!("{} {} {}: {}", if buy { "Buy" } else { "Sell" }, volume, symbol, s))
}

/// What to send so that a position ends up with exactly this stop and target:
/// (method, path after the account, body). `None` when nothing changes.
pub fn protection_request(pos: &ExPosition, sl: Option<f64>, tp: Option<f64>, digits: usize) -> Option<(&'static str, String, String)> {
    let px = |x: f64| format!("{:.*}", digits, x);
    let mut m = serde_json::Map::new();
    match &pos.sltp_order {
        None => {
            if sl.is_none() && tp.is_none() {
                return None;
            }
            m.insert("position_id".into(), pos.id.clone().into());
            m.insert("type".into(), "sltp".into());
            if let Some(x) = sl {
                m.insert("stop_loss_price".into(), px(x).into());
            }
            if let Some(x) = tp {
                m.insert("take_profit_price".into(), px(x).into());
            }
            m.insert("comment".into(), "rdrflow".into());
            Some(("POST", "/orders".into(), serde_json::Value::Object(m).to_string()))
        }
        Some(order) => {
            let path = format!("/orders/{}", encode_query(order));
            if sl.is_none() && tp.is_none() {
                return Some(("DELETE", path, String::new()));
            }
            // only what changed is sent; null removes a level
            for (name, old, new) in [("stop_loss_price", pos.sl, sl), ("take_profit_price", pos.tp, tp)] {
                if old.map(px) != new.map(px) {
                    m.insert(name.into(), new.map(|x| px(x).into()).unwrap_or(serde_json::Value::Null));
                }
            }
            if m.is_empty() {
                return None;
            }
            Some(("PATCH", path, serde_json::Value::Object(m).to_string()))
        }
    }
}

/// Sets, moves or removes the stop and target of an open position.
pub fn set_protection(c: &Creds, access_point: &str, pos: &ExPosition, sl: Option<f64>, tp: Option<f64>) -> Result<String, String> {
    let account = encode_query(&c.account);
    let cond = parse_conditions(&get(c, access_point, &format!("/v1/configuration/accounts/{}/instruments/{}/conditions", account, encode_query(&pos.instrument)))?);
    let Some((method, path, body)) = protection_request(pos, sl, tp, cond.digits) else { return Ok("Stop and target are already there".into()) };
    let ack = mutate(c, access_point, method, &format!("/v1/trading/accounts/{}{}", account, path), &body)?;
    await_operation(c, access_point, &ack).map(|s| format!("Stop / target of {} position {}: {}", pos.instrument, pos.id, s))
}

/// Closes one whole position at market.
pub fn close_position(c: &Creds, access_point: &str, position_id: &str, part: Option<(String, f64)>) -> Result<String, String> {
    let account = encode_query(&c.account);
    let mut path = format!("/v1/trading/accounts/{}/positions/{}", account, encode_query(position_id));
    let mut what = "Close position".to_string();
    // a part of the position: the volume goes in the query, by the instrument's volume rules
    if let Some((instrument, lots)) = part {
        let cond = parse_conditions(&get(c, access_point, &format!("/v1/configuration/accounts/{}/instruments/{}/conditions", account, encode_query(&instrument)))?);
        let volume = volume_string(lots, &cond)?;
        path += &format!("?volume={}", volume);
        what = format!("Close {} of position", volume);
    }
    let ack = mutate(c, access_point, "DELETE", &path, "")?;
    await_operation(c, access_point, &ack).map(|s| format!("{} {}: {}", what, position_id, s))
}

/// The JSON body of a limit or stop order.
#[allow(clippy::too_many_arguments)]
pub fn pending_body(symbol: &str, buy: bool, stop: bool, volume: &str, price: f64, sl: Option<f64>, tp: Option<f64>, digits: usize) -> String {
    let mut m = serde_json::Map::new();
    m.insert("instrument".into(), symbol.into());
    m.insert("side".into(), if buy { "buy" } else { "sell" }.into());
    m.insert("type".into(), if stop { "stop" } else { "limit" }.into());
    m.insert("volume".into(), volume.into());
    m.insert("price".into(), format!("{:.*}", digits, price).into());
    if let Some(x) = sl {
        m.insert("stop_loss_price".into(), format!("{:.*}", digits, x).into());
    }
    if let Some(x) = tp {
        m.insert("take_profit_price".into(), format!("{:.*}", digits, x).into());
    }
    m.insert("comment".into(), "rdrflow".into());
    serde_json::Value::Object(m).to_string()
}

fn conditions_of(c: &Creds, access_point: &str, instrument: &str) -> Result<Conditions, String> {
    get(c, access_point, &format!("/v1/configuration/accounts/{}/instruments/{}/conditions", encode_query(&c.account), encode_query(instrument))).map(|v| parse_conditions(&v))
}

/// Places a limit or stop order that waits for its price.
#[allow(clippy::too_many_arguments)]
pub fn place_pending(c: &Creds, access_point: &str, symbol: &str, buy: bool, stop: bool, lots: f64, price: f64, sl: Option<f64>, tp: Option<f64>) -> Result<String, String> {
    let cond = conditions_of(c, access_point, symbol)?;
    let volume = volume_string(lots, &cond)?;
    let body = pending_body(symbol, buy, stop, &volume, price, sl, tp, cond.digits);
    let ack = mutate(c, access_point, "POST", &format!("/v1/trading/accounts/{}/orders", encode_query(&c.account)), &body)?;
    await_operation(c, access_point, &ack).map(|s| format!("{} {} {} {} at {:.*}: {}", if buy { "Buy" } else { "Sell" }, if stop { "stop" } else { "limit" }, volume, symbol, cond.digits, price, s))
}

/// Moves a waiting order to another price.
pub fn move_order(c: &Creds, access_point: &str, instrument: &str, order_id: &str, price: f64) -> Result<String, String> {
    let cond = conditions_of(c, access_point, instrument)?;
    let body = serde_json::json!({ "price": format!("{:.*}", cond.digits, price) }).to_string();
    let ack = mutate(c, access_point, "PATCH", &format!("/v1/trading/accounts/{}/orders/{}", encode_query(&c.account), encode_query(order_id)), &body)?;
    await_operation(c, access_point, &ack).map(|s| format!("Order {} moved to {:.*}: {}", order_id, cond.digits, price, s))
}

/// Cancels a waiting order.
pub fn cancel_order(c: &Creds, access_point: &str, order_id: &str) -> Result<String, String> {
    let ack = mutate(c, access_point, "DELETE", &format!("/v1/trading/accounts/{}/orders/{}", encode_query(&c.account), encode_query(order_id)), "")?;
    await_operation(c, access_point, &ack).map(|s| format!("Cancel order {}: {}", order_id, s))
}

#[cfg(test)]
mod tests {
    #[test]
    fn older_hours_go_in_front_without_doubles() {
        let bar = |t: i64| crate::data::Bar { t, o: 1.0, h: 1.0, l: 1.0, c: t as f64, v: 0.0, delta: 0.0, delta_is_real: false };
        let old = vec![bar(0), bar(3600), bar(7200), bar(10800)];
        let newest = vec![bar(7200), bar(10800), bar(14400)];
        let all = super::join_older(old, newest);
        assert_eq!(all.iter().map(|b| b.t).collect::<Vec<_>>(), vec![0, 3600, 7200, 10800, 14400]);
        assert!(super::join_older(Vec::new(), vec![bar(5)]).len() == 1);
        // the bars in front are counted by time: the view moves right by that many
        assert_eq!(crate::feeds::bars_in_front(Some(7200), &all), 2);
        assert_eq!(crate::feeds::bars_in_front(None, &all), 0);
    }

    #[test]
    fn scrolling_back_moves_the_start_of_the_history() {
        use crate::data::Timeframe;
        let now = 1_795_000_000;
        // hours: two years, then a year more per step
        let h0 = super::older_start(Timeframe::H1, now, 0).unwrap();
        let h2 = super::older_start(Timeframe::H1, now, 2).unwrap();
        assert_eq!((now - h0) / 86400, 730);
        assert_eq!((h0 - h2) / 86400, 730);
        // the other charts ask for nothing older until they are scrolled back
        assert!(super::older_start(Timeframe::M5, now, 0).is_none());
        assert_eq!((now - super::older_start(Timeframe::M5, now, 1).unwrap()) / 300, 2300);
    }

    use super::*;

    /// A position whose side cannot be read is left out, never shown as a sell.
    #[test]
    fn a_row_without_a_readable_side_is_skipped() {
        let v = serde_json::json!({"account_state": {"balance": "100"}, "positions": [
            {"position_id": 1, "instrument": "XAUUSD", "direction": "BUY", "volume": "0.01", "open_price": "3900"},
            {"position_id": 2, "instrument": "XAUUSD", "side": "sell", "volume": "0.01", "open_price": "3900"},
            {"position_id": 3, "instrument": "XAUUSD", "volume": "0.01", "open_price": "3900"},
            {"position_id": 4, "instrument": "XAUUSD", "direction": "sideways", "volume": "0.01", "open_price": "3900"}
        ]});
        let s = parse_snapshot(&v);
        assert_eq!(s.positions.len(), 2);
        assert!(s.positions[0].buy && !s.positions[1].buy);
    }

    /// The documentation's own test vector (RFC 8032 test key 1).
    #[test]
    fn signature_matches_the_documented_vector() {
        let seed_hex = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
        let mut seed = [0u8; 32];
        for (i, b) in seed.iter_mut().enumerate() {
            *b = u8::from_str_radix(&seed_hex[i * 2..i * 2 + 2], 16).unwrap();
        }
        let (data, sig) = sign("exnsk-synthetic-example", &seed, "GET", "/v1/trading/access-point?account_id=123456", b"", "", 1773656070123);
        let payload = String::from_utf8(B64.decode(&data).unwrap()).unwrap();
        assert_eq!(
            payload,
            r#"{"api_key":"exnsk-synthetic-example","idempotency_key":"","timestamp":1773656070123,"sign_version":1,"method":"GET","path":"/v1/trading/access-point?account_id=123456","body_hash":"47DEQpj8HBSa-_TImW-5JCeuQeRkm5NMpJWZG3hSuFU"}"#
        );
        assert_eq!(sig, "l-H_Acia8YoTjKFMg-3fon3NOEX8TalNVA7c01DQ9dHb7pVBJC4y06qC-DbpETzh1KToiOprqEV6uzN3t69ICQ");
    }

    #[test]
    fn credentials_are_checked_before_anything_is_sent() {
        let key = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
        assert!(Creds::new("exnsk-x", key, "123456", "https://api.exness.com").is_ok());
        assert!(Creds::new("exnsk-x", &key[..64], "123456", "https://ap-4decef67.exness.com/").is_ok());
        assert!(Creds::new("exnsk-x", "abc", "123456", "https://api.exness.com").is_err());
        assert!(Creds::new("exnsk-x", key, "123456", "https://example.com").is_err(), "the key must only go to Exness hosts");
        assert!(Creds::new("exnsk-x", key, "123456", "https://exness.com.evil.example").is_err());
        assert!(Creds::new("exnsk-x", key, "123456", "http://api.exness.com").is_err());
        assert!(Creds::new("", key, "123456", "https://api.exness.com").is_err());
    }

    #[test]
    fn candles_ticks_and_symbols() {
        let v: serde_json::Value = serde_json::from_str(r#"{"candles":[{"time":"2026-03-16T13:00:00+00:00","open":3936.54,"high":3938.0,"low":3934.1,"close":3935.01,"volume":124},{"time":"2026-03-16T12:00:00+00:00","open":3930.1,"high":3941.25,"low":3929.88,"close":3936.54,"volume":300}]}"#).unwrap();
        let b = parse_candles(&v);
        assert_eq!(b.len(), 2);
        assert!(b[0].t < b[1].t);
        assert_eq!((b[0].o, b[0].h, b[0].l, b[0].c, b[0].v), (3930.1, 3941.25, 3929.88, 3936.54, 300.0));
        assert_eq!(b[1].t - b[0].t, 3600);
        let t = parse_tick(r#"{"instrument":"XAUUSDm","bid":3936.31,"ask":3936.77,"timestamp":"2026-03-16T12:54:30.123+00:00"}"#).unwrap();
        assert_eq!((t.0.as_str(), t.1, t.2), ("XAUUSDm", 3936.31, 3936.77));
        assert!(parse_tick(r#"{"id":"x","code":3015,"error_message":"REQUEST_RATE_LIMIT"}"#).is_none());
        let list: Vec<String> = ["EURUSDm", "XAUUSDm", "XAUEURm", "USDJPYm", "BTCUSDm"].iter().map(|s| s.to_string()).collect();
        let all = crate::data::instruments();
        let f = |c: &str| symbol_for(&list, all.iter().find(|i| i.cfd == c).unwrap());
        assert_eq!(f("XAUUSD").as_deref(), Some("XAUUSDm"));
        assert_eq!(f("EURUSD").as_deref(), Some("EURUSDm"));
        assert_eq!(f("GBPUSD"), None);
        assert_eq!(f("US500"), None);
        assert_eq!(encode_query("2026-03-16T12:00:00+00:00"), "2026-03-16T12%3A00%3A00%2B00%3A00");
    }

    #[test]
    fn snapshot_attaches_stops_to_positions() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"orders":[
                {"order_id":"1001","order_type":"limit","state":"placed","direction":"buy","instrument":"EURUSD","price":"1.0800","volume":"1.0","create_time":"2026-12-14T11:46:30+00:00"},
                {"order_id":"1002","position_id":"2001","order_type":"sltp","state":"placed","stop_loss_price":"1.0750","take_profit_price":null,"create_time":"2026-12-14T11:46:30+00:00"},
                {"order_id":"1003","position_id":"2001","order_type":"sltp","state":"cancelled","stop_loss_price":"1.0001","create_time":"2026-12-14T11:46:30+00:00"}],
              "positions":[{"position_id":"2001","direction":"buy","instrument":"EURUSD","initial_volume":"1.0","volume":"0.5","open_price":"1.0800","state":"open","commission":"-0.35","swap":"0","create_time":"2026-12-14T11:46:30+00:00"},
                           {"position_id":"2002","direction":"sell","instrument":"XAUUSD","volume":"0.01","open_price":"3936.5","state":"closed","create_time":"2026-12-14T11:46:30+00:00"}],
              "account_state":{"balance":"10000.00","equity":"10012.40","used_margin":"100.00"}}"#,
        )
        .unwrap();
        let s = parse_snapshot(&v);
        assert_eq!((s.balance, s.equity, s.used_margin, s.pending), (10000.0, 10012.4, 100.0, 1));
        assert_eq!(s.positions.len(), 1, "closed positions are left out");
        let p = &s.positions[0];
        assert_eq!((p.id.as_str(), p.buy, p.volume, p.open_price, p.sl, p.tp, p.commission), ("2001", true, 0.5, 1.08, Some(1.075), None, -0.35));
    }

    #[test]
    fn volume_and_order_body_follow_the_rules() {
        let cond = parse_conditions(&serde_json::from_str(r#"{"exec_mode":"market","point_digits":3,"volume_min":"0.01","volume_max":"200","volume_step":"0.01"}"#).unwrap());
        assert_eq!(volume_string(0.01, &cond).unwrap(), "0.01");
        assert_eq!(volume_string(0.1, &cond).unwrap(), "0.10");
        assert_eq!(volume_string(0.157, &cond).unwrap(), "0.15", "rounded down to a whole step, never up");
        assert!(volume_string(0.001, &cond).is_err());
        assert!(volume_string(500.0, &cond).is_err());
        assert!(volume_string(f64::NAN, &cond).is_err());
        let coarse = Conditions { volume_min: 0.1, volume_step: 0.1, ..cond.clone() };
        assert_eq!(volume_string(1.27, &coarse).unwrap(), "1.2");
        // market execution: no price in the request
        let b: serde_json::Value = serde_json::from_str(&order_body("XAUUSDm", true, "0.01", Some(3930.0), None, None, 3)).unwrap();
        assert_eq!(b, serde_json::json!({"instrument":"XAUUSDm","side":"buy","volume":"0.01","stop_loss_price":"3930.000","comment":"rdrflow"}));
        // instant execution: price and deviation, with exactly point_digits decimals
        let b: serde_json::Value = serde_json::from_str(&order_body("EURUSD", false, "0.10", None, Some(1.1), Some(1.108401), 5)).unwrap();
        assert_eq!((b["side"].as_str(), b["price"].as_str(), b["deviation"].as_str(), b["take_profit_price"].as_str()), (Some("sell"), Some("1.10840"), Some("30"), Some("1.10000")));
        assert!(b.get("stop_loss_price").is_none());
        assert_eq!(plain("TRADING_RULE_INSUFFICIENT_MARGIN"), "insufficient margin");
        let k = idempotency_key();
        assert!(k.len() >= 5 && k.len() <= 128 && k.chars().all(|ch| ch.is_ascii_alphanumeric() || "._~-".contains(ch)));
        assert_ne!(k, idempotency_key());
    }

    /// A signed POST must hash the exact body that is sent.
    #[test]
    fn post_signature_covers_the_body() {
        let seed = [7u8; 32];
        let (d1, s1) = sign("k", &seed, "POST", "/v1/trading/accounts/1/positions", br#"{"volume":"0.01"}"#, "idem-00001", 1);
        let (d2, s2) = sign("k", &seed, "POST", "/v1/trading/accounts/1/positions", br#"{"volume":"1.00"}"#, "idem-00001", 1);
        assert_ne!(d1, d2);
        assert_ne!(s1, s2);
        let payload = String::from_utf8(B64.decode(&d1).unwrap()).unwrap();
        assert!(payload.contains(r#""method":"POST""#) && payload.contains(r#""idempotency_key":"idem-00001""#));
    }

    #[test]
    fn stops_move_by_themselves_and_rules_find_their_positions() {
        use crate::trade::ExitRule;
        let rule = ExitRule { be_after: 3.0, be_plus: 0.2, trail_after: 5.0, trail_by: 2.0 };
        let mut pos = ExPosition { id: "7".into(), instrument: "XAUUSDm".into(), buy: true, volume: 0.01, open_price: 3936.6, sl: Some(3930.0), ..Default::default() };
        assert_eq!(auto_stop(&pos, &rule, 3938.0, 3938.3, 2), None);
        assert_eq!(auto_stop(&pos, &rule, 3939.7, 3940.0, 2), Some(3936.8));
        pos.sl = Some(3936.8);
        assert_eq!(auto_stop(&pos, &rule, 3942.0, 3942.3, 2), Some(3940.0));
        pos.sl = Some(3940.0);
        // 0.30 better is not worth a request (a fifth of 2.00 is 0.40); 0.40 is
        assert_eq!(auto_stop(&pos, &rule, 3942.3, 3942.6, 2), None);
        assert_eq!(auto_stop(&pos, &rule, 3942.4, 3942.7, 2), Some(3940.4));
        // the price coming back never moves it
        assert_eq!(auto_stop(&pos, &rule, 3941.0, 3941.3, 2), None);
        // a short without a stop gets its first one from the ask
        let short = ExPosition { id: "8".into(), instrument: "XAUUSDm".into(), buy: false, volume: 0.01, open_price: 3950.0, ..Default::default() };
        let trail = ExitRule { be_after: 0.0, be_plus: 0.0, trail_after: 0.0, trail_by: 2.0 };
        assert_eq!(auto_stop(&short, &trail, 3945.0, 3945.3, 2), Some(3947.3));

        let now = Instant::now();
        let order = |id: &str, buy: bool| ExOrder { id: id.into(), instrument: "XAUUSDm".into(), buy, ..Default::default() };
        let mut a = AutoStops::default();
        let old = ExPosition { id: "1".into(), instrument: "XAUUSDm".into(), buy: true, ..Default::default() };
        a.on_snapshot("acc", &Snapshot { positions: vec![old.clone()], ..Default::default() }, now);
        assert!(a.is_idle());
        // a market buy with a rule: the new position takes it, the old one does not
        a.expect("XAUUSDm".into(), true, rule, false, now);
        a.on_snapshot("acc", &Snapshot { positions: vec![old.clone(), pos.clone()], ..Default::default() }, now);
        assert_eq!((a.pos.len(), a.pos.get("7")), (1, Some(&rule)));
        // a waiting sell with a rule: the order holds it until it fills
        a.expect("XAUUSDm".into(), false, trail, true, now);
        a.on_snapshot("acc", &Snapshot { positions: vec![old.clone(), pos.clone()], orders: vec![order("50", false)], ..Default::default() }, now);
        assert_eq!(a.ord.len(), 1);
        a.on_snapshot("acc", &Snapshot { positions: vec![old.clone(), pos.clone(), short.clone()], ..Default::default() }, now);
        assert_eq!((a.ord.len(), a.pos.get("8")), (0, Some(&trail)));
        let kept = AutoStops::from_json(&a.to_json());
        assert_eq!((kept.account.as_str(), kept.pos.len(), kept.pos.get("7")), ("acc", 2, Some(&rule)));
        // a closed position's rule goes; another account starts empty
        a.on_snapshot("acc", &Snapshot { positions: vec![old.clone(), short.clone()], ..Default::default() }, now);
        assert_eq!(a.pos.len(), 1);
        a.on_snapshot("other", &Snapshot::default(), now);
        assert!(a.is_idle());
    }

    #[test]
    fn protection_request_sends_only_the_change() {
        let mut pos = ExPosition { id: "2001".into(), instrument: "XAUUSDm".into(), buy: true, volume: 0.01, open_price: 3936.5, ..Default::default() };
        let json = |b: &str| serde_json::from_str::<serde_json::Value>(b).unwrap();
        // nothing yet: a new SLTP order for the position
        assert_eq!(protection_request(&pos, None, None, 3), None);
        let (m, path, body) = protection_request(&pos, Some(3930.0), None, 3).unwrap();
        assert_eq!((m, path.as_str()), ("POST", "/orders"));
        assert_eq!(json(&body), serde_json::json!({"position_id":"2001","type":"sltp","stop_loss_price":"3930.000","comment":"rdrflow"}));
        // an SLTP order exists: move the stop, leave the target alone
        pos.sltp_order = Some("1002".into());
        pos.sl = Some(3930.0);
        pos.tp = Some(3950.0);
        let (m, path, body) = protection_request(&pos, Some(3933.25), Some(3950.0), 3).unwrap();
        assert_eq!((m, path.as_str()), ("PATCH", "/orders/1002"));
        assert_eq!(json(&body), serde_json::json!({"stop_loss_price":"3933.250"}));
        // remove the target only: null
        let (_, _, body) = protection_request(&pos, Some(3930.0), None, 3).unwrap();
        assert_eq!(json(&body), serde_json::json!({"take_profit_price":null}));
        // same levels: nothing to send; both gone: the order is cancelled
        assert_eq!(protection_request(&pos, Some(3930.0), Some(3950.0), 3), None);
        assert_eq!(protection_request(&pos, None, None, 3), Some(("DELETE", "/orders/1002".to_string(), String::new())));
    }

    #[test]
    fn waiting_orders_are_read_and_written() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"orders":[
                {"order_id":"1001","order_type":"limit","state":"placed","direction":"buy","instrument":"XAUUSDm","price":"3900.5","volume":"0.02","stop_loss_price":"3890","take_profit_price":null,"create_time":"2026-12-14T11:46:30+00:00"},
                {"order_id":"1004","order_type":"stop","state":"placed","direction":"sell","instrument":"XAUUSDm","price":"3880","volume":"0.01","create_time":"2026-12-14T11:46:30+00:00"},
                {"order_id":"1005","order_type":"limit","state":"cancelled","direction":"buy","instrument":"XAUUSDm","price":"1","volume":"0.01","create_time":"2026-12-14T11:46:30+00:00"}],
              "positions":[],"account_state":{"balance":"1","equity":"1","used_margin":"0"}}"#,
        )
        .unwrap();
        let s = parse_snapshot(&v);
        assert_eq!(s.orders.len(), 2);
        assert_eq!(s.orders[0], ExOrder { id: "1001".into(), instrument: "XAUUSDm".into(), buy: true, stop: false, volume: 0.02, price: 3900.5, sl: Some(3890.0), tp: None });
        assert!(s.orders[1].stop && !s.orders[1].buy);
        let b: serde_json::Value = serde_json::from_str(&pending_body("XAUUSDm", false, true, "0.01", 3880.0, None, Some(3860.0), 3)).unwrap();
        assert_eq!(b, serde_json::json!({"instrument":"XAUUSDm","side":"sell","type":"stop","volume":"0.01","price":"3880.000","take_profit_price":"3860.000","comment":"rdrflow"}));
    }
}
