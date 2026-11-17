//! Binance public market data: volume, delta and prints for crypto, around the clock.
//!
//! The CME bitcoin future is shut from Friday evening to Sunday evening while the CFD keeps
//! trading. Binance never closes, needs no key for market data, and its candles carry the
//! taker-buy volume, so the delta of every bar is real. The perpetual future is asked first
//! (most of the volume is there); where it cannot be reached, the spot market answers.

use crate::data::{resample, Bar, Instrument, Timeframe, Trade};
use crate::feeds::FutPack;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Prices are kept on this grid (the perpetual's own tick).
pub const TICK: f64 = 0.1;

/// The market the last successful load came from; the live stream follows it.
static MARKET: AtomicUsize = AtomicUsize::new(0);

/// What the live stream reports.
pub enum Live {
    /// Ok(text) once prints arrive, Err(text) while it reconnects.
    State(Result<String, String>),
    Trades(&'static str, Vec<Trade>),
    /// The best levels of the book, whole: (price, size) bids and asks.
    Book(&'static str, Vec<(f64, f64)>, Vec<(f64, f64)>),
}

/// The Binance symbol that stands for an instrument's future.
pub fn symbol_for(inst: &Instrument) -> Option<&'static str> {
    match inst.cfd {
        "BTCUSD" => Some("BTCUSDT"),
        _ => None,
    }
}

/// A symbol of this source (the name its live state is kept under).
pub fn is_symbol(s: &str) -> bool {
    s == "BTCUSDT"
}

/// (address of the REST API, what it is called in the note, most candles per request).
const MARKETS: [(&str, &str, usize); 2] = [("https://fapi.binance.com/fapi/v1", "perpetual future", 1500), ("https://data-api.binance.vision/api/v3", "spot", 1000)];

fn interval(tf: Timeframe) -> &'static str {
    match tf {
        Timeframe::M1 => "1m",
        Timeframe::M5 => "5m",
        Timeframe::M15 => "15m",
        Timeframe::M30 => "30m",
        Timeframe::H1 => "1h",
        Timeframe::H4 => "4h",
        Timeframe::D1 => "1d",
        Timeframe::W1 => "1w",
    }
}

/// Finer candles that spread a bar's volume over its prices.
fn fine_interval(tf: Timeframe) -> Option<&'static str> {
    match tf {
        Timeframe::M1 => None,
        Timeframe::M5 | Timeframe::M15 | Timeframe::M30 => Some("1m"),
        Timeframe::H1 | Timeframe::H4 => Some("5m"),
        Timeframe::D1 | Timeframe::W1 => Some("1h"),
    }
}

fn num(v: &serde_json::Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).filter(|x| x.is_finite())
}

/// Candle rows: open time (ms), open, high, low, close, volume, …, taker-buy volume at [9].
pub fn parse_klines(v: &serde_json::Value) -> Vec<Bar> {
    let mut out = Vec::new();
    for row in v.as_array().into_iter().flatten() {
        let (Some(t), Some(o), Some(h), Some(l), Some(c), Some(vol)) = (row[0].as_i64(), num(&row[1]), num(&row[2]), num(&row[3]), num(&row[4]), num(&row[5])) else { continue };
        if !(o > 0.0 && h > 0.0 && l > 0.0 && c > 0.0) {
            continue;
        }
        // what buyers took less what sellers took
        let bought = num(&row[9]).unwrap_or(vol / 2.0);
        out.push(Bar { t: t / 1000, o, h, l, c, v: vol, delta: 2.0 * bought - vol, delta_is_real: row[9].is_string() || row[9].is_number() });
    }
    out
}

/// Aggregated prints: (id, trade). `m` says the buyer was the resting side, so it was a sell.
pub fn parse_trades(v: &serde_json::Value) -> Vec<(i64, Trade)> {
    let mut out = Vec::new();
    for x in v.as_array().into_iter().flatten() {
        let (Some(id), Some(price), Some(size), Some(t), Some(maker)) = (x["a"].as_i64(), num(&x["p"]), num(&x["q"]), x["T"].as_i64(), x["m"].as_bool()) else { continue };
        if price > 0.0 && size > 0.0 {
            out.push((id, Trade { t: t / 1000, price, size, buy: !maker }));
        }
    }
    out
}

