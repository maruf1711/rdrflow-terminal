//! Market model: bars, instruments (a CFD and the CME future that supplies its real volume),
//! the futures → CFD price mapping, volume-at-price clusters and the demo feed.

#[derive(Clone, Copy, Debug, Default)]
pub struct Bar {
    /// Bar open time, unix seconds (UTC).
    pub t: i64,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    /// Volume. On a CFD series this is tick volume; on a futures series it is exchange volume.
    pub v: f64,
    /// Aggressive buy volume minus aggressive sell volume.
    pub delta: f64,
    /// True when `delta` comes from exchange bid/ask volume, false when it is estimated.
    pub delta_is_real: bool,
}

/// One futures trade (price in the futures' own quote).
#[derive(Clone, Copy, Debug)]
pub struct Trade {
    pub t: i64,
    pub price: f64,
    pub size: f64,
    pub buy: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Timeframe {
    M1,
    M5,
    M15,
    M30,
    H1,
    H4,
    D1,
    W1,
}

impl Timeframe {
    pub const ALL: [Timeframe; 8] = [Timeframe::M1, Timeframe::M5, Timeframe::M15, Timeframe::M30, Timeframe::H1, Timeframe::H4, Timeframe::D1, Timeframe::W1];
    pub fn label(self) -> &'static str {
        match self {
            Timeframe::M1 => "1m",
            Timeframe::M5 => "5m",
            Timeframe::M15 => "15m",
            Timeframe::M30 => "30m",
            Timeframe::H1 => "1h",
            Timeframe::H4 => "4h",
            Timeframe::D1 => "D",
            Timeframe::W1 => "W",
        }
    }
    pub fn from_label(s: &str) -> Option<Timeframe> {
        Timeframe::ALL.into_iter().find(|t| t.label() == s)
    }
    pub fn secs(self) -> i64 {
        match self {
            Timeframe::M1 => 60,
            Timeframe::M5 => 300,
            Timeframe::M15 => 900,
            Timeframe::M30 => 1800,
            Timeframe::H1 => 3600,
            Timeframe::H4 => 14400,
            Timeframe::D1 => 86400,
            Timeframe::W1 => 604800,
        }
    }
    /// Start of the bar that contains `t`. Weeks start on Monday 00:00 UTC, so series from
    /// different feeds land in the same buckets.
    pub fn bucket(self, t: i64) -> i64 {
        match self {
            Timeframe::W1 => {
                let day = t.div_euclid(86400);
                (day - (day + 3).rem_euclid(7)) * 86400
            }
            _ => t - t.rem_euclid(self.secs()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    Fx,
    Metal,
    Index,
    Crypto,
}

impl Class {
    pub fn label(self) -> &'static str {
        match self {
            Class::Fx => "Forex",
            Class::Metal => "Metals",
            Class::Index => "US indices",
            Class::Crypto => "Crypto",
        }
    }
}

/// A CFD and the future behind it.
#[derive(Clone, Debug)]
pub struct Instrument {
    /// CFD symbol shown on the chart (broker-neutral name).
    pub cfd: &'static str,
    pub name: &'static str,
    pub class: Class,
    /// CME Globex product root of the future that supplies volume and order flow.
    pub fut_root: &'static str,
    pub exchange: &'static str,
    /// Listed contract months (CME month codes).
    pub months: &'static str,
    /// The future is quoted the other way round (6J, 6C, 6S): CFD price = 1 / futures price.
    pub inverse: bool,
    /// Futures tick size, in the futures' own quote.
    pub fut_tick: f64,
    /// Dukascopy instrument code (free CFD history).
    pub duka: &'static str,
    /// Decimal places of Dukascopy's integer prices for this instrument.
    pub duka_point: f64,
    /// Yahoo tickers: spot (FX only) and the continuous future (delayed).
    pub yahoo_spot: Option<&'static str>,
    pub yahoo_fut: &'static str,
    /// dxFeed root of the future, e.g. "/GC".
    pub dx_root: &'static str,
    /// Listed-options product used for gamma exposure.
    pub options_root: &'static str,
    pub digits: usize,
    // demo feed shape
    pub base_price: f64,
    pub vol_pct: f64,
    /// Typical futures − CFD difference in CFD price units.
    pub typical_basis: f64,
    pub spread: f64,
}

const QUARTERLY: &str = "HMUZ";
const ALL_MONTHS: &str = "FGHJKMNQUVXZ";

pub fn instruments() -> Vec<Instrument> {
    let fx = |cfd, name, fut_root, inverse, fut_tick, yahoo_spot, yahoo_fut, options_root, digits, base_price, basis, spread| Instrument {
        cfd,
        name,
        class: Class::Fx,
        fut_root,
        exchange: "CME",
        months: QUARTERLY,
        inverse,
        fut_tick,
        duka: cfd,
        duka_point: if digits == 3 { 1e3 } else { 1e5 },
        yahoo_spot: Some(yahoo_spot),
        yahoo_fut,
        dx_root: "",
        options_root,
        digits,
        base_price,
        vol_pct: 0.0009,
        typical_basis: basis,
        spread,
    };
    let mut v = vec![
        Instrument {
            cfd: "XAUUSD",
            name: "Gold Spot / U.S. Dollar",
            class: Class::Metal,
            fut_root: "GC",
            exchange: "COMEX",
            months: "GJMQZ",
            inverse: false,
            fut_tick: 0.1,
            duka: "XAUUSD",
            duka_point: 1e3,
            yahoo_spot: None,
            yahoo_fut: "GC=F",
            dx_root: "/GC",
            options_root: "GLD",
            digits: 2,
            base_price: 3936.5,
            vol_pct: 0.0028,
            typical_basis: 6.5,
            spread: 0.30,
        },
        Instrument {
            cfd: "XAGUSD",
            name: "Silver Spot / U.S. Dollar",
            class: Class::Metal,
            fut_root: "SI",
            exchange: "COMEX",
            months: "HKNUZ",
            inverse: false,
            fut_tick: 0.005,
            duka: "XAGUSD",
            duka_point: 1e3,
            yahoo_spot: None,
            yahoo_fut: "SI=F",
            dx_root: "/SI",
            options_root: "SLV",
            digits: 3,
            base_price: 47.85,
            vol_pct: 0.0042,
            typical_basis: 0.14,
            spread: 0.03,
        },
        fx("EURUSD", "Euro / U.S. Dollar", "6E", false, 0.00005, "EURUSD=X", "6E=F", "FXE", 5, 1.1084, 0.0018, 0.00008),
        fx("GBPUSD", "British Pound / U.S. Dollar", "6B", false, 0.0001, "GBPUSD=X", "6B=F", "FXB", 5, 1.3120, 0.0006, 0.00012),
        fx("USDJPY", "U.S. Dollar / Japanese Yen", "6J", true, 0.0000005, "USDJPY=X", "6J=F", "FXY", 3, 153.40, -0.55, 0.012),
        fx("AUDUSD", "Australian Dollar / U.S. Dollar", "6A", false, 0.00005, "AUDUSD=X", "6A=F", "FXA", 5, 0.6510, 0.0004, 0.00009),
        fx("USDCAD", "U.S. Dollar / Canadian Dollar", "6C", true, 0.00005, "USDCAD=X", "6C=F", "FXC", 5, 1.4020, -0.0012, 0.00014),
        fx("USDCHF", "U.S. Dollar / Swiss Franc", "6S", true, 0.00005, "USDCHF=X", "6S=F", "FXF", 5, 0.8060, -0.0028, 0.00013),
        fx("NZDUSD", "New Zealand Dollar / U.S. Dollar", "6N", false, 0.00005, "NZDUSD=X", "6N=F", "", 5, 0.5720, 0.0002, 0.00014),
    ];
    for i in v.iter_mut() {
        if i.class == Class::Fx {
            i.dx_root = match i.fut_root {
                "6E" => "/6E",
                "6B" => "/6B",
                "6J" => "/6J",
                "6A" => "/6A",
                "6C" => "/6C",
                "6S" => "/6S",
                _ => "/6N",
            };
        }
    }
    let idx = |cfd, name, fut_root, exchange, fut_tick, duka, yahoo_fut, dx_root, options_root, base_price, basis, spread| Instrument {
        cfd,
        name,
        class: Class::Index,
        fut_root,
        exchange,
        months: QUARTERLY,
        inverse: false,
        fut_tick,
        duka,
        duka_point: 1e3,
        yahoo_spot: None,
        yahoo_fut,
        dx_root,
        options_root,
        digits: 1,
        base_price,
        vol_pct: 0.0019,
        typical_basis: basis,
        spread,
    };
    v.push(idx("US500", "S&P 500 Index", "ES", "CME", 0.25, "USA500IDXUSD", "ES=F", "/ES", "SPY", 6812.4, 28.0, 0.5));
    v.push(idx("NAS100", "Nasdaq 100 Index", "NQ", "CME", 0.25, "USATECHIDXUSD", "NQ=F", "/NQ", "QQQ", 25210.0, 110.0, 1.2));
    v.push(idx("US30", "Dow Jones 30 Index", "YM", "CBOT", 1.0, "USA30IDXUSD", "YM=F", "/YM", "DIA", 47120.0, 180.0, 2.0));
    v.push(idx("US2000", "Russell 2000 Index", "RTY", "CME", 0.1, "USSC2000IDXUSD", "RTY=F", "/RTY", "IWM", 2465.0, 11.0, 0.4));
    // the CFD trades all week; volume and order flow come from the CME Bitcoin future (5 BTC, tick 5 USD)
    v.push(Instrument {
        cfd: "BTCUSD",
        name: "Bitcoin / U.S. Dollar",
        class: Class::Crypto,
        fut_root: "BTC",
        exchange: "CME",
        months: ALL_MONTHS,
        inverse: false,
        fut_tick: 5.0,
        duka: "BTCUSD",
        duka_point: 1e1,
        yahoo_spot: Some("BTC-USD"),
        yahoo_fut: "BTC=F",
        dx_root: "/BTC",
        options_root: "IBIT",
        digits: 2,
        base_price: 77_400.0,
        vol_pct: 0.0045,
        typical_basis: 350.0,
        spread: 18.0,
    });
    v
}

/// Removes the bars `live_tail` added (they are marked with `delta_is_real`, which a CFD
/// source never sets).
pub fn strip_live_tail(cfd: &mut Vec<Bar>) {
    while cfd.last().map(|b| b.delta_is_real).unwrap_or(false) {
        cfd.pop();
    }
}

/// Carries a CFD series that stops short of now (a history-only or delayed source) up to the
/// live future: every futures bar after the last CFD bar becomes a candle at the futures price
/// minus the basis. The basis is the median futures − CFD close over the latest bars both
/// series have (`fallback_basis` when they share none). Returns the number of bars added.
pub fn live_tail(cfd: &mut Vec<Bar>, fut: &[Bar], tf: Timeframe, map: PriceMap, fallback_basis: f64) -> usize {
    strip_live_tail(cfd);
    let Some(last_t) = cfd.last().map(|b| tf.bucket(b.t)) else { return 0 };
    let known: std::collections::HashMap<i64, f64> = cfd.iter().rev().take(400).map(|b| (tf.bucket(b.t), b.c)).collect();
    let mut diffs: Vec<f64> = fut
        .iter()
        .rev()
        .filter_map(|f| known.get(&tf.bucket(f.t)).map(|c| map.conv(f.c) - c))
        .filter(|d| d.is_finite())
        // only the bars right at the join: the point is that the tail starts where the CFD
        // series ends, without a step, even when the two markets drift apart
        .take(3)
        .collect();
    let basis = if diffs.is_empty() {
        fallback_basis
    } else {
        diffs.sort_by(|a, b| a.total_cmp(b));
        diffs[diffs.len() / 2]
    };
    let before = cfd.len();
    for f in fut.iter().filter(|f| tf.bucket(f.t) > last_t) {
        let t = tf.bucket(f.t);
        let (o, c) = (map.conv(f.o) - basis, map.conv(f.c) - basis);
        let (x, y) = (map.conv(f.h) - basis, map.conv(f.l) - basis);
        if !(o.is_finite() && c.is_finite() && x.is_finite() && y.is_finite()) {
            continue;
        }
        let (h, l) = (x.max(y), x.min(y));
        match cfd.last_mut() {
            Some(b) if b.t == t && b.delta_is_real => {
                b.h = b.h.max(h);
                b.l = b.l.min(l);
                b.c = c;
            }
            _ => cfd.push(Bar { t, o, h, l, c, v: 0.0, delta: 0.0, delta_is_real: true }),
        }
    }
    cfd.len() - before
}

/// Front-month contract code by the calendar, e.g. ("GC", "GJMQVZ") in mid-November 2026 → "GCZ6".
/// A contract is left about a week before its month starts (when volume has rolled); a live
/// feed's own front-month answer replaces this where available.
pub fn front_month(root: &str, months: &str, now: i64) -> String {
    const CODES: &str = "FGHJKMNQUVXZ";
    // metals and energy are left about a week before their month starts (first notice);
    // quarterly index and currency futures trade into their own month and roll around its 10th
    // the cash-settled Bitcoin future lists every month and stays in front until its last week
    let (shift, own_month) = if months == QUARTERLY { (-10, false) } else if root == "BTC" { (4, true) } else { (8, false) };
    let d = chrono::DateTime::from_timestamp(now + shift * 86400, 0).unwrap_or_default();
    use chrono::Datelike;
    let (mut y, m0) = (d.year(), d.month0() as usize);
    let mut pick = None;
    for k in 0..12 {
        let m = (m0 + k) % 12;
        let code = CODES.as_bytes()[m] as char;
        // the contract of month m trades until that month, so the first listed month strictly
        // after the (shifted) current one is the active contract
        if (k > 0 || own_month) && months.contains(code) {
            if m < m0 {
                y += 1;
            }
            pick = Some(code);
            break;
        }
    }
    format!("{}{}{}", root, pick.unwrap_or('Z'), y.rem_euclid(10))
}

/// Whether New York is on daylight time: second Sunday of March to first Sunday of November.
pub fn us_daylight(now: i64) -> bool {
    use chrono::{Datelike, NaiveDate};
    let d = chrono::DateTime::from_timestamp(now, 0).unwrap_or_default().date_naive();
    let sunday = |month: u32, nth: i64| -> NaiveDate {
        let first = NaiveDate::from_ymd_opt(d.year(), month, 1).unwrap_or_default();
        let to_sunday = (7 - first.weekday().num_days_from_sunday() as i64) % 7;
        first + chrono::Duration::days(to_sunday + 7 * (nth - 1))
    };
    d >= sunday(3, 2) && d < sunday(11, 1)
}

/// Whether CFD trading is open: from Sunday 17:00 New York to Friday 17:00 New York, which is
/// 22:00 UTC in winter and 21:00 UTC while the US is on daylight time.
pub fn market_open(now: i64) -> bool {
    // (crypto CFDs trade through the weekend: see `market_open_for`)
    let day = (now.div_euclid(86400) + 4).rem_euclid(7); // 0 = Sunday
    let hour = now.rem_euclid(86400) / 3600;
    let edge = if us_daylight(now) { 21 } else { 22 };
    match day {
        6 => false,
        0 => hour >= edge,
        5 => hour < edge,
        _ => true,
    }
}

/// The same for one instrument: a crypto CFD has no weekend.
pub fn market_open_for(inst: &Instrument, now: i64) -> bool {
    inst.class == Class::Crypto || market_open(now)
}

/// When a closed market opens again, as "Sun 22:00 UTC · in 1d 10h"; `None` while it is open.
pub fn closed_note(inst: &Instrument, now: i64) -> Option<String> {
    if market_open_for(inst, now) {
        return None;
    }
    // the week opens on a full hour
    let mut t = now - now.rem_euclid(3600);
    for _ in 0..80 {
        t += 3600;
        if market_open(t) {
            break;
        }
    }
    let left = (t - now).max(0);
    let (d, h, m) = (left / 86400, left % 86400 / 3600, left % 3600 / 60);
    let wait = if d > 0 { format!("{}d {}h", d, h) } else if h > 0 { format!("{}h {}m", h, m) } else { format!("{}m", m.max(1)) };
    Some(format!("{} {} · in {}", crate::fmt::dt(t, "%a %H:%M"), crate::fmt::tz_label(), wait))
}

// ---------------------------------------------------------------- futures → CFD price mapping

/// Turns a futures quote into the CFD's quote convention (before the basis is taken off):
/// inverted for 6J / 6C / 6S, and rescaled by a power of ten where a feed quotes the future in
/// other units (e.g. 6J per 100 yen).
#[derive(Clone, Copy, Debug)]
pub struct PriceMap {
    pub inverse: bool,
    pub scale: f64,
}

impl Default for PriceMap {
    fn default() -> Self {
        PriceMap { inverse: false, scale: 1.0 }
    }
}

impl PriceMap {
    pub fn conv(&self, f: f64) -> f64 {
        if self.inverse {
            if f.abs() < 1e-300 {
                f64::NAN
            } else {
                self.scale / f
            }
        } else {
            f * self.scale
        }
    }
    /// Picks the power-of-ten scale that brings the converted futures price next to the CFD price.
    pub fn detect(inverse: bool, fut_price: f64, cfd_price: f64) -> PriceMap {
        let raw = if inverse { 1.0 / fut_price } else { fut_price };
        let scale = if raw > 0.0 && cfd_price > 0.0 && raw.is_finite() { 10f64.powf((cfd_price / raw).log10().round()) } else { 1.0 };
        PriceMap { inverse, scale }
    }
}

/// One row of the tape. With merging on it is one aggressive order: the prints of one side that
/// came in the same second, one after another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TapeRow {
    pub t: i64,
    /// Price of its first and of its last print.
    pub first: f64,
    pub last: f64,
    pub size: f64,
    pub buy: bool,
    /// How many prints it is made of.
    pub n: usize,
}

/// The newest rows of the tape, newest first: at most `rows` of them, looking at no more than the
/// last `scan` prints. `merge` joins consecutive prints of one side within one second; rows
/// smaller than `min` are left out (after merging, so an order cut into small prints still shows).
pub fn smart_tape(trades: &[Trade], merge: bool, min: f64, rows: usize, scan: usize) -> Vec<TapeRow> {
    let mut out: Vec<TapeRow> = Vec::new();
    let mut cur: Option<TapeRow> = None;
    for tr in trades.iter().rev().take(scan) {
        // walking back in time: `tr` came before the row being built
        match cur.as_mut() {
            Some(c) if merge && c.buy == tr.buy && c.t == tr.t => {
                c.first = tr.price;
                c.size += tr.size;
                c.n += 1;
            }
            _ => {
                if let Some(c) = cur.take() {
                    if c.size >= min {
                        out.push(c);
                        if out.len() >= rows {
                            return out;
                        }
                    }
                }
                cur = Some(TapeRow { t: tr.t, first: tr.price, last: tr.price, size: tr.size, buy: tr.buy, n: 1 });
            }
        }
    }
    if let Some(c) = cur {
        if c.size >= min {
            out.push(c);
        }
    }
    out
}

/// How fast the tape runs at the moment `now`: prints and volume a second over the last `secs`
/// seconds, the same over the `base` seconds before them, and the volume bought and sold
/// aggressively in the last `secs`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TapeSpeed {
    pub prints: f64,
    pub volume: f64,
    pub usual_prints: f64,
    pub usual_volume: f64,
    pub bought: f64,
    pub sold: f64,
}

