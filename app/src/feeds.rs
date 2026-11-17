//! Data feeds. Each load runs on its own thread and answers on one channel.
//!
//! CFD prices (what the chart shows):
//!   - Dukascopy public datafeed — free CFD / spot history for FX, metals and index CFDs. It
//!     limits request rates hard (HTTP 429, then a temporary block), so requests go one at a time
//!     with a pause and finished periods are cached on disk;
//!   - OANDA v20 (a broker API, practice or live token) — history plus a live price stream;
//!   - fall-backs when it does not answer: Yahoo spot (FX only), else futures − typical basis, flagged
//!     as estimated.
//! Futures (volume, delta, profile, footprint, TPO):
//!   - free delayed bars (Yahoo continuous contracts, ~10–15 min late, delta estimated);
//!   - Rithmic (real bid/ask volume and the tape) — see `rithmic.rs`.

use crate::data::*;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum CfdSource {
    Dukascopy,
    Oanda,
    AllTick,
    Exness,
    Demo,
}

impl CfdSource {
    pub const ALL: [CfdSource; 5] = [CfdSource::Exness, CfdSource::AllTick, CfdSource::Oanda, CfdSource::Dukascopy, CfdSource::Demo];
    pub fn label(self) -> &'static str {
        match self {
            CfdSource::Dukascopy => "Dukascopy (free, history only)",
            CfdSource::Oanda => "OANDA (live)",
            CfdSource::AllTick => "AllTick (live)",
            CfdSource::Exness => "Exness (live, your broker)",
            CfdSource::Demo => "Demo (simulated)",
        }
    }
    pub fn short(self) -> &'static str {
        match self {
            CfdSource::Dukascopy => "Dukascopy",
            CfdSource::Oanda => "OANDA",
            CfdSource::AllTick => "AllTick",
            CfdSource::Exness => "Exness",
            CfdSource::Demo => "Demo",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            CfdSource::Dukascopy => "dukascopy",
            CfdSource::Oanda => "oanda",
            CfdSource::AllTick => "alltick",
            CfdSource::Exness => "exness",
            CfdSource::Demo => "demo",
        }
    }
    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|x| x.key() == s)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FutSource {
    Delayed,
    Rithmic,
    Demo,
}

impl FutSource {
    pub const ALL: [FutSource; 3] = [FutSource::Delayed, FutSource::Rithmic, FutSource::Demo];
    pub fn label(self) -> &'static str {
        match self {
            FutSource::Delayed => "Free delayed (CME via Yahoo)",
            FutSource::Rithmic => "Rithmic",
            FutSource::Demo => "Demo (simulated)",
        }
    }
    pub fn short(self) -> &'static str {
        match self {
            FutSource::Delayed => "Delayed",
            FutSource::Rithmic => "Rithmic",
            FutSource::Demo => "Demo",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            FutSource::Delayed => "delayed",
            FutSource::Rithmic => "rithmic",
            FutSource::Demo => "demo",
        }
    }
    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|x| x.key() == s)
    }
}

/// How many times a chart may ask its CFD source for an older stretch of history (see
/// `App::want_older`); 0 = the source gives nothing older than its first load.
pub fn older_steps(src: CfdSource, tf: Timeframe) -> u32 {
    match src {
        // minute charts are built from tick files, an hour each: a few more days is all that is fair to ask
        CfdSource::Dukascopy => match tf {
            Timeframe::M1 => 4,
            Timeframe::M5 | Timeframe::M15 | Timeframe::M30 => 5,
            Timeframe::H1 => 8,
            Timeframe::H4 => 10,
            Timeframe::D1 => 5,
            Timeframe::W1 => 4,
        },
        CfdSource::Exness | CfdSource::Oanda => 12,
        CfdSource::Demo => 6,
        CfdSource::AllTick => 0,
    }
}

/// How many of `new` bars are older than the first bar shown before (`old_first`).
pub fn bars_in_front(old_first: Option<i64>, new: &[Bar]) -> usize {
    old_first.map(|t| new.partition_point(|b| b.t < t)).unwrap_or(0)
}

pub struct FutPack {
    pub bars: Vec<Bar>,
    pub fine: Vec<Bar>,
    pub trades: Vec<Trade>,
    pub tape_from: Option<i64>,
    pub symbol: String,
    pub note: String,
    pub volume_real: bool,
    pub delta_real: bool,
}