/// One message of the combined stream: a print or the top of the book.
pub enum Frame {
    Trade(Trade),
    Book(Vec<(f64, f64)>, Vec<(f64, f64)>),
    Other,
}

pub fn parse_frame(text: &str) -> Frame {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return Frame::Other };
    let d = if v["data"].is_object() { &v["data"] } else { &v };
    if d["e"].as_str() == Some("aggTrade") {
        return match (num(&d["p"]), num(&d["q"]), d["T"].as_i64(), d["m"].as_bool()) {
            (Some(price), Some(size), Some(t), Some(maker)) if price > 0.0 && size > 0.0 => Frame::Trade(Trade { t: t / 1000, price, size, buy: !maker }),
            _ => Frame::Other,
        };
    }
    // the future names the sides "b" / "a", the spot market "bids" / "asks"
    let side = |short: &str, long: &str| -> Option<Vec<(f64, f64)>> {
        let rows = d[short].as_array().or(d[long].as_array())?;
        Some(rows.iter().filter_map(|r| Some((num(&r[0])?, num(&r[1])?))).filter(|x| x.0 > 0.0 && x.1 > 0.0).collect())
    };
    match (side("b", "bids"), side("a", "asks")) {
        (Some(b), Some(a)) => Frame::Book(b, a),
        _ => Frame::Other,
    }
}

/// The address one part of the live stream is read from: part 0 carries the prints, part 1 the
/// book. The future serves them on separate addresses, the spot market on one (so its part 1
/// has nothing of its own to read).
fn stream_url(market: usize, part: usize, low: &str) -> Option<String> {
    match (market, part) {
        (0, 0) => Some(format!("wss://fstream.binance.com/market/stream?streams={}@aggTrade", low)),
        (0, _) => Some(format!("wss://fstream.binance.com/public/stream?streams={}@depth20@500ms", low)),
        (_, 0) => Some(format!("wss://data-stream.binance.vision/stream?streams={}@aggTrade/{}@depth20@1000ms", low, low)),
        _ => None,
    }
}

/// Keeps the live stream of `symbol` running until `stop` is set: every print, and the best
/// twenty levels of the book twice a second.
pub fn stream(symbol: &'static str, stop: &AtomicBool, tx: &Sender<crate::feeds::FeedMsg>) {
    let book = tx.clone();
    std::thread::scope(|s| {
        s.spawn(move || feed(symbol, 1, stop, &book));
        feed(symbol, 0, stop, tx);
    });
}