pub fn tape_speed(trades: &[Trade], now: i64, secs: i64, base: i64) -> TapeSpeed {
    let mut s = TapeSpeed::default();
    let (mut n, mut v, mut bn, mut bv) = (0.0, 0.0, 0.0, 0.0);
    let mut oldest = now;
    for tr in trades.iter().rev() {
        if tr.t > now {
            continue;
        }
        if tr.t <= now - secs - base {
            break;
        }
        oldest = tr.t;
        if tr.t > now - secs {
            n += 1.0;
            v += tr.size;
            if tr.buy { s.bought += tr.size } else { s.sold += tr.size }
        } else {
            bn += 1.0;
            bv += tr.size;
        }
    }
    s.prints = n / secs.max(1) as f64;
    s.volume = v / secs.max(1) as f64;
    // the tape may be shorter than the stretch compared with
    let span = ((now - secs) - oldest + 1).clamp(0, base);
    if span >= secs {
        s.usual_prints = bn / span as f64;
        s.usual_volume = bv / span as f64;
    }
    s
}

/// Everything one chart works with.
#[derive(Clone, Default)]
pub struct MarketData {
    /// CFD bars at the chart timeframe — the candles the person sees and trades.
    pub cfd: Vec<Bar>,
    /// Futures bars at the chart timeframe, raw futures quotes.
    pub fut: Vec<Bar>,
    /// Finer futures bars (raw quotes) used to spread volume over price levels.
    pub fine: Vec<Bar>,
    /// Futures trades (raw quotes): the full tape where the feed gives one, else notable prints.
    pub trades: Vec<Trade>,
    /// Trades cover every print from this time on (None: only notable prints).
    pub tape_from: Option<i64>,
    pub map: PriceMap,
    pub cfd_note: String,
    pub fut_note: String,
    /// Futures contract in use, e.g. "GCZ6".
    pub fut_symbol: String,
    pub fut_volume_real: bool,
    pub fut_delta_real: bool,
    /// The CFD series itself is derived from futures prices (no CFD source answered).
    pub cfd_estimated: bool,
}

