//! AllTick (alltick.co): CFD candles over REST and live bid / ask over a websocket.
//!
//! Facts this client is built on (their docs, read 2026-11-12):
//! - REST `GET https://quote.alltick.co/quote-b-api/v1/kline/{url-encoded JSON}` with the token
//!   in the `X-API-Key` header; at most 500 bars per request; all bar values are strings.
//! - free plan: one request per 10 s per endpoint, 1000 a day, one websocket connection with
//!   five symbols, and at least 10 s between reconnects;
//! - websocket `wss://quote.alltick.co/quote-b-ws-api?token=…` (the token can only go in the URL
//!   here): subscribe depth with cmd 22002, quotes arrive as cmd 22999, heartbeat cmd 22000 every
//!   10 s, at least 1 s between requests, a new subscription replaces the previous one;
//! - gold is `GOLD` and silver is `Silver`; the other codes match ours.

use crate::data::{Bar, Instrument, Timeframe};
use crate::feeds::{CfdSource, FeedMsg};
use crate::rithmic::{is_timeout, open_ws, set_read_timeout};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const REST: &str = "https://quote.alltick.co/quote-b-api/v1/kline/";
const WS: &str = "wss://quote.alltick.co/quote-b-ws-api?token=";
/// Free plan: one K-line request per 10 seconds.
const KLINE_GAP: Duration = Duration::from_millis(10_500);
pub const FREE_SYMBOLS: usize = 5;

static LAST_KLINE: Mutex<Option<Instant>> = Mutex::new(None);

/// AllTick's product code for one of our CFDs.
pub fn code(inst: &Instrument) -> &'static str {
    match inst.cfd {
        "XAUUSD" => "GOLD",
        "XAGUSD" => "Silver",
        "BTCUSD" => "BTCUSDT",
        other => other,
    }
}

fn kline_type(tf: Timeframe) -> u32 {
    match tf {
        Timeframe::M1 => 1,
        Timeframe::M5 => 2,
        Timeframe::M15 => 3,
        Timeframe::M30 => 4,
        Timeframe::H1 => 5,
        Timeframe::H4 => 7,
        Timeframe::D1 => 8,
        Timeframe::W1 => 9,
    }
}

fn explain(ret: i64, msg: &str) -> String {
    match ret {
        401 => "the token was not accepted".into(),
        429 | 605 | 606 => "request limit of the plan reached — wait a little".into(),
        600 => "this instrument code is not known to AllTick".into(),
        603 | 604 => "the plan of this token does not include that instrument".into(),
        _ => format!("error {} {}", ret, msg),
    }
}

fn percent_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{:02X}", b) }).collect()
}

/// Bars from a K-line answer; `Err` carries the service's own refusal.
pub fn parse_klines(v: &serde_json::Value) -> Result<Vec<Bar>, String> {
    let ret = v["ret"].as_i64().unwrap_or(0);
    if ret != 200 {
        return Err(explain(ret, v["msg"].as_str().unwrap_or("")));
    }
    let num = |x: &serde_json::Value| x.as_str().and_then(|s| s.trim().parse::<f64>().ok()).or_else(|| x.as_f64());
    let mut out: Vec<Bar> = v["data"]["kline_list"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|k| Some(Bar { t: num(&k["timestamp"])? as i64, o: num(&k["open_price"])?, h: num(&k["high_price"])?, l: num(&k["low_price"])?, c: num(&k["close_price"])?, v: num(&k["volume"]).unwrap_or(0.0), delta: 0.0, delta_is_real: false }))
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|b| b.t);
    out.dedup_by_key(|b| b.t);
    Ok(out)
}

/// The latest 500 bars. Waits for the plan's 10-second gap between K-line requests.
pub fn candles(token: &str, inst: &Instrument, tf: Timeframe) -> Result<Vec<Bar>, String> {
    {
        let mut last = LAST_KLINE.lock().map_err(|_| "lock")?;
        if let Some(t) = *last {
            let since = t.elapsed();
            if since < KLINE_GAP {
                std::thread::sleep(KLINE_GAP - since);
            }
        }
        *last = Some(Instant::now());
    }
    let query = serde_json::json!({"trace": format!("rdrflow-{}", chrono::Utc::now().timestamp_millis()), "data": {"code": code(inst), "kline_type": kline_type(tf), "kline_timestamp_end": 0, "query_kline_num": 500, "adjust_type": 0}});
    let url = format!("{}{}", REST, percent_encode(&query.to_string()));
    let v: serde_json::Value = match crate::feeds::agent()?.get(&url).set("X-API-Key", token).call() {
        Ok(r) => r.into_json().map_err(|e| e.to_string())?,
        // limits and bad tokens may come back as an HTTP error with the same JSON body
        Err(ureq::Error::Status(code, r)) => r.into_json().unwrap_or_else(|_| serde_json::json!({"ret": code, "msg": "HTTP error"})),
        Err(e) => return Err(e.to_string()),
    };
    let mut bars = parse_klines(&v)?;
    for b in bars.iter_mut() {
        b.t = tf.bucket(b.t);
    }
    Ok(bars)
}