pub enum FeedMsg {
    /// `estimated`: the bars are derived from delayed futures, not from a CFD source.
    Cfd { key: String, bars: Vec<Bar>, note: String, estimated: bool },
    CfdErr { key: String, msg: String },
    Fut { key: String, pack: FutPack },
    FutErr { key: String, msg: String },
    /// Live bid / ask of a CFD from the broker stream.
    Tick { src: CfdSource, cfd: &'static str, bid: f64, ask: f64, t: i64 },
    /// Exness connection progress, same meaning as `Oanda`.
    Exness(Result<String, String>),
    /// Balance, equity and open positions of the Exness account named here.
    ExnessSnapshot { account: String, res: Result<crate::exness::Snapshot, String> },
    /// The outcome of an order or a close sent to Exness.
    ExnessOrder(Result<String, String>),
    /// Where the Exness account's calls go and what it calls our instruments.
    ExnessInfo { account: String, access_point: String, symbols: Vec<(&'static str, String)> },
    /// AllTick stream progress, same meaning as `Oanda`.
    AllTick(Result<String, String>),
    /// Binance live stream: its state, prints and book.
    Binance(crate::binance::Live),
    /// Broker connection progress: Ok(text) once the stream is up, Err(text) when it failed or dropped.
    Oanda(Result<String, String>),
    /// Watchlist quote: last price and the close 24 h earlier.
    Quote { cfd: &'static str, last: f64, prev: f64 },
}

pub struct Hub {
    tx: Sender<FeedMsg>,
    pub rx: Receiver<FeedMsg>,
}

impl Default for Hub {
    fn default() -> Self {
        let (tx, rx) = channel();
        Hub { tx, rx }
    }
}

impl Hub {
    pub fn load_cfd_dukascopy(&self, key: String, inst: Instrument, tf: Timeframe, depth: u32) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let now = chrono::Utc::now().timestamp();
            let msg = match dukascopy::bars(&inst, tf, now, depth) {
                Ok(bars) if !bars.is_empty() => FeedMsg::Cfd { key, bars, note: "Dukascopy CFD (bid), free".into(), estimated: false },
                Ok(_) => cfd_fallback(key, &inst, tf, "Dukascopy returned no bars"),
                Err(e) => cfd_fallback(key, &inst, tf, &format!("Dukascopy: {}", e)),
            };
            let _ = tx.send(msg);
        });
    }

    pub fn load_cfd_oanda(&self, key: String, inst: Instrument, tf: Timeframe, live: bool, token: String, depth: u32) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let msg = match oanda::candles(live, &token, &inst, tf, depth) {
                Ok(bars) if !bars.is_empty() => FeedMsg::Cfd { key, bars, note: format!("OANDA {} (mid), {}", oanda::symbol(&inst), if live { "live account" } else { "practice account" }), estimated: false },
                Ok(_) => cfd_fallback(key, &inst, tf, "OANDA returned no candles"),
                Err(e) => cfd_fallback(key, &inst, tf, &format!("OANDA: {}", e)),
            };
            let _ = tx.send(msg);
        });
    }

    pub fn load_cfd_alltick(&self, key: String, inst: Instrument, tf: Timeframe, token: String) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let msg = match crate::alltick::candles(&token, &inst, tf) {
                Ok(bars) if !bars.is_empty() => FeedMsg::Cfd { key, bars, note: format!("AllTick {}", crate::alltick::code(&inst)), estimated: false },
                Ok(_) => cfd_fallback(key, &inst, tf, "AllTick returned no bars"),
                Err(e) => cfd_fallback(key, &inst, tf, &format!("AllTick: {}", e)),
            };
            let _ = tx.send(msg);
        });
    }

    pub fn load_cfd_exness(&self, key: String, inst: Instrument, tf: Timeframe, creds: crate::exness::Creds, access_point: String, symbol: String, depth: u32) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let msg = match crate::exness::candles(&creds, &access_point, &symbol, tf, depth) {
                Ok(bars) if !bars.is_empty() => FeedMsg::Cfd { key, bars, note: format!("Exness {} (bid), account {}", symbol, creds.account), estimated: false },
                Ok(_) => cfd_fallback(key, &inst, tf, "Exness returned no candles"),
                Err(e) => cfd_fallback(key, &inst, tf, &format!("Exness: {}", e)),
            };
            let _ = tx.send(msg);
        });
    }

    pub fn exness_snapshot(&self, creds: crate::exness::Creds, access_point: String) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = crate::exness::snapshot(&creds, &access_point);
            let _ = tx.send(FeedMsg::ExnessSnapshot { account: creds.account.clone(), res });
        });
    }

    /// Sends one market order. Called only after the person confirmed it in the trade panel.
    #[allow(clippy::too_many_arguments)]
    pub fn exness_open(&self, creds: crate::exness::Creds, access_point: String, symbol: String, buy: bool, lots: f64, sl: Option<f64>, tp: Option<f64>, bid: f64, ask: f64) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(FeedMsg::ExnessOrder(crate::exness::open_position(&creds, &access_point, &symbol, buy, lots, sl, tp, bid, ask)));
        });
    }

    /// Sets, moves or removes a position's stop / target. Called only after the person confirmed it.
    pub fn exness_protect(&self, creds: crate::exness::Creds, access_point: String, pos: crate::exness::ExPosition, sl: Option<f64>, tp: Option<f64>) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(FeedMsg::ExnessOrder(crate::exness::set_protection(&creds, &access_point, &pos, sl, tp)));
        });
    }

    /// Closes a position at market: all of it, or `part` = (instrument, lots).
    pub fn exness_close(&self, creds: crate::exness::Creds, access_point: String, position_id: String, part: Option<(String, f64)>) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(FeedMsg::ExnessOrder(crate::exness::close_position(&creds, &access_point, &position_id, part)));
        });
    }

    /// Places a limit or stop order.
    #[allow(clippy::too_many_arguments)]
    pub fn exness_place(&self, creds: crate::exness::Creds, access_point: String, symbol: String, buy: bool, stop: bool, lots: f64, price: f64, sl: Option<f64>, tp: Option<f64>) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(FeedMsg::ExnessOrder(crate::exness::place_pending(&creds, &access_point, &symbol, buy, stop, lots, price, sl, tp)));
        });
    }

    pub fn exness_move_order(&self, creds: crate::exness::Creds, access_point: String, instrument: String, order_id: String, price: f64) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(FeedMsg::ExnessOrder(crate::exness::move_order(&creds, &access_point, &instrument, &order_id, price)));
        });
    }

    pub fn exness_cancel(&self, creds: crate::exness::Creds, access_point: String, order_id: String) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(FeedMsg::ExnessOrder(crate::exness::cancel_order(&creds, &access_point, &order_id)));
        });
    }

    /// Finds the Exness access point and instruments, then streams live prices until `stop` is set.
    pub fn exness_connect(&self, creds: crate::exness::Creds, insts: Vec<Instrument>, stop: std::sync::Arc<std::sync::atomic::AtomicBool>) {
        let tx = self.tx.clone();
        std::thread::spawn(move || crate::exness::run(&creds, &insts, &stop, &tx));
    }

    /// For a source that has no series for this instrument: the delayed-futures estimate, flagged.
    pub fn load_cfd_estimate(&self, key: String, inst: Instrument, tf: Timeframe, why: String) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(cfd_fallback(key, &inst, tf, &why));
        });
    }

    /// Runs the AllTick quote stream until `stop` is set; `subs` carries the wanted symbols.
    pub fn alltick_connect(&self, token: String, subs: Receiver<Vec<(&'static str, String)>>, stop: std::sync::Arc<std::sync::atomic::AtomicBool>) {
        let tx = self.tx.clone();
        std::thread::spawn(move || crate::alltick::run(&token, subs, &stop, &tx));
    }

    /// Checks the token, finds the account and keeps the price stream running until `stop` is set.
    pub fn oanda_connect(&self, live: bool, token: String, insts: Vec<Instrument>, stop: std::sync::Arc<std::sync::atomic::AtomicBool>) {
        let tx = self.tx.clone();
        std::thread::spawn(move || oanda::run(live, &token, &insts, &stop, &tx));
    }

    /// `deep`: the chart was scrolled back, so the longest stretch the feed gives is asked for.
    pub fn load_fut_delayed(&self, key: String, inst: Instrument, tf: Timeframe, deep: bool) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(match yahoo_futures(&inst, tf, deep) {
                Ok(pack) => FeedMsg::Fut { key, pack },
                Err(msg) => FeedMsg::FutErr { key, msg },
            });
        });
    }

    /// Volume, delta and prints of a crypto instrument from Binance.
    pub fn load_fut_binance(&self, key: String, inst: Instrument, tf: Timeframe) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(match crate::binance::load(&inst, tf) {
                Ok(pack) => FeedMsg::Fut { key, pack },
                Err(msg) => FeedMsg::FutErr { key, msg },
            });
        });
    }

    /// Starts the Binance live stream of one symbol; it ends when `stop` is set.
    pub fn binance_stream(&self, symbol: &'static str, stop: std::sync::Arc<std::sync::atomic::AtomicBool>) {
        let tx = self.tx.clone();
        std::thread::spawn(move || crate::binance::stream(symbol, &stop, &tx));
    }

    /// Watchlist quotes from the free delayed feed: one small request per instrument, spaced out.
    pub fn load_watch(&self, insts: Vec<Instrument>) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            for inst in insts {
                let sym = inst.yahoo_spot.unwrap_or(inst.yahoo_fut);
                if let Ok(b) = yahoo_chart(sym, "60m", "5d") {
                    if let Some(last) = b.last() {
                        let prev = b.iter().rev().find(|x| x.t <= last.t - 86400).map(|x| x.c).unwrap_or(b[0].o);
                        // a futures quote stands in for index / metal CFDs here: take the typical basis off
                        let off = if inst.yahoo_spot.is_some() { 0.0 } else { inst.typical_basis };
                        if tx.send(FeedMsg::Quote { cfd: inst.cfd, last: last.c - off, prev: prev - off }).is_err() {
                            return;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
    }
}

/// When the CFD source fails: Yahoo spot for FX; otherwise say why and let the app derive the
/// series from futures.
fn cfd_fallback(key: String, inst: &Instrument, tf: Timeframe, why: &str) -> FeedMsg {
    if let Some(sym) = inst.yahoo_spot {
        let (iv, range, re) = yahoo_plan(tf, false);
        if let Ok(mut b) = yahoo_chart(sym, iv, range) {
            if let Some(t) = re {
                b = resample(&b, t);
            }
            if !b.is_empty() {
                return FeedMsg::Cfd { key, bars: b, note: format!("Yahoo spot FX, delayed ({})", why), estimated: false };
            }
        }
    }
    // metals and indices have no free spot series: take the delayed future and remove the
    // typical basis, so the chart is never empty while the CFD source is unavailable
    if let Ok(pack) = yahoo_futures(inst, tf, false) {
        let map = PriceMap::detect(inst.inverse, pack.bars.last().map(|b| b.c).unwrap_or(1.0), inst.base_price);
        let bars: Vec<Bar> = pack
            .bars
            .iter()
            .map(|f| {
                let c = |p: f64| map.conv(p) - inst.typical_basis;
                let (x, y) = (c(f.h), c(f.l));
                Bar { t: tf.bucket(f.t), o: c(f.o), c: c(f.c), h: x.max(y), l: x.min(y), v: 0.0, delta: 0.0, delta_is_real: false }
            })
            .collect();
        if !bars.is_empty() {
            return FeedMsg::Cfd { key, bars, note: format!("Estimated: delayed {} futures minus the typical basis ({})", inst.fut_root, why), estimated: true };
        }
    }
    FeedMsg::CfdErr { key, msg: why.to_string() }
}

// ---------------------------------------------------------------- http

/// Writes a file whole or not at all: a crash in the middle leaves the old file in place.
pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// One agent for the whole program: its connections are kept and reused, so a run of requests
/// to one server does not open (and negotiate) a new secure connection each time.
pub fn agent() -> Result<ureq::Agent, String> {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    if let Some(a) = AGENT.get() {
        return Ok(a.clone());
    }
    let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
    let made = ureq::AgentBuilder::new().tls_connector(std::sync::Arc::new(tls)).timeout_connect(Duration::from_secs(6)).timeout(Duration::from_secs(20)).build();
    Ok(AGENT.get_or_init(|| made).clone())
}

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36";

/// (status, body). A 404 is an answer, not an error (Dukascopy uses it for "no data yet").
pub(crate) fn http_get(url: &str) -> Result<(u16, Vec<u8>), String> {
    use std::io::Read;
    match agent()?.get(url).set("User-Agent", UA).call() {
        Ok(resp) => {
            let status = resp.status();
            let mut buf = Vec::new();
            resp.into_reader().take(64 << 20).read_to_end(&mut buf).map_err(|e| e.to_string())?;
            Ok((status, buf))
        }
        Err(ureq::Error::Status(code, _)) => Ok((code, Vec::new())),
        Err(e) => Err(e.to_string()),
    }
}

/// Folder for cached downloads and the workspace file.
pub fn app_dir() -> std::path::PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("HOME")).map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("rdrflow-terminal")
}