/// Futures bar of each CFD bar (same bucket), with volume / delta and prices already in the
/// CFD's convention: inverted pairs get their OHLC inverted and their delta sign flipped (a buy
/// of 6J is a sale of USDJPY). The basis is NOT taken off here; see `basis_series`.
pub fn align_futures(cfd: &[Bar], fut: &[Bar], tf: Timeframe, map: PriceMap) -> Vec<Option<Bar>> {
    let mut j = 0usize;
    cfd.iter()
        .map(|b| {
            let key = tf.bucket(b.t);
            while j < fut.len() && tf.bucket(fut[j].t) < key {
                j += 1;
            }
            if j < fut.len() && tf.bucket(fut[j].t) == key {
                let f = fut[j];
                let (o, c) = (map.conv(f.o), map.conv(f.c));
                let (h, l) = if map.inverse { (map.conv(f.l), map.conv(f.h)) } else { (map.conv(f.h), map.conv(f.l)) };
                Some(Bar { t: b.t, o, h, l, c, v: f.v, delta: if map.inverse { -f.delta } else { f.delta }, delta_is_real: f.delta_is_real })
            } else {
                None
            }
        })
        .collect()
}

/// Basis per CFD bar: converted futures close − CFD close, smoothed with a rolling median so one
/// noisy bar does not shift every futures-derived level. Bars before the first match take the
/// first known value; an empty futures series gives all-NaN.
pub fn basis_series(cfd: &[Bar], aligned: &[Option<Bar>], window: usize) -> Vec<f64> {
    let n = cfd.len();
    let mut out = vec![f64::NAN; n];
    let mut recent: std::collections::VecDeque<f64> = Default::default();
    for i in 0..n {
        if let Some(f) = aligned[i] {
            let d = f.c - cfd[i].c;
            if d.is_finite() {
                recent.push_back(d);
                if recent.len() > window.max(1) {
                    recent.pop_front();
                }
            }
        }
        if !recent.is_empty() {
            let mut s: Vec<f64> = recent.iter().cloned().collect();
            s.sort_by(|a, b| a.partial_cmp(b).unwrap());
            out[i] = s[s.len() / 2];
        }
    }
    if let Some(first) = out.iter().cloned().find(|x| x.is_finite()) {
        for x in out.iter_mut() {
            if x.is_finite() {
                break;
            }
            *x = first;
        }
    }
    out
}

// ---------------------------------------------------------------- volume at price

/// Futures volume of one chart bar spread over CFD price rows (row k covers
/// `lo + k*step .. lo + (k+1)*step`).
#[derive(Clone, Debug, Default)]
pub struct Cluster {
    pub lo: f64,
    pub step: f64,
    /// Sell-aggressor volume per row (trades at the bid).
    pub bid: Vec<f32>,
    /// Buy-aggressor volume per row (trades at the ask).
    pub ask: Vec<f32>,
    /// Nothing finer than the bar itself was known: its volume is spread evenly over its range,
    /// so the rows say nothing about where the trading was.
    pub even: bool,
}