/// What one websocket text frame means to us.
#[derive(Debug, PartialEq)]
pub enum Frame {
    /// Depth push: code, best bid, best ask (either side may be missing), time in seconds.
    Quote(String, Option<f64>, Option<f64>, i64),
    /// A request was refused.
    Refused(i64, String),
    Other,
}

pub fn parse_frame(text: &str) -> Frame {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return Frame::Other };
    let num = |x: &serde_json::Value| x.as_str().and_then(|s| s.trim().parse::<f64>().ok()).or_else(|| x.as_f64());
    match v["cmd_id"].as_i64() {
        Some(22999) => {
            let d = &v["data"];
            let Some(code) = d["code"].as_str() else { return Frame::Other };
            let px = |side: &str| num(&d[side][0]["price"]).filter(|p| *p > 0.0);
            let t = num(&d["tick_time"]).map(|ms| (ms / 1000.0) as i64).unwrap_or(0);
            Frame::Quote(code.trim().to_string(), px("bids"), px("asks"), t)
        }
        _ => match v["ret"].as_i64() {
            Some(r) if r != 200 => Frame::Refused(r, v["msg"].as_str().unwrap_or("").to_string()),
            _ => Frame::Other,
        },
    }
}

/// Keeps the quote stream up until `stop` is set. `subs` delivers the wanted symbol list
/// (our name, AllTick code); the newest list wins.
pub fn run(token: &str, subs: Receiver<Vec<(&'static str, String)>>, stop: &AtomicBool, tx: &Sender<FeedMsg>) {
    let state = |s: Result<String, String>| {
        let _ = tx.send(FeedMsg::AllTick(s));
    };
    let mut wanted: Vec<(&'static str, String)> = Vec::new();
    let mut ever_connected = false;
    let mut seq = 0u32;
    while !stop.load(Ordering::Relaxed) {
        let mut ws = match open_ws(&format!("{}{}", WS, token)) {
            Ok(ws) => ws,
            Err(e) => {
                // never echo the URL: it carries the token
                let e = e.replace(token, "…");
                if !ever_connected {
                    return state(Err(format!("cannot open the quote stream ({})", e)));
                }
                state(Err("quote stream dropped, reconnecting…".into()));
                wait(stop, Duration::from_secs(11));
                continue;
            }
        };
        ever_connected = true;
        set_read_timeout(&ws, Duration::from_millis(500));
        let mut sent: Vec<(&'static str, String)> = Vec::new();
        let mut last_request = Instant::now() - Duration::from_secs(5);
        let mut last_beat = Instant::now();
        let mut last_quote: std::collections::HashMap<String, (Option<f64>, Option<f64>)> = Default::default();
        let mut announced = false;
        let dropped = loop {
            if stop.load(Ordering::Relaxed) {
                let _ = ws.close(None);
                return;
            }
            while let Ok(list) = subs.try_recv() {
                wanted = list;
            }
            // one request per second at most: subscription first, heartbeat otherwise
            if last_request.elapsed() > Duration::from_millis(1200) {
                let msg = if wanted != sent && !wanted.is_empty() {
                    sent = wanted.clone();
                    let list: Vec<serde_json::Value> = sent.iter().map(|s| serde_json::json!({"code": s.1, "depth_level": 1})).collect();
                    Some(serde_json::json!({"cmd_id": 22002, "seq_id": seq, "trace": format!("rdrflow-sub-{}", seq), "data": {"symbol_list": list}}))
                } else if last_beat.elapsed() > Duration::from_secs(10) {
                    last_beat = Instant::now();
                    Some(serde_json::json!({"cmd_id": 22000, "seq_id": seq, "trace": format!("rdrflow-hb-{}", seq), "data": {}}))
                } else {
                    None
                };
                if let Some(m) = msg {
                    seq = seq.wrapping_add(1);
                    last_request = Instant::now();
                    if let Err(e) = ws.send(tungstenite::Message::Text(m.to_string())) {
                        break e.to_string();
                    }
                }
            }
            match ws.read() {
                Ok(tungstenite::Message::Text(text)) => match parse_frame(&text) {
                    Frame::Quote(code, bid, ask, t) => {
                        let Some((cfd, _)) = sent.iter().find(|s| s.1 == code) else { continue };
                        let q = last_quote.entry(code).or_insert((None, None));
                        // a push may carry one side only: keep the other from before
                        *q = (bid.or(q.0), ask.or(q.1));
                        if let (Some(b), Some(a)) = *q {
                            if !announced {
                                announced = true;
                                state(Ok(format!("Connected · live quotes for {}", sent.iter().map(|s| s.0).collect::<Vec<_>>().join(", "))));
                            }
                            if tx.send(FeedMsg::Tick { src: CfdSource::AllTick, cfd, bid: b, ask: a, t }).is_err() {
                                return;
                            }
                        }
                    }
                    Frame::Refused(401, _) => return state(Err(explain(401, ""))),
                    Frame::Refused(ret, msg) => state(Err(format!("AllTick refused a request: {}", explain(ret, &msg)))),
                    Frame::Other => {
                        if !announced && !sent.is_empty() {
                            announced = true;
                            state(Ok(format!("Connected · waiting for quotes for {}", sent.iter().map(|s| s.0).collect::<Vec<_>>().join(", "))));
                        }
                    }
                },
                Ok(tungstenite::Message::Close(_)) => break "closed by the server".to_string(),
                Ok(_) => {}
                Err(e) if is_timeout(&e) => {}
                Err(e) => break e.to_string(),
            }
        };
        let _ = dropped;
        state(Err("quote stream dropped, reconnecting…".into()));
        // free plan: at least 10 s between connections
        wait(stop, Duration::from_secs(11));
    }
}

fn wait(stop: &AtomicBool, d: Duration) {
    let until = Instant::now() + d;
    while Instant::now() < until && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::instruments;

    #[test]
    fn codes_and_query_encoding() {
        let all = instruments();
        let c = |s: &str| code(all.iter().find(|i| i.cfd == s).unwrap());
        assert_eq!((c("XAUUSD"), c("XAGUSD"), c("EURUSD"), c("US500")), ("GOLD", "Silver", "EURUSD", "US500"));
        assert_eq!(percent_encode(r#"{"a":"GOLD"}"#), "%7B%22a%22%3A%22GOLD%22%7D");
    }

    #[test]
    fn klines_and_refusals() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"ret":200,"msg":"ok","trace":"t","data":{"code":"GOLD","kline_type":5,"kline_list":[
            {"timestamp":"1794481200","open_price":"3936.54","close_price":"3935.01","high_price":"3938.00","low_price":"3934.10","volume":"0","turnover":"0"},
            {"timestamp":"1794477600","open_price":"3930.10","close_price":"3936.54","high_price":"3941.25","low_price":"3929.88","volume":"0","turnover":"0"}]}}"#,
        )
        .unwrap();
        let b = parse_klines(&v).unwrap();
        assert_eq!(b.len(), 2);
        assert!(b[0].t < b[1].t, "oldest first");
        assert_eq!((b[0].o, b[0].h, b[0].l, b[0].c), (3930.10, 3941.25, 3929.88, 3936.54));
        let bad: serde_json::Value = serde_json::from_str(r#"{"ret":401,"msg":"token invalid","trace":"t"}"#).unwrap();
        assert_eq!(parse_klines(&bad).unwrap_err(), "the token was not accepted");
        let limit: serde_json::Value = serde_json::from_str(r#"{"ret":605,"msg":"too many requests"}"#).unwrap();
        assert!(parse_klines(&limit).unwrap_err().contains("limit"));
    }

    #[test]
    fn websocket_frames() {
        let q = parse_frame(r#"{"cmd_id":22999,"data":{"code":"GOLD","seq":1605509068000001,"tick_time":1794484800123,"bids":[{"price":"3936.31","volume":"0"}],"asks":[{"price":"3936.77","volume":"0"}]}}"#);
        assert_eq!(q, Frame::Quote("GOLD".into(), Some(3936.31), Some(3936.77), 1794484800));
        // time as a string and one side missing
        let q = parse_frame(r#"{"cmd_id":22999,"data":{"code":"EURUSD","seq":"1","tick_time":"1794484800123","bids":[{"price":"1.10840","volume":"0"}],"asks":[]}}"#);
        assert_eq!(q, Frame::Quote("EURUSD".into(), Some(1.1084), None, 1794484800));
        assert_eq!(parse_frame(r#"{"ret":200,"msg":"ok","cmd_id":22001,"seq_id":2,"trace":"x","data":{}}"#), Frame::Other);
        assert_eq!(parse_frame(r#"{"ret":606,"msg":"too many requests and connection will be closed","cmd_id":22003}"#), Frame::Refused(606, "too many requests and connection will be closed".into()));
    }
}