/// Downloads kept on disk are dropped when nothing has used them for this long.
pub const CACHE_KEEP_DAYS: u64 = 30;

/// Marks a cached file as used now (at most once a day), so that cleaning leaves it alone.
fn touch_cached(path: &std::path::Path) {
    let now = std::time::SystemTime::now();
    let fresh = std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| now.duration_since(t).ok()).map(|d| d.as_secs() < 86_400).unwrap_or(false);
    if !fresh {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(path) {
            let _ = f.set_modified(now);
        }
    }
}

/// Removes the files under `dir` that were last used more than `keep_days` ago, and the folders
/// this leaves empty. Returns how many files went.
pub fn clean_cache(dir: &std::path::Path, keep_days: u64) -> usize {
    let limit = std::time::Duration::from_secs(keep_days * 86_400);
    let now = std::time::SystemTime::now();
    let mut removed = 0;
    let Ok(list) = std::fs::read_dir(dir) else { return 0 };
    for e in list.flatten() {
        let path = e.path();
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            removed += clean_cache(&path, keep_days);
            // goes only when nothing is left in it
            let _ = std::fs::remove_dir(&path);
        } else if meta.modified().ok().and_then(|t| now.duration_since(t).ok()).map(|age| age > limit).unwrap_or(false) && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Cleans the download cache in the background, once per start.
pub fn clean_cache_at_start() {
    std::thread::spawn(|| {
        clean_cache(&app_dir().join("cache"), CACHE_KEEP_DAYS);
    });
}

#[cfg(test)]
mod cache_tests {
    #[test]
    fn old_cache_files_go_and_used_ones_stay() {
        let dir = std::env::temp_dir().join(format!("rdrflow-cache-test-{}", std::process::id()));
        let sub = dir.join("dukascopy");
        std::fs::create_dir_all(&sub).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86_400);
        for name in ["old.bin", "used.bin", "new.bin"] {
            std::fs::write(sub.join(name), b"x").unwrap();
        }
        for name in ["old.bin", "used.bin"] {
            std::fs::OpenOptions::new().write(true).open(sub.join(name)).unwrap().set_modified(old).unwrap();
        }
        // reading a cached file counts as using it
        super::touch_cached(&sub.join("used.bin"));
        assert_eq!(super::clean_cache(&dir, 30), 1);
        assert!(!sub.join("old.bin").exists() && sub.join("used.bin").exists() && sub.join("new.bin").exists());
        // a folder left empty goes too
        for name in ["used.bin", "new.bin"] {
            std::fs::OpenOptions::new().write(true).open(sub.join(name)).unwrap().set_modified(old).unwrap();
        }
        assert_eq!(super::clean_cache(&dir, 30), 2);
        assert!(!sub.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ---------------------------------------------------------------- Yahoo (delayed)

/// (interval, range, resample-to) for a chart timeframe. `deep`: the longest range the free feed
/// gives at that interval (7 days of minutes, 60 days of 5 to 30 minutes, 2 years of hours).
fn yahoo_plan(tf: Timeframe, deep: bool) -> (&'static str, &'static str, Option<Timeframe>) {
    if deep {
        return match tf {
            Timeframe::M1 => ("1m", "7d", None),
            Timeframe::M5 => ("5m", "60d", None),
            Timeframe::M15 => ("15m", "60d", None),
            Timeframe::M30 => ("30m", "60d", None),
            Timeframe::H1 => ("60m", "2y", None),
            Timeframe::H4 => ("60m", "2y", Some(Timeframe::H4)),
            Timeframe::D1 => ("1d", "10y", None),
            Timeframe::W1 => ("1d", "max", Some(Timeframe::W1)),
        };
    }
    match tf {
        Timeframe::M1 => ("1m", "5d", None),
        Timeframe::M5 => ("5m", "1mo", None),
        Timeframe::M15 => ("15m", "1mo", None),
        Timeframe::M30 => ("30m", "1mo", None),
        // (two years is the most the free feed gives at one hour)
        Timeframe::H1 => ("60m", "2y", None),
        Timeframe::H4 => ("60m", "6mo", Some(Timeframe::H4)),
        Timeframe::D1 => ("1d", "2y", None),
        Timeframe::W1 => ("1d", "5y", Some(Timeframe::W1)),
    }
}

/// Finer futures bars used to spread volume over price for a chart timeframe.
fn yahoo_fine_plan(tf: Timeframe) -> Option<(&'static str, &'static str)> {
    match tf {
        Timeframe::M1 => None,
        Timeframe::M5 | Timeframe::M15 | Timeframe::M30 => Some(("1m", "7d")),
        Timeframe::H1 | Timeframe::H4 => Some(("5m", "60d")),
        Timeframe::D1 | Timeframe::W1 => Some(("60m", "2y")),
    }
}

fn yahoo_futures(inst: &Instrument, tf: Timeframe, deep: bool) -> Result<FutPack, String> {
    let (iv, range, re) = yahoo_plan(tf, deep);
    let mut bars = yahoo_chart(inst.yahoo_fut, iv, range)?;
    if tf == Timeframe::D1 || tf == Timeframe::W1 {
        // daily futures bars are stamped at the session date's exchange midnight; bring them to the UTC day
        for b in bars.iter_mut() {
            b.t = Timeframe::D1.bucket(b.t + 12 * 3600);
        }
    }
    if let Some(t) = re {
        bars = resample(&bars, t);
    }
    if bars.is_empty() {
        return Err("no futures bars returned".into());
    }
    estimate_delta(&mut bars);
    let mut fine = match yahoo_fine_plan(tf) {
        Some((fiv, frange)) => yahoo_chart(inst.yahoo_fut, fiv, frange).unwrap_or_default(),
        None => Vec::new(),
    };
    estimate_delta(&mut fine);
    let volume_real = bars.iter().any(|b| b.v > 0.0);
    Ok(FutPack {
        bars,
        fine,
        trades: Vec::new(),
        tape_from: None,
        symbol: format!("{}1!", inst.fut_root),
        note: "CME continuous contract via Yahoo, ~10–15 min delayed; delta estimated from bar closes".into(),
        volume_real,
        delta_real: false,
    })
}

pub fn yahoo_chart(sym: &str, interval: &str, range: &str) -> Result<Vec<Bar>, String> {
    let url = format!("https://query1.finance.yahoo.com/v8/finance/chart/{}?interval={}&range={}", sym.replace('^', "%5E").replace('=', "%3D"), interval, range);
    let (status, body) = http_get(&url)?;
    if status != 200 {
        return Err(format!("Yahoo HTTP {}", status));
    }
    let v: serde_json::Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    let r = &v["chart"]["result"][0];
    let ts = r["timestamp"].as_array().ok_or("no timestamps")?;
    let q = &r["indicators"]["quote"][0];
    let get = |k: &str, i: usize| q[k][i].as_f64();
    let mut out = Vec::with_capacity(ts.len());
    for (i, t) in ts.iter().enumerate() {
        let (Some(o), Some(h), Some(l), Some(c)) = (get("open", i), get("high", i), get("low", i), get("close", i)) else { continue };
        // the still-forming last bar can come back flat and empty
        if h == l && get("volume", i).unwrap_or(0.0) == 0.0 && i + 1 == ts.len() {
            continue;
        }
        out.push(Bar { t: t.as_i64().unwrap_or(0), o, h, l, c, v: get("volume", i).unwrap_or(0.0), delta: 0.0, delta_is_real: false });
    }
    out.sort_by_key(|b| b.t);
    out.dedup_by_key(|b| b.t);
    Ok(out)
}

// ---------------------------------------------------------------- Dukascopy

pub mod dukascopy {
    use super::*;
    use chrono::Datelike;

    const BASE: &str = "https://datafeed.dukascopy.com/datafeed";
    /// Pause between requests; the datafeed answers bursts with 429 and then blocks the address.
    const GAP: Duration = Duration::from_millis(1100);
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    /// After a 429 or a refused connection nothing is asked again until this time.
    static BLOCKED_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

    fn throttled_get(url: &str) -> Result<(u16, Vec<u8>), String> {
        // one request at a time for the whole program
        let mut last = LAST.lock().map_err(|_| "lock")?;
        if let Some(until) = *BLOCKED_UNTIL.lock().map_err(|_| "lock")? {
            if Instant::now() < until {
                return Err("rate-limited, waiting before asking again".into());
            }
        }
        if let Some(t) = *last {
            let since = t.elapsed();
            if since < GAP {
                std::thread::sleep(GAP - since);
            }
        }
        let res = http_get(url);
        *last = Some(Instant::now());
        match &res {
            Ok((429, _)) | Ok((403, _)) => {
                *BLOCKED_UNTIL.lock().map_err(|_| "lock")? = Some(Instant::now() + Duration::from_secs(300));
                Err("rate-limited (HTTP 429)".into())
            }
            Err(_) => {
                *BLOCKED_UNTIL.lock().map_err(|_| "lock")? = Some(Instant::now() + Duration::from_secs(120));
                res
            }
            _ => res,
        }
    }

    fn cache_path(rel: &str) -> std::path::PathBuf {
        app_dir().join("cache").join("dukascopy").join(rel.replace('/', "_"))
    }

    /// Raw decompressed file, from the disk cache when `complete` (the period is over) and it is there.
    fn file(rel: &str, complete: bool) -> Result<Vec<u8>, String> {
        let path = cache_path(rel);
        if complete {
            // an empty file is not trusted: it may be an answer from a moment the server had nothing
            if let Ok(b) = std::fs::read(&path).map_err(|_| ()).and_then(|b| if b.is_empty() { Err(()) } else { Ok(b) }) {
                super::touch_cached(&path);
                return Ok(b);
            }
        }
        let (status, body) = throttled_get(&format!("{}/{}", BASE, rel))?;
        let raw = match status {
            200 if body.is_empty() => Vec::new(),
            200 => {
                let mut out = Vec::new();
                lzma_rs::lzma_decompress(&mut std::io::Cursor::new(&body), &mut out).map_err(|e| format!("bad LZMA data: {:?}", e))?;
                out
            }
            404 => Vec::new(),
            s => return Err(format!("HTTP {}", s)),
        };
        if complete && !raw.is_empty() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&path, &raw);
        }
        Ok(raw)
    }

    /// Candle records: 24 bytes big-endian — seconds from the file's start, open, close, low,
    /// high (integers, price × point) and volume (f32).
    pub fn parse_candles(raw: &[u8], base_t: i64, point: f64) -> Vec<Bar> {
        raw.chunks_exact(24)
            .filter_map(|r| {
                let i = |k: usize| i32::from_be_bytes([r[k], r[k + 1], r[k + 2], r[k + 3]]);
                let v = f32::from_be_bytes([r[20], r[21], r[22], r[23]]) as f64;
                let (o, c, l, h) = (i(4) as f64 / point, i(8) as f64 / point, i(12) as f64 / point, i(16) as f64 / point);
                // flat, volume-less records are the feed's filler for closed hours
                if v <= 0.0 && h == l {
                    return None;
                }
                Some(Bar { t: base_t + i(0) as i64, o, h, l, c, v, delta: 0.0, delta_is_real: false })
            })
            .collect()
    }

    /// Tick records: 20 bytes big-endian — milliseconds from the hour's start, ask, bid
    /// (integers), ask volume, bid volume (f32). Returns one-minute bid bars.
    pub fn parse_ticks_to_m1(raw: &[u8], hour_t: i64, point: f64) -> Vec<Bar> {
        let mut out: Vec<Bar> = Vec::new();
        for r in raw.chunks_exact(20) {
            let i = |k: usize| i32::from_be_bytes([r[k], r[k + 1], r[k + 2], r[k + 3]]);
            let t = hour_t + (i(0) as i64) / 1000;
            let bid = i(8) as f64 / point;
            let bucket = t - t.rem_euclid(60);
            match out.last_mut() {
                Some(b) if b.t == bucket => {
                    b.h = b.h.max(bid);
                    b.l = b.l.min(bid);
                    b.c = bid;
                    b.v += 1.0;
                }
                _ => out.push(Bar { t: bucket, o: bid, h: bid, l: bid, c: bid, v: 1.0, delta: 0.0, delta_is_real: false }),
            }
        }
        out
    }

    fn day_start(t: i64) -> i64 {
        t - t.rem_euclid(86400)
    }

    fn ymd(t: i64) -> (i32, u32, u32) {
        let d = chrono::DateTime::from_timestamp(t, 0).unwrap_or_default();
        (d.year(), d.month0(), d.day())
    }

    /// One-minute bars of a finished UTC day (months are zero-based in the datafeed's paths).
    fn minute_day(inst: &Instrument, day_t: i64) -> Result<Vec<Bar>, String> {
        let (y, m0, d) = ymd(day_t);
        let raw = file(&format!("{}/{}/{:02}/{:02}/BID_candles_min_1.bi5", inst.duka, y, m0, d), true)?;
        Ok(parse_candles(&raw, day_t, inst.duka_point))
    }

    /// Today's one-minute bars, built from the hourly tick files published so far.
    fn minute_today(inst: &Instrument, now: i64) -> Vec<Bar> {
        let day_t = day_start(now);
        let (y, m0, d) = ymd(day_t);
        let cur_hour = (now - day_t) / 3600;
        let mut out = Vec::new();
        for h in 0..=cur_hour {
            let complete = h < cur_hour - 1;
            match file(&format!("{}/{}/{:02}/{:02}/{:02}h_ticks.bi5", inst.duka, y, m0, d, h), complete) {
                Ok(raw) => out.extend(parse_ticks_to_m1(&raw, day_t + h * 3600, inst.duka_point)),
                Err(_) => break,
            }
        }
        out
    }

    /// Bars of the last `days` days at one-minute resolution, oldest first. The days beyond
    /// `must` are older history asked for by scrolling back: one that does not load is left out.
    fn minutes(inst: &Instrument, now: i64, days: i64, must: i64) -> Result<Vec<Bar>, String> {
        let today = day_start(now);
        let mut out = Vec::new();
        let mut got_any = false;
        let mut first_err = None;
        let mut failed = 0;
        for k in (1..=days).rev() {
            let day_t = today - k * 86400;
            if matches!((day_t.div_euclid(86400) + 4).rem_euclid(7), 6) {
                continue; // Saturday: closed
            }
            match minute_day(inst, day_t) {
                Ok(b) => {
                    got_any |= !b.is_empty();
                    out.extend(b);
                }
                Err(_) if k > must => {}
                Err(e) => {
                    // one day that would not load leaves a gap; more than that is not a chart to trust
                    first_err.get_or_insert(e);
                    failed += 1;
                    if failed > 2 {
                        break;
                    }
                }
            }
        }
        if failed > 2 {
            return Err(first_err.unwrap_or_else(|| "no data".into()));
        }
        out.extend(minute_today(inst, now));
        if !got_any && out.is_empty() {
            return Err(first_err.unwrap_or_else(|| "no data".into()));
        }
        Ok(out)
    }

    /// (months and years beyond `must` are older history: one that does not load is left out)
    fn hours(inst: &Instrument, now: i64, months: u32, must: u32) -> Result<Vec<Bar>, String> {
        let d = chrono::DateTime::from_timestamp(now, 0).unwrap_or_default();
        let mut out = Vec::new();
        for k in (0..months).rev() {
            let total = d.year() * 12 + d.month0() as i32 - k as i32;
            let (y, m0) = (total.div_euclid(12), total.rem_euclid(12) as u32);
            let base = chrono::NaiveDate::from_ymd_opt(y, m0 + 1, 1).and_then(|x| x.and_hms_opt(0, 0, 0)).map(|x| x.and_utc().timestamp()).ok_or("date")?;
            match file(&format!("{}/{}/{:02}/BID_candles_hour_1.bi5", inst.duka, y, m0), k > 0) {
                Ok(raw) => out.extend(parse_candles(&raw, base, inst.duka_point)),
                Err(_) if k >= must => {}
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    fn dailies(inst: &Instrument, now: i64, years: i32, must: i32) -> Result<Vec<Bar>, String> {
        let d = chrono::DateTime::from_timestamp(now, 0).unwrap_or_default();
        let mut out = Vec::new();
        for k in (0..years).rev() {
            let y = d.year() - k;
            let base = chrono::NaiveDate::from_ymd_opt(y, 1, 1).and_then(|x| x.and_hms_opt(0, 0, 0)).map(|x| x.and_utc().timestamp()).ok_or("date")?;
            match file(&format!("{}/{}/BID_candles_day_1.bi5", inst.duka, y), k > 0) {
                Ok(raw) => out.extend(parse_candles(&raw, base, inst.duka_point)),
                Err(_) if k >= must => {}
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    /// Adds the newest minutes on top of a coarser series so its last bars are current.
    fn top_up(mut bars: Vec<Bar>, inst: &Instrument, now: i64, tf: Timeframe) -> Vec<Bar> {
        let last_t = bars.last().map(|b| b.t + tf.secs()).unwrap_or(0);
        // (the datafeed's hourly file of the running month can lag by weeks: the days it does not
        // hold yet are filled from one-minute days, which are kept on disk once loaded)
        let days = ((day_start(now) - day_start(last_t)) / 86400).clamp(0, 31);
        if let Ok(m) = minutes(inst, now, days, days) {
            let extra: Vec<Bar> = m.into_iter().filter(|b| b.t >= last_t).collect();
            bars.extend(resample(&extra, tf));
        }
        bars
    }

    /// `depth`: how many times the chart was scrolled back for older history; each step adds
    /// days (minute charts), a year of months (hour charts) or years (day and week charts).
    pub fn bars(inst: &Instrument, tf: Timeframe, now: i64, depth: u32) -> Result<Vec<Bar>, String> {
        let (d, m, y) = (depth as i64, depth, depth as i32);
        let mut out = match tf {
            Timeframe::M1 => minutes(inst, now, 2 + d, 2)?,
            Timeframe::M5 => resample(&minutes(inst, now, 4 + 2 * d, 4)?, tf),
            Timeframe::M15 => resample(&minutes(inst, now, 8 + 4 * d, 8)?, tf),
            Timeframe::M30 => resample(&minutes(inst, now, 12 + 6 * d, 12)?, tf),
            // two years: liquidity levels live until they are broken, which can take that long
            // (finished months are kept on disk, so only the first opening downloads them)
            Timeframe::H1 => top_up(hours(inst, now, 24 + 12 * m, 24)?, inst, now, tf),
            Timeframe::H4 => top_up(resample(&hours(inst, now, 6 + 12 * m, 6)?, tf), inst, now, tf),
            Timeframe::D1 => top_up(dailies(inst, now, 3 + 3 * y, 3)?, inst, now, tf),
            Timeframe::W1 => resample(&top_up(dailies(inst, now, 6 + 4 * y, 6)?, inst, now, Timeframe::D1), tf),
        };
        out.sort_by_key(|b| b.t);
        let mut merged: Vec<Bar> = Vec::with_capacity(out.len());
        for b in out {
            match merged.last_mut() {
                Some(l) if l.t == b.t => {
                    l.h = l.h.max(b.h);
                    l.l = l.l.min(b.l);
                    l.c = b.c;
                    l.v += b.v;
                }
                _ => merged.push(b),
            }
        }
        Ok(merged)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn candle_record_layout() {
            // one record: +3600 s, open 3936.500, close 3940.250, low 3930.000, high 3941.000, volume 12.5
            let mut raw = Vec::new();
            for v in [3600i32, 3_936_500, 3_940_250, 3_930_000, 3_941_000] {
                raw.extend_from_slice(&v.to_be_bytes());
            }
            raw.extend_from_slice(&12.5f32.to_be_bytes());
            // and one flat filler record that must be dropped
            for v in [7200i32, 3_940_250, 3_940_250, 3_940_250, 3_940_250] {
                raw.extend_from_slice(&v.to_be_bytes());
            }
            raw.extend_from_slice(&0f32.to_be_bytes());
            let b = parse_candles(&raw, 1_000_000, 1e3);
            assert_eq!(b.len(), 1);
            assert_eq!(b[0].t, 1_003_600);
            assert_eq!((b[0].o, b[0].c, b[0].l, b[0].h, b[0].v), (3936.5, 3940.25, 3930.0, 3941.0, 12.5));
        }

        #[test]
        fn ticks_become_minute_bid_bars() {
            let mut raw = Vec::new();
            for (ms, ask, bid) in [(500i32, 110_850i32, 110_840i32), (30_000, 110_870, 110_860), (61_000, 110_830, 110_820)] {
                raw.extend_from_slice(&ms.to_be_bytes());
                raw.extend_from_slice(&ask.to_be_bytes());
                raw.extend_from_slice(&bid.to_be_bytes());
                raw.extend_from_slice(&1.0f32.to_be_bytes());
                raw.extend_from_slice(&1.0f32.to_be_bytes());
            }
            let b = parse_ticks_to_m1(&raw, 3600, 1e5);
            assert_eq!(b.len(), 2);
            assert_eq!((b[0].t, b[0].o, b[0].h, b[0].c), (3600, 1.1084, 1.1086, 1.1086));
            assert_eq!((b[1].t, b[1].c), (3660, 1.1082));
        }
    }
}

// ---------------------------------------------------------------- OANDA v20

pub mod oanda {
    //! OANDA v20 REST: candles for history, the pricing stream for live bid / ask.
    //! Docs: developer.oanda.com/rest-live-v20. The token is sent only to OANDA's own hosts.
    use super::*;
    use std::io::BufRead;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn api_host(live: bool) -> &'static str {
        if live {
            "https://api-fxtrade.oanda.com"
        } else {
            "https://api-fxpractice.oanda.com"
        }
    }
    fn stream_host(live: bool) -> &'static str {
        if live {
            "https://stream-fxtrade.oanda.com"
        } else {
            "https://stream-fxpractice.oanda.com"
        }
    }

    /// OANDA's instrument name for one of our CFDs.
    pub fn symbol(inst: &Instrument) -> String {
        match inst.cfd {
            "US500" => "SPX500_USD".into(),
            "NAS100" => "NAS100_USD".into(),
            "US30" => "US30_USD".into(),
            "US2000" => "US2000_USD".into(),
            c if c.len() == 6 => format!("{}_{}", &c[..3], &c[3..]),
            c => c.to_string(),
        }
    }

    fn granularity(tf: Timeframe) -> &'static str {
        match tf {
            Timeframe::M1 => "M1",
            Timeframe::M5 => "M5",
            Timeframe::M15 => "M15",
            Timeframe::M30 => "M30",
            Timeframe::H1 => "H1",
            Timeframe::H4 => "H4",
            Timeframe::D1 => "D",
            Timeframe::W1 => "W",
        }
    }

    fn explain(code: u16, body: &str) -> String {
        let msg = serde_json::from_str::<serde_json::Value>(body).ok().and_then(|v| v["errorMessage"].as_str().map(|s| s.to_string())).unwrap_or_default();
        match code {
            401 => "the token was not accepted (check practice / live and the token itself)".into(),
            403 => "this token has no access to that account".into(),
            _ if !msg.is_empty() => format!("HTTP {}: {}", code, msg),
            _ => format!("HTTP {}", code),
        }
    }

    fn get_json(url: &str, token: &str) -> Result<serde_json::Value, String> {
        match agent()?.get(url).set("Authorization", &format!("Bearer {}", token)).set("Accept-Datetime-Format", "UNIX").call() {
            Ok(r) => r.into_json().map_err(|e| e.to_string()),
            Err(ureq::Error::Status(code, r)) => Err(explain(code, &r.into_string().unwrap_or_default())),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Turns the candles answer into bars (mid prices; times are unix seconds because of the
    /// `Accept-Datetime-Format: UNIX` header).
    pub fn parse_candles(v: &serde_json::Value) -> Vec<Bar> {
        let num = |x: &serde_json::Value| x.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| x.as_f64());
        let mut out: Vec<Bar> = v["candles"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| {
                        let m = &c["mid"];
                        Some(Bar { t: num(&c["time"])? as i64, o: num(&m["o"])?, h: num(&m["h"])?, l: num(&m["l"])?, c: num(&m["c"])?, v: c["volume"].as_f64().unwrap_or(0.0), delta: 0.0, delta_is_real: false })
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.sort_by_key(|b| b.t);
        out.dedup_by_key(|b| b.t);
        out
    }

    /// The newest 1500 candles; `depth` pages of 1500 older ones go in front (asked once a run:
    /// what came is kept in memory, so a refresh asks only for the newest page).
    pub fn candles(live: bool, token: &str, inst: &Instrument, tf: Timeframe, depth: u32) -> Result<Vec<Bar>, String> {
        // day and week candles are aligned to UTC midnight / Monday so they share buckets with the futures
        let url = format!(
            "{}/v3/instruments/{}/candles?granularity={}&count=1500&price=M&dailyAlignment=0&alignmentTimezone=UTC&weeklyAlignment=Monday",
            api_host(live),
            symbol(inst),
            granularity(tf)
        );
        let mut bars = parse_candles(&get_json(&url, token)?);
        for b in bars.iter_mut() {
            b.t = tf.bucket(b.t);
        }
        if depth == 0 || bars.is_empty() {
            return Ok(bars);
        }
        // (older bars, pages already asked) per account kind, instrument and timeframe
        static OLD: std::sync::Mutex<Vec<(String, Vec<Bar>, u32)>> = std::sync::Mutex::new(Vec::new());
        let id = format!("{}|{}|{}", live, symbol(inst), granularity(tf));
        let (mut old, mut pages) = OLD.lock().ok().and_then(|o| o.iter().find(|x| x.0 == id).map(|x| (x.1.clone(), x.2))).unwrap_or_default();
        while pages < depth {
            let to = old.first().or(bars.first()).map(|b| b.t).unwrap_or(0);
            let page = match get_json(&format!("{}&to={}", url, to), token) {
                Ok(v) => parse_candles(&v).into_iter().map(|b| Bar { t: tf.bucket(b.t), ..b }).filter(|b| b.t < to).collect::<Vec<Bar>>(),
                Err(_) => break,
            };
            pages += 1;
            if page.is_empty() {
                // nothing older: the pages left would be empty too
                pages = depth.max(pages);
                break;
            }
            old.splice(0..0, page);
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        if let Ok(mut o) = OLD.lock() {
            o.retain(|x| x.0 != id);
            o.push((id, old.clone(), pages));
        }
        let first = bars[0].t;
        old.retain(|b| b.t < first);
        old.extend(bars);
        old.dedup_by_key(|b| b.t);
        Ok(old)
    }

    /// One line of the pricing stream → (instrument, bid, ask, unix seconds). Heartbeats give None.
    pub fn parse_price(line: &str) -> Option<(String, f64, f64, i64)> {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        if v["type"].as_str()? != "PRICE" {
            return None;
        }
        let px = |side: &str| v[side][0]["price"].as_str().and_then(|s| s.parse::<f64>().ok());
        let t = v["time"].as_str().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0) as i64;
        Some((v["instrument"].as_str()?.to_string(), px("bids")?, px("asks")?, t))
    }

    pub fn run(live: bool, token: &str, insts: &[Instrument], stop: &AtomicBool, tx: &Sender<FeedMsg>) {
        let fail = |m: String| {
            let _ = tx.send(FeedMsg::Oanda(Err(m)));
        };
        let account = match get_json(&format!("{}/v3/accounts", api_host(live)), token) {
            Ok(v) => match v["accounts"][0]["id"].as_str() {
                Some(id) => id.to_string(),
                None => return fail("the token has no accounts".into()),
            },
            Err(e) => return fail(e),
        };
        // only ask the stream for instruments this account can trade: one unknown name fails the whole request
        let tradeable: Vec<String> = match get_json(&format!("{}/v3/accounts/{}/instruments", api_host(live), account), token) {
            Ok(v) => v["instruments"].as_array().map(|a| a.iter().filter_map(|i| i["name"].as_str().map(|s| s.to_string())).collect()).unwrap_or_default(),
            Err(e) => return fail(e),
        };
        let wanted: Vec<(&'static str, String)> = insts.iter().map(|i| (i.cfd, symbol(i))).filter(|(_, s)| tradeable.contains(s)).collect();
        if wanted.is_empty() {
            return fail("this account lists none of the terminal's instruments".into());
        }
        let missing: Vec<&str> = insts.iter().filter(|i| !wanted.iter().any(|w| w.0 == i.cfd)).map(|i| i.cfd).collect();
        let note = if missing.is_empty() { String::new() } else { format!(" · not offered on this account: {}", missing.join(", ")) };
        let names: Vec<&str> = wanted.iter().map(|w| w.1.as_str()).collect();
        let url = format!("{}/v3/accounts/{}/pricing/stream?instruments={}", stream_host(live), account, names.join("%2C"));
        let tls = match native_tls::TlsConnector::new() {
            Ok(t) => t,
            Err(e) => return fail(e.to_string()),
        };
        // no overall timeout (the stream never ends); heartbeats arrive every 5 s, so 20 s of silence is a dead link
        let stream_agent = ureq::AgentBuilder::new().tls_connector(std::sync::Arc::new(tls)).timeout_connect(Duration::from_secs(8)).timeout_read(Duration::from_secs(20)).build();
        let mut failures = 0u32;
        while !stop.load(Ordering::Relaxed) {
            match stream_agent.get(&url).set("Authorization", &format!("Bearer {}", token)).set("Accept-Datetime-Format", "UNIX").call() {
                Ok(resp) => {
                    let _ = tx.send(FeedMsg::Oanda(Ok(format!("Connected · {} account {}{}", if live { "live" } else { "practice" }, account, note))));
                    for line in std::io::BufReader::new(resp.into_reader()).lines() {
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        let Ok(line) = line else { break };
                        // only a stream that really sends counts as working again
                        failures = 0;
                        if let Some((name, bid, ask, t)) = parse_price(&line) {
                            if let Some((cfd, _)) = wanted.iter().find(|w| w.1 == name) {
                                if tx.send(FeedMsg::Tick { src: CfdSource::Oanda, cfd, bid, ask, t }).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                }
                Err(ureq::Error::Status(code, r)) => return fail(explain(code, &r.into_string().unwrap_or_default())),
                Err(e) => {
                    if failures >= 8 {
                        return fail(format!("price stream keeps failing: {}", e));
                    }
                }
            }
            if stop.load(Ordering::Relaxed) {
                return;
            }
            failures += 1;
            if failures > 8 {
                return fail("price stream keeps dropping".into());
            }
            let _ = tx.send(FeedMsg::Oanda(Err("price stream dropped, reconnecting…".into())));
            std::thread::sleep(Duration::from_secs((2 * (failures + 1)).min(15) as u64));
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn names_and_candles() {
            let all = instruments();
            let name = |c: &str| symbol(all.iter().find(|i| i.cfd == c).unwrap());
            assert_eq!((name("XAUUSD"), name("USDJPY"), name("US500"), name("NAS100")), ("XAU_USD".to_string(), "USD_JPY".to_string(), "SPX500_USD".to_string(), "NAS100_USD".to_string()));
            let v: serde_json::Value = serde_json::from_str(
                r#"{"instrument":"XAU_USD","granularity":"H1","candles":[
                {"complete":true,"volume":8123,"time":"1794477600.000000000","mid":{"o":"3930.105","h":"3941.250","l":"3929.880","c":"3936.540"}},
                {"complete":false,"volume":412,"time":"1794481200.000000000","mid":{"o":"3936.540","h":"3938.000","l":"3934.100","c":"3935.015"}}]}"#,
            )
            .unwrap();
            let b = parse_candles(&v);
            assert_eq!(b.len(), 2);
            assert_eq!((b[0].t, b[0].o, b[0].h, b[0].l, b[0].c, b[0].v), (1794477600, 3930.105, 3941.25, 3929.88, 3936.54, 8123.0));
            assert_eq!(b[1].c, 3935.015);
        }

        #[test]
        fn stream_lines() {
            let p = parse_price(r#"{"type":"PRICE","time":"1794484800.123456789","bids":[{"price":"3936.310","liquidity":500}],"asks":[{"price":"3936.770","liquidity":500}],"closeoutBid":"3936.2","closeoutAsk":"3936.9","status":"tradeable","tradeable":true,"instrument":"XAU_USD"}"#).unwrap();
            assert_eq!(p, ("XAU_USD".to_string(), 3936.31, 3936.77, 1794484800));
            assert!(parse_price(r#"{"type":"HEARTBEAT","time":"1794484805.000000000"}"#).is_none());
            assert!(parse_price("not json").is_none());
        }
    }
}