impl Cluster {
    pub fn total(&self, k: usize) -> f32 {
        self.bid[k] + self.ask[k]
    }
    pub fn poc(&self) -> Option<usize> {
        (0..self.bid.len()).max_by(|a, b| self.total(*a).partial_cmp(&self.total(*b)).unwrap()).filter(|k| self.total(*k) > 0.0)
    }
    pub fn price(&self, k: usize) -> f64 {
        self.lo + self.step * (k as f64 + 0.5)
    }
    pub fn volume(&self) -> f32 {
        self.bid.iter().sum::<f32>() + self.ask.iter().sum::<f32>()
    }
    pub fn delta(&self) -> f32 {
        self.ask.iter().sum::<f32>() - self.bid.iter().sum::<f32>()
    }

    /// Diagonal imbalances, the footprint way: buying at a row is set against selling one
    /// row lower, selling at a row against buying one row higher. Returns (buy, sell) flags.
    pub fn imbalances(&self, ratio: f32, min: f32) -> (Vec<bool>, Vec<bool>) {
        let n = self.bid.len();
        let (mut buy, mut sell) = (vec![false; n], vec![false; n]);
        for k in 0..n {
            if k >= 1 && self.bid[k - 1] > 0.0 && self.ask[k] > 0.0 && self.ask[k] >= min && self.ask[k] >= self.bid[k - 1] * ratio {
                buy[k] = true;
            }
            if k + 1 < n && self.ask[k + 1] > 0.0 && self.bid[k] > 0.0 && self.bid[k] >= min && self.bid[k] >= self.ask[k + 1] * ratio {
                sell[k] = true;
            }
        }
        (buy, sell)
    }

    /// The rows around the POC that hold `share` of the bar's volume: (lowest, highest).
    pub fn value_area(&self, share: f32) -> Option<(usize, usize)> {
        let poc = self.poc()?;
        let need = self.volume() * share.clamp(0.0, 1.0);
        let (mut lo, mut hi, mut got) = (poc, poc, self.total(poc));
        while got < need && (lo > 0 || hi + 1 < self.bid.len()) {
            let down = if lo > 0 { self.total(lo - 1) } else { -1.0 };
            let up = if hi + 1 < self.bid.len() { self.total(hi + 1) } else { -1.0 };
            if up >= down {
                hi += 1;
                got += up;
            } else {
                lo -= 1;
                got += down;
            }
        }
        Some((lo, hi))
    }
}

/// A row height that gives a typical bar about `target_rows` rows, snapped to 1 / 2 / 2.5 / 5 × 10ⁿ
/// and never finer than one futures tick.
pub fn cluster_step(cfd: &[Bar], tick_cfd: f64, target_rows: f64) -> f64 {
    let n = cfd.len();
    if n == 0 {
        return tick_cfd.max(1e-9);
    }
    let mut ranges: Vec<f64> = cfd[n.saturating_sub(200)..].iter().map(|b| b.h - b.l).filter(|r| *r > 0.0).collect();
    if ranges.is_empty() {
        return tick_cfd.max(1e-9);
    }
    ranges.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let typical = ranges[ranges.len() * 3 / 4];
    let raw = (typical / target_rows.max(1.0)).max(tick_cfd).max(1e-12);
    let mag = 10f64.powf(raw.log10().floor());
    let m = raw / mag;
    let nice = if m <= 1.0 { 1.0 } else if m <= 2.0 { 2.0 } else if m <= 2.5 { 2.5 } else if m <= 5.0 { 5.0 } else { 10.0 };
    nice * mag
}

/// Builds one cluster per CFD bar. Uses the full tape where it exists, otherwise the finer
/// futures bars (each one's volume spread evenly over its own range, split by its delta), and for
/// bars with neither, the bar's own futures bar.
pub fn build_clusters(md: &MarketData, aligned: &[Option<Bar>], basis: &[f64], tf: Timeframe, step: f64) -> Vec<Option<Cluster>> {
    let n = md.cfd.len();
    let mut out: Vec<Option<Cluster>> = vec![None; n];
    if n == 0 || step <= 0.0 {
        return out;
    }
    let index_of = |t: i64| -> Option<usize> {
        let key = tf.bucket(t);
        let i = md.cfd.partition_point(|b| tf.bucket(b.t) < key);
        (i < n && tf.bucket(md.cfd[i].t) == key).then_some(i)
    };
    fn add(c: &mut Option<Cluster>, step: f64, lo_p: f64, hi_p: f64, bid: f64, ask: f64) {
        let (lo_p, hi_p) = if lo_p <= hi_p { (lo_p, hi_p) } else { (hi_p, lo_p) };
        if !lo_p.is_finite() || !hi_p.is_finite() {
            return;
        }
        let r0 = (lo_p / step).floor() as i64;
        let r1 = (hi_p / step).floor() as i64;
        // a print far from the rest (a bad tick) is left out instead of blowing the bar up
        let (b0, b1) = match c.as_ref() {
            Some(cl) => {
                let base = (cl.lo / step).round() as i64;
                (base.min(r0), (base + cl.bid.len() as i64 - 1).max(r1))
            }
            None => (r0, r1),
        };
        if b1 - b0 + 1 > 4000 {
            return;
        }
        let cl = c.get_or_insert_with(|| Cluster { lo: r0 as f64 * step, step, bid: vec![], ask: vec![], even: false });
        let mut base = (cl.lo / step).round() as i64;
        if r0 < base {
            let add = (base - r0) as usize;
            let mut nb = vec![0.0; add];
            nb.extend_from_slice(&cl.bid);
            let mut na = vec![0.0; add];
            na.extend_from_slice(&cl.ask);
            cl.bid = nb;
            cl.ask = na;
            cl.lo = r0 as f64 * step;
            base = r0;
        }
        let need = (r1 - base + 1).max(0) as usize;
        if cl.bid.len() < need {
            cl.bid.resize(need, 0.0);
            cl.ask.resize(need, 0.0);
        }
        let cnt = (r1 - r0 + 1) as f64;
        for r in r0..=r1 {
            let k = (r - base) as usize;
            cl.bid[k] += (bid / cnt) as f32;
            cl.ask[k] += (ask / cnt) as f32;
        }
    }
    let conv = |i: usize, p: f64| md.map.conv(p) - basis.get(i).cloned().filter(|b| b.is_finite()).unwrap_or(0.0);
    let split = |v: f64, delta: f64| -> (f64, f64) {
        let d = if md.map.inverse { -delta } else { delta };
        (((v - d) / 2.0).max(0.0), ((v + d) / 2.0).max(0.0))
    };
    // The future does not trade exactly where the CFD does: within one bar its high and low can
    // lie a little outside the candle. Each bar's prices are moved (and squeezed only when the
    // future's range is the wider one) so that the cluster stays inside its own candle.
    let fit = |i: usize, p: f64, (slo, shi): (f64, f64)| -> f64 {
        let (l, h) = (md.cfd[i].l, md.cfd[i].h);
        let (w, room) = (shi - slo, h - l);
        if !(w.is_finite() && room.is_finite()) || room < 0.0 {
            p
        } else if w <= room {
            p + if slo < l { l - slo } else if shi > h { h - shi } else { 0.0 }
        } else {
            l + (p - slo) / w * room
        }
    };
    let tape_from = md.tape_from.unwrap_or(i64::MAX);
    let mut span = vec![(f64::INFINITY, f64::NEG_INFINITY); n];
    let mut seen: (i64, Option<usize>) = (i64::MIN, None);
    for t in md.trades.iter().filter(|t| tf.bucket(t.t) >= tape_from) {
        let key = tf.bucket(t.t);
        if key != seen.0 {
            seen = (key, index_of(t.t));
        }
        if let Some(i) = seen.1 {
            let p = conv(i, t.price);
            span[i] = (span[i].0.min(p), span[i].1.max(p));
        }
    }
    let mut done = vec![false; n];
    // only bars that began inside the tape: the bar in which the tape starts has part of its
    // trades, so it is left to the finer bars below
    // (prints come in time order: the bar of the one before is nearly always the bar of this one)
    let mut seen: (i64, Option<usize>) = (i64::MIN, None);
    for t in md.trades.iter().filter(|t| tf.bucket(t.t) >= tape_from) {
        let key = tf.bucket(t.t);
        if key != seen.0 {
            seen = (key, index_of(t.t));
        }
        let Some(i) = seen.1 else { continue };
        let p = fit(i, conv(i, t.price), span[i]);
        let buy = t.buy != md.map.inverse;
        add(&mut out[i], step, p, p, if buy { 0.0 } else { t.size }, if buy { t.size } else { 0.0 });
        done[i] = true;
    }
    let mut fine_done = vec![false; n];
    let mut span = vec![(f64::INFINITY, f64::NEG_INFINITY); n];
    for f in md.fine.iter() {
        if let Some(i) = index_of(f.t).filter(|i| !done[*i]) {
            let (a, b) = (conv(i, f.l), conv(i, f.h));
            span[i] = (span[i].0.min(a.min(b)), span[i].1.max(a.max(b)));
        }
    }
    for f in md.fine.iter() {
        let Some(i) = index_of(f.t) else { continue };
        if done[i] {
            continue;
        }
        let (bid, ask) = split(f.v, f.delta);
        add(&mut out[i], step, fit(i, conv(i, f.l), span[i]), fit(i, conv(i, f.h), span[i]), bid, ask);
        fine_done[i] = true;
    }
    for i in 0..n {
        if done[i] || fine_done[i] {
            continue;
        }
        if let Some(f) = aligned[i] {
            // `aligned` is already converted (and its delta already flipped for inverse pairs)
            let b = basis.get(i).cloned().filter(|b| b.is_finite()).unwrap_or(0.0);
            let (bid, ask) = (((f.v - f.delta) / 2.0).max(0.0), ((f.v + f.delta) / 2.0).max(0.0));
            let own = ((f.l - b).min(f.h - b), (f.l - b).max(f.h - b));
            add(&mut out[i], step, fit(i, own.0, own), fit(i, own.1, own), bid, ask);
            if let Some(c) = out[i].as_mut() {
                c.even = true;
            }
        }
    }
    out
}