fn feed(symbol: &'static str, part: usize, stop: &AtomicBool, tx: &Sender<crate::feeds::FeedMsg>) {
    use crate::feeds::FeedMsg;
    let say = |m: Live| tx.send(FeedMsg::Binance(m)).is_ok();
    let pause = |secs: u64| {
        let until = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < until && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    let low = symbol.to_lowercase();
    let mut failures = 0u32;
    while !stop.load(Ordering::Relaxed) {
        let k = MARKET.load(Ordering::Relaxed).min(MARKETS.len() - 1);
        let Some(url) = stream_url(k, part, &low) else {
            pause(2);
            continue;
        };
        match crate::rithmic::open_ws(&url) {
            Ok(mut ws) => {
                crate::rithmic::set_read_timeout(&ws, Duration::from_millis(250));
                let (mut batch, mut sent, mut seen, mut last) = (Vec::new(), Instant::now(), false, Instant::now());
                loop {
                    if stop.load(Ordering::Relaxed) {
                        let _ = ws.close(None);
                        return;
                    }
                    // the market the bars come from has changed: follow it
                    if MARKET.load(Ordering::Relaxed).min(MARKETS.len() - 1) != k {
                        let _ = ws.close(None);
                        failures = 0;
                        break;
                    }
                    match ws.read() {
                        Ok(tungstenite::Message::Text(text)) => {
                            last = Instant::now();
                            match parse_frame(&text) {
                                Frame::Trade(t) => batch.push(t),
                                Frame::Book(b, a) => {
                                    if !say(Live::Book(symbol, b, a)) {
                                        return;
                                    }
                                }
                                Frame::Other => {}
                            }
                            if !seen {
                                seen = true;
                                failures = 0;
                                if part == 0 && !say(Live::State(Ok(format!("Live · Binance {} {}", symbol, MARKETS[k].1)))) {
                                    return;
                                }
                            }
                        }
                        Ok(tungstenite::Message::Close(_)) => break,
                        Ok(_) => {}
                        Err(e) if crate::rithmic::is_timeout(&e) => {
                            // nothing at all for a minute: the link is dead
                            if last.elapsed() > Duration::from_secs(60) {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                    // prints go on in small bundles, a few times a second
                    if !batch.is_empty() && sent.elapsed() > Duration::from_millis(150) {
                        sent = Instant::now();
                        if !say(Live::Trades(symbol, std::mem::take(&mut batch))) {
                            return;
                        }
                    }
                }
            }
            Err(_) => {}
        }
        if stop.load(Ordering::Relaxed) {
            return;
        }
        failures += 1;
        if part == 0 && failures > 1 && !say(Live::State(Err("Binance live stream dropped, reconnecting…".into()))) {
            return;
        }
        pause((3 * failures as u64).min(30));
    }
}

/// Binance asked to slow down: nothing is requested from it until this moment.
static QUIET_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

/// When the perpetual last failed and the spot market took over: it is tried again later.
static FELL_BACK: Mutex<Option<Instant>> = Mutex::new(None);

fn get(url: &str) -> Result<serde_json::Value, String> {
    const SLOW: &str = "Binance asks to slow down: try again in a few minutes";
    if QUIET_UNTIL.lock().ok().and_then(|q| *q).map(|t| Instant::now() < t).unwrap_or(false) {
        return Err(SLOW.into());
    }
    let (status, body) = crate::feeds::http_get(url)?;
    match status {
        200 => serde_json::from_slice(&body).map_err(|e| e.to_string()),
        403 | 451 => Err(format!("Binance is not available from this location (HTTP {})", status)),
        418 | 429 => {
            // 429 is a warning, 418 a ban that grows if requests keep coming
            if let Ok(mut q) = QUIET_UNTIL.lock() {
                *q = Some(Instant::now() + Duration::from_secs(if status == 418 { 900 } else { 150 }));
            }
            Err(SLOW.into())
        }
        s => Err(format!("Binance HTTP {}", s)),
    }
}

/// Prints of one market and symbol, in the order of their ids. Those from `solid` on have no
/// gaps: every print of that stretch is there, so a footprint can be built from them.
#[derive(Default)]
struct Tape {
    rows: Vec<(i64, Trade)>,
    solid: i64,
    /// When a chart last asked for this market, and whether older prints are being read for it.
    asked: Option<Instant>,
    busy: bool,
    /// Older gap-free stretches (first and last id of each, the newest last) that gaps have cut
    /// off from `solid`; reading back across a gap joins the two sides again.
    below: Vec<(i64, i64)>,
}

/// Most prints kept for one market: about an hour of a busy bitcoin market, many of a quiet one.
const DEEPEST: usize = 300_000;

static TAPE: Mutex<Option<std::collections::HashMap<String, Tape>>> = Mutex::new(None);

/// Adds the newest prints. Gives back all the prints kept and the moment the gap-free part starts.
fn remember(key: &str, fresh: Vec<(i64, Trade)>) -> (Vec<Trade>, Option<i64>) {
    let Ok(mut all) = TAPE.lock() else { return (fresh.into_iter().map(|x| x.1).collect(), None) };
    let tape = all.get_or_insert_with(Default::default).entry(key.to_string()).or_default();
    if let Some(first) = fresh.first() {
        let last = tape.rows.last().map(|x| x.0);
        // prints missed between two reads: the gap-free part starts again here
        if !matches!(last, Some(l) if first.0 <= l + 1) {
            if let Some(l) = last {
                tape.below.push((tape.solid, l));
            }
            tape.solid = first.0;
        }
        let last = last.unwrap_or(i64::MIN);
        tape.rows.extend(fresh.into_iter().filter(|x| x.0 > last));
    }
    if tape.rows.len() > DEEPEST + 50_000 {
        let cut = tape.rows.len() - DEEPEST - 50_000;
        tape.rows.drain(..cut);
    }
    let from = tape.rows.iter().find(|x| x.0 >= tape.solid).map(|x| x.1.t);
    (tape.rows.iter().map(|x| x.1).collect(), from)
}

/// Reads older prints, a thousand a request, and joins them to the gap-free part. True while
/// there is more to read.
fn backfill(key: &str, base: &str, symbol: &str, requests: usize, back_to: i64) -> bool {
    for _ in 0..requests {
        let (solid, have, oldest) = {
            let Ok(all) = TAPE.lock() else { return false };
            let Some(tape) = all.as_ref().and_then(|m| m.get(key)) else { return false };
            let k = tape.rows.partition_point(|x| x.0 < tape.solid);
            (tape.solid, tape.rows.len() - k, tape.rows.get(k).map(|x| x.1.t).unwrap_or(0))
        };
        if solid <= 1 || have == 0 || have >= DEEPEST || oldest <= back_to {
            return false;
        }
        let from = (solid - 1000).max(0);
        let Ok(v) = get(&format!("{}/aggTrades?symbol={}&fromId={}&limit=1000", base, symbol, from)) else { return false };
        let older: Vec<(i64, Trade)> = parse_trades(&v).into_iter().filter(|x| x.0 < solid).collect();
        // the page must reach the part already held, or the join would hide a gap
        if older.last().map(|x| x.0 + 1 != solid).unwrap_or(true) {
            return false;
        }
        let Ok(mut all) = TAPE.lock() else { return false };
        let Some(tape) = all.as_mut().and_then(|m| m.get_mut(key)) else { return false };
        // another reader joined this page meanwhile: go on from where it stands now
        if tape.solid != solid {
            continue;
        }
        let first = older[0].0;
        let (lo, hi) = (tape.rows.partition_point(|x| x.0 < first), tape.rows.partition_point(|x| x.0 < solid));
        tape.rows.splice(lo..hi, older);
        tape.solid = first;
        // the gap is closed: everything from the older stretch on is complete again
        while let Some(&(start, end)) = tape.below.last() {
            if tape.solid > end + 1 {
                break;
            }
            tape.solid = start;
            tape.below.pop();
        }
        drop(all);
        std::thread::sleep(Duration::from_millis(120));
    }
    true
}

/// Keeps reading older prints in the background, about forty requests a minute (a third of what
/// Binance allows for this kind of request), for as long as a chart keeps asking for this market. Each refresh of the
/// chart then shows a deeper footprint.
fn deepen(key: String, base: &'static str, symbol: &'static str, back_to: i64) {
    {
        let Ok(mut all) = TAPE.lock() else { return };
        let Some(tape) = all.as_mut().and_then(|m| m.get_mut(&key)) else { return };
        tape.asked = Some(Instant::now());
        if tape.busy {
            return;
        }
        tape.busy = true;
    }
    std::thread::spawn(move || {
        loop {
            let wanted = TAPE.lock().ok().and_then(|all| all.as_ref().and_then(|m| m.get(&key)).and_then(|t| t.asked)).map(|t| t.elapsed() < Duration::from_secs(150)).unwrap_or(false);
            if !wanted || !backfill(&key, base, symbol, 1, back_to) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1400));
        }
        if let Ok(mut all) = TAPE.lock() {
            if let Some(tape) = all.as_mut().and_then(|m| m.get_mut(&key)) {
                tape.busy = false;
            }
        }
    });
}

/// Bars, finer bars and the latest prints for one instrument and timeframe.
pub fn load(inst: &Instrument, tf: Timeframe) -> Result<FutPack, String> {
    let symbol = symbol_for(inst).ok_or("Binance has no market for this instrument")?;
    let mut why = String::new();
    let mut first = MARKET.load(Ordering::Relaxed).min(MARKETS.len() - 1);
    // the spot market stands in only while the perpetual cannot be read: try the perpetual again
    if first != 0 && FELL_BACK.lock().ok().and_then(|f| *f).map(|t| t.elapsed() > Duration::from_secs(600)).unwrap_or(true) {
        first = 0;
    }
    for k in (0..MARKETS.len()).map(|i| (first + i) % MARKETS.len()) {
        let (base, name, most) = MARKETS[k];
        let bars = match get(&format!("{}/klines?symbol={}&interval={}&limit={}", base, symbol, interval(tf), most.min(1000))) {
            Ok(v) => parse_klines(&v),
            Err(e) => {
                why = e;
                continue;
            }
        };
        if bars.is_empty() {
            why = "Binance returned no candles".into();
            continue;
        }
        let bars = resample(&bars, tf);
        let fine = match fine_interval(tf) {
            Some(iv) => get(&format!("{}/klines?symbol={}&interval={}&limit={}", base, symbol, iv, most)).map(|v| parse_klines(&v)).unwrap_or_default(),
            None => Vec::new(),
        };
        let fresh = get(&format!("{}/aggTrades?symbol={}&limit=1000", base, symbol)).map(|v| parse_trades(&v)).unwrap_or_default();
        let key = format!("{}|{}", name, symbol);
        remember(&key, fresh);
        // a footprint of small bars needs every print: the candles of this market go no finer
        // than a minute, so without prints a bar's volume can only be spread evenly
        let (requests, hours) = match tf {
            Timeframe::M1 => (15, 6),
            Timeframe::M5 => (10, 12),
            Timeframe::M15 | Timeframe::M30 => (6, 24),
            _ => (0, 0),
        };
        let back_to = bars.last().map(|b| b.t).unwrap_or(0) - hours * 3600;
        // A first stretch at once (and whatever a refresh needs to close a gap), the rest in the
        // background: a refresh of a chart that already has its history asks for nothing here.
        let (have, cut) = TAPE.lock().ok().and_then(|all| all.as_ref().and_then(|m| m.get(&key)).map(|t| (t.rows.len() - t.rows.partition_point(|x| x.0 < t.solid), !t.below.is_empty()))).unwrap_or((0, false));
        let now_requests = if have < 12_000 || cut { requests } else { 0 };
        if requests > 0 && (now_requests == 0 || backfill(&key, base, symbol, now_requests, back_to)) {
            deepen(key.clone(), base, symbol, back_to);
        }
        // reading back took a few seconds: the prints of those seconds close the history
        let newest = if now_requests > 0 { get(&format!("{}/aggTrades?symbol={}&limit=1000", base, symbol)).map(|v| parse_trades(&v)).unwrap_or_default() } else { Vec::new() };
        let (trades, solid_from) = remember(&key, newest);
        if MARKET.swap(k, Ordering::Relaxed) != k || k != 0 {
            if let Ok(mut f) = FELL_BACK.lock() {
                *f = if k == 0 { None } else { f.or(Some(Instant::now())) };
            }
        }
        return Ok(FutPack {
            bars,
            fine,
            trades,
            // bars that begin after this moment have every one of their prints
            tape_from: solid_from.map(|t| t + 1),
            symbol: symbol.to_string(),
            note: format!("Binance {} {}: real volume and delta, 24/7, live", symbol, name),
            volume_real: true,
            delta_real: true,
        });
    }
    Err(why)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads the real market: run by hand with `--ignored`.
    #[test]
    #[ignore]
    fn history_grows_deeper() {
        let btc = crate::data::instruments().into_iter().find(|i| i.cfd == "BTCUSD").unwrap();
        let a = load(&btc, Timeframe::M1).unwrap();
        std::thread::sleep(Duration::from_secs(20));
        let b = load(&btc, Timeframe::M1).unwrap();
        let now = b.bars.last().unwrap().t;
        println!("first load: {} prints, complete for the last {} min", a.trades.len(), (now - a.tape_from.unwrap()) / 60);
        println!("20 s later: {} prints, complete for the last {} min", b.trades.len(), (now - b.tape_from.unwrap()) / 60);
        assert!(b.trades.len() > a.trades.len() + 5000 && b.tape_from < a.tape_from);
    }

    #[test]
    fn candles_and_prints_are_read() {
        let k: serde_json::Value = serde_json::from_str(r#"[[1794654900000,"67226.90","67304.80","67207.00","67229.20","450.382",1794655799999,"30282447.03880",13999,"209.728","14102132.02460","0"],["bad"]]"#).unwrap();
        let b = parse_klines(&k);
        assert_eq!(b.len(), 1);
        assert_eq!((b[0].t, b[0].o, b[0].h, b[0].l, b[0].c, b[0].v), (1794654900, 67226.9, 67304.8, 67207.0, 67229.2, 450.382));
        // buyers took 209.728 of 450.382: sellers were ahead by 30.926
        assert!((b[0].delta + 30.926).abs() < 1e-9 && b[0].delta_is_real, "{}", b[0].delta);
        let t: serde_json::Value = serde_json::from_str(r#"[{"a":3521816822,"p":"67225.30","q":"0.015","f":1,"l":2,"T":1794656583607,"m":false},{"a":3521816823,"p":"67225.20","q":"0.089","f":3,"l":3,"T":1794656584037,"m":true}]"#).unwrap();
        let t = parse_trades(&t);
        assert_eq!(t.len(), 2);
        assert!(t[0].1.buy && !t[1].1.buy);
        assert_eq!((t[1].0, t[1].1.t, t[1].1.price, t[1].1.size), (3521816823, 1794656584, 67225.2, 0.089));
        // the same prints twice are kept once
        let key = "test|BTCUSDT";
        assert_eq!(remember(key, t.clone()).0.len(), 2);
        let (kept, from) = remember(key, t.clone());
        assert_eq!((kept.len(), from), (2, Some(1794656583)));
        // prints that do not follow the last one start the gap-free part again
        let mut later = t;
        later[0].0 += 100;
        later[1].0 += 100;
        later[0].1.t += 50;
        let (kept, from) = remember(key, later);
        assert_eq!((kept.len(), from), (4, Some(1794656633)));
        assert_eq!(TAPE.lock().unwrap().as_ref().unwrap()[key].below.len(), 1);
        // the live stream: a print, the future's book and the spot market's book
        assert!(matches!(parse_frame(r#"{"stream":"btcusdt@aggTrade","data":{"e":"aggTrade","a":1,"p":"67225.30","q":"0.5","T":1794656583607,"m":true}}"#), Frame::Trade(t) if !t.buy && t.size == 0.5 && t.t == 1794656583));
        assert!(matches!(parse_frame(r#"{"stream":"btcusdt@depth20@500ms","data":{"e":"depthUpdate","b":[["67225.2","1.5"],["67225.1","0"]],"a":[["67225.3","2"]]}}"#), Frame::Book(b, a) if b == vec![(67225.2, 1.5)] && a == vec![(67225.3, 2.0)]));
        assert!(matches!(parse_frame(r#"{"stream":"x","data":{"lastUpdateId":1,"bids":[["67225.20","1"]],"asks":[]}}"#), Frame::Book(b, a) if b.len() == 1 && a.is_empty()));
        assert!(matches!(parse_frame("not json"), Frame::Other));
        let gold = crate::data::instruments().into_iter().find(|i| i.cfd == "XAUUSD").unwrap();
        assert!(symbol_for(&gold).is_none());
    }
}