// ---------------------------------------------------------------- helpers

/// Estimate delta from where a bar closes inside its range (only when no bid/ask volume is known).
pub fn estimate_delta(bars: &mut [Bar]) {
    for b in bars.iter_mut() {
        if b.delta_is_real {
            continue;
        }
        let r = b.h - b.l;
        let loc = if r > 0.0 { (b.c - b.l) / r } else { 0.5 };
        b.delta = ((2.0 * loc - 1.0) * b.v).round();
    }
}

/// Group bars into a longer timeframe.
pub fn resample(bars: &[Bar], tf: Timeframe) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for b in bars {
        let bucket = tf.bucket(b.t);
        match out.last_mut() {
            Some(last) if last.t == bucket => {
                last.h = last.h.max(b.h);
                last.l = last.l.min(b.l);
                last.c = b.c;
                last.v += b.v;
                last.delta += b.delta;
                last.delta_is_real &= b.delta_is_real;
            }
            _ => out.push(Bar { t: bucket, ..*b }),
        }
    }
    out
}

/// Small deterministic random generator so the demo feed is repeatable.
#[derive(Clone)]
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn f(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Roughly normal (sum of uniforms).
    pub fn n(&mut self) -> f64 {
        (0..6).map(|_| self.f()).sum::<f64>() - 3.0
    }
}

pub fn seed_of(s: &str) -> u64 {
    s.bytes().fold(1469598103934665603u64, |h, b| (h ^ b as u64).wrapping_mul(1099511628211))
}

// ---------------------------------------------------------------- demo feed

/// Demo feed: a repeatable random walk for the CFD and its future (with a slowly drifting
/// basis, session-shaped volume, six finer bars per bar and simulated large prints). Clearly
/// labelled as simulated everywhere it is shown.
pub fn demo_data(inst: &Instrument, tf: Timeframe, count: usize, end_t: i64) -> MarketData {
    let mut rng = Rng::new(seed_of(inst.cfd) ^ tf.secs() as u64);
    let step = tf.secs();
    let end_t = tf.bucket(end_t);
    let scale = (step as f64 / 3600.0).sqrt();
    let sigma = inst.vol_pct * scale;
    let mut closes = vec![0.0; count];
    let mut p = inst.base_price;
    let mut trend = 0.0;
    for i in (0..count).rev() {
        closes[i] = p;
        if i % 40 == 0 {
            trend = rng.n() * sigma * 0.35;
        }
        p /= 1.0 + trend + rng.n() * sigma;
    }
    // bar times: walk back from the end, skipping the weekend close for intraday bars
    let mut times = vec![0i64; count];
    let mut t = end_t;
    for i in (0..count).rev() {
        if step < 86400 {
            while !market_open(t) {
                t -= step;
            }
        } else if step == 86400 {
            while matches!((t.div_euclid(86400) + 4).rem_euclid(7), 0 | 6) {
                t -= step;
            }
        }
        times[i] = t;
        t -= step;
    }
    let to_fut = |cfd_price: f64, basis: f64| -> f64 {
        let x = cfd_price + basis;
        if inst.inverse {
            1.0 / x
        } else {
            x
        }
    };
    let mut cfd = Vec::with_capacity(count);
    let mut fut = Vec::with_capacity(count);
    let mut fine = Vec::with_capacity(count * 6);
    let mut trades = Vec::new();
    let mut basis = inst.typical_basis;
    let mut prev = closes[0] / (1.0 + rng.n() * sigma);
    for (i, &c) in closes.iter().enumerate() {
        let t = times[i];
        let o = prev;
        let span = (c - o).abs();
        let h = o.max(c) + span * 0.25 * rng.f() + o * sigma * 0.6 * rng.f();
        let l = o.min(c) - span * 0.25 * rng.f() - o * sigma * 0.6 * rng.f();
        let hour = (t.rem_euclid(86400) / 3600) as f64;
        let session = 0.5 + 0.9 * (-((hour - 15.0) / 3.5).powi(2)).exp() + 0.3 * (-((hour - 9.0) / 2.5).powi(2)).exp();
        let move_factor = 1.0 + 6.0 * (h - l) / (o * sigma.max(1e-9) * 4.0);
        let fv = (3000.0 * scale * scale * session * move_factor * (0.7 + 0.6 * rng.f())).round().max(6.0);
        basis += (inst.typical_basis - basis) * 0.02 + rng.n() * inst.typical_basis.abs() * 0.01;
        // path through the bar: open → far extreme → near extreme → close, in six finer bars
        let path = if c >= o { [o, l, h, c] } else { [o, h, l, c] };
        let lens = [(path[1] - path[0]).abs(), (path[2] - path[1]).abs(), (path[3] - path[2]).abs()];
        let total: f64 = lens.iter().sum::<f64>().max(1e-12);
        let at = |d: f64| -> f64 {
            let mut d = d * total;
            for k in 0..3 {
                if d <= lens[k] || k == 2 {
                    let f = if lens[k] > 0.0 { (d / lens[k]).min(1.0) } else { 0.0 };
                    return path[k] + (path[k + 1] - path[k]) * f;
                }
                d -= lens[k];
            }
            path[3]
        };
        let weights: Vec<f64> = (0..6).map(|_| 0.6 + rng.f()).collect();
        let wsum: f64 = weights.iter().sum();
        let mut bar_delta = 0.0;
        for k in 0..6 {
            let (a, b) = (at(k as f64 / 6.0), at((k + 1) as f64 / 6.0));
            // extremes inside the segment: include path corners it passes
            let (mut sh, mut sl) = (a.max(b), a.min(b));
            let (d0, d1) = (k as f64 / 6.0 * total, (k + 1) as f64 / 6.0 * total);
            let mut acc = 0.0;
            for j in 0..2 {
                acc += lens[j];
                if acc > d0 && acc < d1 {
                    sh = sh.max(path[j + 1]);
                    sl = sl.min(path[j + 1]);
                }
            }
            let v = (fv * weights[k] / wsum).round().max(1.0);
            let dir = if b > a { 1.0 } else if b < a { -1.0 } else { 0.0 };
            let d = (v * (dir * (0.25 + 0.3 * rng.f()) + rng.n() * 0.05)).round().clamp(-v, v);
            bar_delta += d;
            let (fo, fc, fh, fl) = (to_fut(a, basis), to_fut(b, basis), to_fut(sh, basis), to_fut(sl, basis));
            let fd = if inst.inverse { -d } else { d };
            fine.push(Bar { t: t + step * k as i64 / 6, o: fo, c: fc, h: fh.max(fl), l: fh.min(fl), v, delta: fd, delta_is_real: true });
        }
        cfd.push(Bar { t, o, h, l, c, v: (fv * 0.37).round(), delta: 0.0, delta_is_real: false });
        let (fh, fl) = (to_fut(h, basis), to_fut(l, basis));
        fut.push(Bar { t, o: to_fut(o, basis), h: fh.max(fl), l: fh.min(fl), c: to_fut(c, basis), v: fv, delta: if inst.inverse { -bar_delta } else { bar_delta }, delta_is_real: true });
        let buy_frac = (0.5 + bar_delta / fv / 2.0).clamp(0.05, 0.95);
        let n_big = (rng.f() * 3.0 * session) as usize;
        for _ in 0..n_big {
            let price = to_fut(l + (h - l) * rng.f(), basis);
            let size = (fv * (0.02 + 0.06 * rng.f())).round().max(25.0);
            let buy_cfd = rng.f() < buy_frac;
            trades.push(Trade { t, price, size, buy: buy_cfd != inst.inverse });
        }
        prev = c;
    }
    let map = PriceMap { inverse: inst.inverse, scale: 1.0 };
    MarketData {
        cfd,
        fut,
        fine,
        trades,
        tape_from: None,
        map,
        cfd_note: "Demo (simulated)".into(),
        fut_note: "Demo (simulated)".into(),
        fut_symbol: front_month(inst.fut_root, inst.months, end_t),
        fut_volume_real: false,
        fut_delta_real: false,
        cfd_estimated: false,
    }
}

#[cfg(test)]
mod tail_tests {
    use super::*;

    fn bar(t: i64, c: f64) -> Bar {
        Bar { t, o: c, h: c + 1.0, l: c - 1.0, c, v: 5.0, delta: 1.0, delta_is_real: false }
    }

    #[test]
    fn live_tail_continues_the_cfd_at_the_measured_basis() {
        let tf = Timeframe::M1;
        // CFD stops at minute 2; the future runs 10 above it and goes on to minute 4
        let mut cfd = vec![bar(0, 100.0), bar(60, 101.0), bar(120, 102.0)];
        let fut = vec![bar(0, 110.0), bar(60, 111.0), bar(120, 112.0), bar(180, 115.0), bar(240, 113.0)];
        let map = PriceMap { inverse: false, scale: 1.0 };
        assert_eq!(live_tail(&mut cfd, &fut, tf, map, 99.0), 2);
        assert_eq!(cfd.len(), 5);
        assert!((cfd[3].c - 105.0).abs() < 1e-9 && (cfd[4].c - 103.0).abs() < 1e-9);
        assert!((cfd[3].h - 106.0).abs() < 1e-9 && (cfd[3].l - 104.0).abs() < 1e-9);
        assert!(cfd[3].delta_is_real && !cfd[2].delta_is_real);
        // running it again (a new live trade) replaces the tail instead of stacking it
        let mut fut2 = fut.clone();
        fut2[4].c = 114.0;
        assert_eq!(live_tail(&mut cfd, &fut2, tf, map, 99.0), 2);
        assert_eq!(cfd.len(), 5);
        assert!((cfd[4].c - 104.0).abs() < 1e-9);
        strip_live_tail(&mut cfd);
        assert_eq!(cfd.len(), 3);
        // no shared bars: the fallback basis is used; an empty CFD series gets nothing
        let mut far = vec![bar(-600, 50.0)];
        assert_eq!(live_tail(&mut far, &fut[3..], tf, map, 20.0), 2);
        assert!((far[1].c - 95.0).abs() < 1e-9);
        let mut none: Vec<Bar> = Vec::new();
        assert_eq!(live_tail(&mut none, &fut, tf, map, 0.0), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tape_rows_merge_and_filter() {
        let tr = |t, price, size, buy| Trade { t, price, size, buy };
        // oldest first: a buy order of three prints, a sell, then a small buy a second later
        let tape = vec![tr(10, 100.0, 1.0, true), tr(10, 100.5, 2.0, true), tr(10, 101.0, 3.0, true), tr(10, 100.5, 0.5, false), tr(11, 100.5, 0.2, true)];
        let rows = smart_tape(&tape, true, 0.0, 100, 1000);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2], TapeRow { t: 10, first: 100.0, last: 101.0, size: 6.0, buy: true, n: 3 });
        assert_eq!((rows[0].t, rows[0].n, rows[1].buy), (11, 1, false));
        // the filter looks at the merged order, not at its pieces
        let rows = smart_tape(&tape, true, 5.0, 100, 1000);
        assert_eq!((rows.len(), rows[0].size), (1, 6.0));
        assert_eq!(smart_tape(&tape, false, 0.0, 100, 1000).len(), 5);
        assert_eq!(smart_tape(&tape, false, 2.5, 100, 1000).len(), 1);
        assert_eq!(smart_tape(&tape, false, 0.0, 2, 1000).len(), 2);
    }

    #[test]
    fn tape_speed_compares_with_the_usual() {
        let mut tape = Vec::new();
        // a print a second for 100 s, then ten a second for the last 10 s
        for t in 0..100 {
            tape.push(Trade { t, price: 1.0, size: 2.0, buy: t % 2 == 0 });
        }
        for t in 100..110 {
            for k in 0..10 {
                tape.push(Trade { t, price: 1.0, size: 1.0, buy: k < 7 });
            }
        }
        let s = tape_speed(&tape, 109, 10, 60);
        assert_eq!((s.prints, s.volume), (10.0, 10.0));
        assert_eq!((s.usual_prints, s.usual_volume), (1.0, 2.0));
        assert_eq!((s.bought, s.sold), (70.0, 30.0));
        // nothing recent: the speed is zero
        assert_eq!(tape_speed(&tape, 500, 10, 60).prints, 0.0);
    }

    /// Load check, run by hand with `--ignored --nocapture`: a full tape on a long 1-minute chart.
    #[test]
    #[ignore]
    fn clusters_under_load() {
        let (bars_n, per_bar) = (1500usize, 334usize);
        let mut md = MarketData::default();
        let mut x = 12345u64;
        let mut rnd = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % 1000) as f64 / 1000.0
        };
        let mut price = 65_000.0;
        for i in 0..bars_n {
            let t = 1_794_000_000 + i as i64 * 60;
            let (mut h, mut l, o) = (price, price, price);
            for k in 0..per_bar {
                price += (rnd() - 0.5) * 8.0;
                h = h.max(price);
                l = l.min(price);
                md.trades.push(Trade { t: t + (k * 60 / per_bar) as i64, price, size: rnd() * 2.0, buy: rnd() > 0.5 });
            }
            md.cfd.push(Bar { t, o, h, l, c: price, v: 0.0, delta: 0.0, delta_is_real: false });
        }
        md.tape_from = Some(0);
        let aligned = vec![None; bars_n];
        let basis = vec![0.0; bars_n];
        let step = cluster_step(&md.cfd, 0.1, 12.0);
        let started = std::time::Instant::now();
        let runs = 10;
        let mut rows = 0;
        for _ in 0..runs {
            rows = build_clusters(&md, &aligned, &basis, Timeframe::M1, step).iter().flatten().map(|c| c.bid.len()).sum();
        }
        println!("{} prints on {} bars: {:.1} ms a rebuild, {} rows", md.trades.len(), bars_n, started.elapsed().as_secs_f64() * 1000.0 / runs as f64, rows);
        assert!(rows > 0);
    }

    #[test]
    fn week_bucket_is_monday() {
        // 2026-11-12 is a Thursday; its week starts Monday 2026-11-09 00:00 UTC
        let thu = chrono::NaiveDate::from_ymd_opt(2026, 11, 12).unwrap().and_hms_opt(13, 0, 0).unwrap().and_utc().timestamp();
        let mon = chrono::NaiveDate::from_ymd_opt(2026, 11, 9).unwrap().and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp();
        assert_eq!(Timeframe::W1.bucket(thu), mon);
    }

    #[test]
    fn front_month_codes() {
        let nov12 = chrono::NaiveDate::from_ymd_opt(2026, 11, 12).unwrap().and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp();
        assert_eq!(front_month("GC", "GJMQZ", nov12), "GCZ6");
        assert_eq!(front_month("ES", "HMUZ", nov12), "ESZ6");
        let dec28 = chrono::NaiveDate::from_ymd_opt(2026, 12, 28).unwrap().and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp();
        assert_eq!(front_month("ES", "HMUZ", dec28), "ESH7");
        // an index future trades into its own month: December stays in front until about the 10th
        let day = |m: u32, d: u32| chrono::NaiveDate::from_ymd_opt(2026, m, d).unwrap().and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp();
        assert_eq!(front_month("ES", "HMUZ", day(11, 25)), "ESZ6");
        assert_eq!(front_month("NQ", "HMUZ", day(12, 5)), "NQZ6");
        assert_eq!(front_month("ES", "HMUZ", day(12, 12)), "ESH7");
        // gold leaves December before first notice and skips the thin October contract
        assert_eq!(front_month("GC", "GJMQZ", day(11, 25)), "GCG7");
        assert_eq!(front_month("GC", "GJMQZ", day(8, 15)), "GCZ6");
        // Bitcoin: the month's own contract until its last week
        assert_eq!(front_month("BTC", ALL_MONTHS, day(11, 14)), "BTCX6");
        assert_eq!(front_month("BTC", ALL_MONTHS, day(11, 28)), "BTCZ6");
        assert_eq!(front_month("BTC", ALL_MONTHS, day(12, 29)), "BTCF7");
        let btc = instruments().into_iter().find(|i| i.cfd == "BTCUSD").unwrap();
        assert!(market_open_for(&btc, day(11, 14)) && !market_open(day(11, 14)), "a Saturday");
        // the week opens at 17:00 New York: 21:00 UTC in summer, 22:00 UTC in winter
        let at = |m: u32, d: u32, h: u32| chrono::NaiveDate::from_ymd_opt(2026, m, d).unwrap().and_hms_opt(h, 30, 0).unwrap().and_utc().timestamp();
        assert!(market_open(at(7, 12, 21)) && !market_open(at(7, 12, 20)), "Sunday in July");
        assert!(!market_open(at(12, 13, 21)) && market_open(at(12, 13, 22)), "Sunday in December");
        assert!(!market_open(at(7, 17, 21)) && market_open(at(12, 18, 21)), "Friday evening");
        // a Saturday noon in November: gold opens on Sunday at 22:00 UTC, bitcoin is never closed
        let gold = instruments().into_iter().find(|i| i.cfd == "XAUUSD").unwrap();
        assert_eq!(closed_note(&gold, at(11, 14, 12)).as_deref(), Some("Sun 22:00 UTC · in 1d 9h"));
        assert_eq!(closed_note(&btc, at(11, 14, 12)), None);
        assert_eq!(closed_note(&gold, at(11, 16, 12)), None);
    }

    #[test]
    fn inverse_map_scales() {
        // 6J quoted 0.0065189 → USDJPY 153.40
        let m = PriceMap::detect(true, 0.0065189, 153.40);
        assert!((m.conv(0.0065189) - 153.40).abs() < 0.01, "{}", m.conv(0.0065189));
        // a feed that quotes 6J per 100 yen
        let m = PriceMap::detect(true, 0.65189, 153.40);
        assert!((m.conv(0.65189) - 153.40).abs() < 0.01);
        let m = PriceMap::detect(false, 3943.0, 3936.5);
        assert_eq!(m.scale, 1.0);
    }

    #[test]
    fn demo_clusters_hold_all_volume_and_flip_for_inverse() {
        for sym in ["XAUUSD", "USDJPY"] {
            let inst = instruments().into_iter().find(|i| i.cfd == sym).unwrap();
            let md = demo_data(&inst, Timeframe::H1, 200, 1_794_000_000);
            let map = PriceMap::detect(inst.inverse, md.fut.last().unwrap().c, md.cfd.last().unwrap().c);
            let al = align_futures(&md.cfd, &md.fut, Timeframe::H1, map);
            assert!(al.iter().all(|a| a.is_some()));
            let basis = basis_series(&md.cfd, &al, 20);
            let md = MarketData { map, ..md };
            let step = cluster_step(&md.cfd, 0.0, 12.0);
            let cl = build_clusters(&md, &al, &basis, Timeframe::H1, step);
            for i in 0..md.cfd.len() {
                let c = cl[i].as_ref().unwrap();
                let tot: f32 = c.bid.iter().sum::<f32>() + c.ask.iter().sum::<f32>();
                assert!((tot as f64 - md.fut[i].v).abs() < md.fut[i].v * 0.01 + 1.0);
                let d: f32 = c.ask.iter().sum::<f32>() - c.bid.iter().sum::<f32>();
                assert!((d as f64 - al[i].unwrap().delta).abs() < md.fut[i].v * 0.02 + 2.0, "{} delta {} vs {}", sym, d, al[i].unwrap().delta);
                // the cluster sits on the CFD candle, not at the futures price
                let mid = c.lo + c.step * c.bid.len() as f64 / 2.0;
                assert!(mid > md.cfd[i].l - (md.cfd[i].h - md.cfd[i].l) - 4.0 * step && mid < md.cfd[i].h + (md.cfd[i].h - md.cfd[i].l) + 4.0 * step, "{} bar {} mid {} candle {}..{}", sym, i, mid, md.cfd[i].l, md.cfd[i].h);
            }
        }
    }
}

// ---------------------------------------------------------------- bars not made by time

/// What closes a bar. The size is in price units (range, Renko), futures contracts (volume) or
/// price changes of the CFD (tick); 0 picks a size from the data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarMode {
    Time,
    Range(f64),
    Volume(f64),
    Tick(f64),
    Renko(f64),
}

impl BarMode {
    pub const NAMES: [&'static str; 5] = ["Time", "Range", "Volume", "Tick", "Renko"];
    pub fn kind(&self) -> usize {
        match self {
            BarMode::Time => 0,
            BarMode::Range(_) => 1,
            BarMode::Volume(_) => 2,
            BarMode::Tick(_) => 3,
            BarMode::Renko(_) => 4,
        }
    }
    pub fn size(&self) -> f64 {
        match self {
            BarMode::Time => 0.0,
            BarMode::Range(x) | BarMode::Volume(x) | BarMode::Tick(x) | BarMode::Renko(x) => *x,
        }
    }
    pub fn make(kind: usize, size: f64) -> BarMode {
        let s = if size.is_finite() { size.max(0.0) } else { 0.0 };
        match kind {
            1 => BarMode::Range(s),
            2 => BarMode::Volume(s),
            3 => BarMode::Tick(s),
            4 => BarMode::Renko(s),
            _ => BarMode::Time,
        }
    }
}

/// Bars built from time bars: the candles, and for each the time bars it is made of
/// (`None` for a further Renko brick of the same moment).
pub struct BuiltBars {
    pub bars: Vec<Bar>,
    pub src: Vec<Option<(usize, usize)>>,
    /// The size that was used (the automatic one when 0 was asked for).
    pub size: f64,
}

fn median(mut v: Vec<f64>) -> f64 {
    v.retain(|x| x.is_finite() && *x > 0.0);
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn join(cfd: &[Bar], a: usize, b: usize) -> Bar {
    let mut out = cfd[a];
    for x in &cfd[a + 1..=b] {
        out.h = out.h.max(x.h);
        out.l = out.l.min(x.l);
        out.c = x.c;
        out.v += x.v;
        out.delta += x.delta;
    }
    out
}

/// Joins time bars into range, volume, tick or Renko bars. `fut_vol` is the futures volume of
/// each time bar. The last bar is the one still forming.
pub fn build_bars(mode: BarMode, cfd: &[Bar], fut_vol: &[f64]) -> BuiltBars {
    let n = cfd.len();
    let mut out = BuiltBars { bars: Vec::new(), src: Vec::new(), size: mode.size() };
    if n == 0 || mode == BarMode::Time {
        out.bars = cfd.to_vec();
        out.src = (0..n).map(|i| Some((i, i))).collect();
        return out;
    }
    let tail = &cfd[n.saturating_sub(300)..];
    let typical = median(tail.iter().map(|b| b.h - b.l).collect());
    let auto = match mode {
        BarMode::Range(_) => typical * 3.0,
        BarMode::Renko(_) => typical,
        BarMode::Volume(_) => median(fut_vol[fut_vol.len().saturating_sub(300)..].to_vec()) * 5.0,
        _ => median(tail.iter().map(|b| b.v).collect()) * 5.0,
    };
    let mut size = if mode.size() > 0.0 { mode.size() } else { auto };
    if let BarMode::Renko(_) = mode {
        // a brick far smaller than the price moves would make millions of them
        let travel: f64 = cfd.windows(2).map(|w| (w[1].c - w[0].c).abs()).sum();
        if size > 0.0 && travel / size > 50_000.0 {
            size = travel / 50_000.0;
        }
    }
    out.size = size;
    if !(size > 0.0) {
        // nothing to measure with (no volume, a flat series): the time bars stay
        out.bars = cfd.to_vec();
        out.src = (0..n).map(|i| Some((i, i))).collect();
        return out;
    }
    if let BarMode::Renko(_) = mode {
        // bricks of one size from the closes; a turn needs the price to pass the far side of the last brick
        // the first brick grows from the level nearest the first open, the same way up and down
        let mut lo = (cfd[0].o / size).round() * size;
        let mut hi = lo;
        let mut start = 0;
        for i in 0..n {
            let c = cfd[i].c;
            let mut first = true;
            loop {
                let (o, cl) = if c >= hi + size {
                    (hi, hi + size)
                } else if c <= lo - size {
                    (lo, lo - size)
                } else {
                    break;
                };
                let src = join(cfd, start.min(i), i);
                let t = out.bars.last().map(|p: &Bar| (p.t + 1).max(if first { src.t } else { 0 })).unwrap_or(src.t);
                out.bars.push(Bar { t, o, c: cl, h: o.max(cl), l: o.min(cl), v: if first { src.v } else { 0.0 }, delta: if first { src.delta } else { 0.0 }, delta_is_real: src.delta_is_real });
                out.src.push(if first { Some((start.min(i), i)) } else { None });
                lo = o.min(cl);
                hi = o.max(cl);
                first = false;
                start = i + 1;
            }
        }
        if start < n {
            // the brick still forming: from the edge of the last one to the price now
            let src = join(cfd, start, n - 1);
            let o = if src.c >= hi { hi } else if src.c <= lo { lo } else { src.c };
            let t = out.bars.last().map(|p| (p.t + 1).max(src.t)).unwrap_or(src.t);
            out.bars.push(Bar { t, o, c: src.c, h: o.max(src.c), l: o.min(src.c), ..src });
            out.src.push(Some((start, n - 1)));
        }
        return out;
    }
    let mut start = 0;
    let (mut lo, mut hi, mut sum) = (f64::MAX, f64::MIN, 0.0);
    for i in 0..n {
        lo = lo.min(cfd[i].l);
        hi = hi.max(cfd[i].h);
        sum += match mode {
            BarMode::Volume(_) => fut_vol.get(i).cloned().filter(|v| v.is_finite()).unwrap_or(0.0),
            _ => cfd[i].v,
        };
        let full = match mode {
            BarMode::Range(_) => hi - lo >= size,
            _ => sum >= size,
        };
        if full || i == n - 1 {
            out.bars.push(join(cfd, start, i));
            out.src.push(Some((start, i)));
            start = i + 1;
            lo = f64::MAX;
            hi = f64::MIN;
            sum = 0.0;
        }
    }
    out
}

/// The futures bars of a group of time bars as one.
pub fn join_aligned(aligned: &[Option<Bar>], a: usize, b: usize) -> Option<Bar> {
    let mut out: Option<Bar> = None;
    for x in aligned.get(a..=b.min(aligned.len().saturating_sub(1)))?.iter().flatten() {
        match out.as_mut() {
            None => out = Some(*x),
            Some(o) => {
                o.h = o.h.max(x.h);
                o.l = o.l.min(x.l);
                o.c = x.c;
                o.v += x.v;
                o.delta += x.delta;
                o.delta_is_real &= x.delta_is_real;
            }
        }
    }
    out
}

/// The volume-at-price rows of a group of time bars as one cluster.
pub fn join_clusters(clusters: &[Option<Cluster>], a: usize, b: usize) -> Option<Cluster> {
    let list: Vec<&Cluster> = clusters.get(a..=b.min(clusters.len().saturating_sub(1)))?.iter().flatten().filter(|c| c.step > 0.0 && !c.bid.is_empty()).collect();
    let first = list.first()?;
    let step = first.step;
    let row = |p: f64| (p / step).round() as i64;
    let base = list.iter().map(|c| row(c.lo)).min()?;
    let top = list.iter().map(|c| row(c.lo) + c.bid.len() as i64).max()?;
    let len = (top - base).clamp(0, 8000) as usize;
    let mut out = Cluster { lo: base as f64 * step, step, bid: vec![0.0; len], ask: vec![0.0; len], even: false };
    for c in list {
        let off = (row(c.lo) - base) as usize;
        for k in 0..c.bid.len() {
            if off + k < len {
                out.bid[off + k] += c.bid[k];
                out.ask[off + k] += c.ask[k];
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod bar_tests {
    use super::*;

    fn bar(t: i64, o: f64, h: f64, l: f64, c: f64, v: f64) -> Bar {
        Bar { t, o, h, l, c, v, delta: 0.0, delta_is_real: false }
    }

    #[test]
    fn range_volume_tick_and_renko_bars() {
        // closes 101, 102, 103, 104, 101, 100 with ranges of 1
        let cfd: Vec<Bar> = [(100.0, 101.0), (101.0, 102.0), (102.0, 103.0), (103.0, 104.0), (104.0, 101.0), (101.0, 100.0)]
            .iter()
            .enumerate()
            .map(|(i, (o, c))| bar(i as i64 * 60, *o, o.max(*c), o.min(*c), *c, 10.0))
            .collect();
        let vol = vec![100.0, 100.0, 300.0, 50.0, 50.0, 50.0];
        let r = build_bars(BarMode::Range(2.0), &cfd, &vol);
        assert_eq!(r.src, vec![Some((0, 1)), Some((2, 3)), Some((4, 4)), Some((5, 5))]);
        assert_eq!((r.bars[0].o, r.bars[0].h, r.bars[0].c, r.bars[0].v), (100.0, 102.0, 102.0, 20.0));
        let v = build_bars(BarMode::Volume(200.0), &cfd, &vol);
        assert_eq!(v.src, vec![Some((0, 1)), Some((2, 2)), Some((3, 5))]);
        let t = build_bars(BarMode::Tick(30.0), &cfd, &vol);
        assert_eq!(t.src, vec![Some((0, 2)), Some((3, 5))]);
        // all the volume is still there, and the times only go forward
        for b in [&r, &v, &t] {
            assert_eq!(b.bars.iter().map(|x| x.v).sum::<f64>(), 60.0);
            assert!(b.bars.windows(2).all(|w| w[1].t > w[0].t));
        }
        // Renko, box 1: up bricks to 104, then the fall to 101 turns it (two bricks down), then one more
        let k = build_bars(BarMode::Renko(1.0), &cfd, &vol);
        let closes: Vec<f64> = k.bars.iter().map(|b| b.c).collect();
        assert_eq!(closes, vec![101.0, 102.0, 103.0, 104.0, 102.0, 101.0, 100.0]);
        assert!(k.bars.windows(2).all(|w| w[1].t > w[0].t));
        assert_eq!(k.src.iter().filter(|s| s.is_none()).count(), 1);
        assert_eq!(k.bars.iter().map(|x| x.v).sum::<f64>(), 60.0);
        // an automatic size gives fewer bars than there were, and time mode changes nothing
        assert!(build_bars(BarMode::Range(0.0), &cfd, &vol).bars.len() < cfd.len());
        assert_eq!(build_bars(BarMode::Time, &cfd, &vol).bars.len(), cfd.len());
        // rows of joined clusters add up on one grid
        let cl = vec![Some(Cluster { lo: 100.0, step: 1.0, bid: vec![1.0, 2.0], ask: vec![0.0, 1.0], even: false }), None, Some(Cluster { lo: 101.0, step: 1.0, bid: vec![5.0, 5.0], ask: vec![1.0, 1.0], even: false })];
        let j = join_clusters(&cl, 0, 2).unwrap();
        assert_eq!((j.lo, j.bid.clone(), j.ask.clone()), (100.0, vec![1.0, 7.0, 5.0], vec![0.0, 2.0, 1.0]));
    }
}
