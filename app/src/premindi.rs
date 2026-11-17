#![allow(dead_code)]
//! Rules of the premium indicators (premindi), written for hourly bars.
//!
//! The original makes these numbers on its own server, so none of them could be read from its
//! code. Every constant here was fitted on the server output the original saved on this
//! computer (its example charts and its chart cache); `MECHANICS.md` gives the fit of each one.
//! Constants marked "estimate" could not be fitted and are a reasoned guess.

use crate::data::Bar;
use crate::indicators::day_of;

/// Hourly ATR: plain average of (high - low) over the last 69 hourly bars = 3 sessions of 23.
pub const ATR_HOURS: usize = 69;
/// Fewest bars the hourly ATR is taken from while the chart is still short.
pub const ATR_MIN_HOURS: usize = 23;
/// Daily range D: average (session high - session low) of the previous 5 sessions.
pub const RANGE_SESSIONS: usize = 5;
/// Spread grades: candle body / hourly ATR.
pub const SPREAD_LIGHT: f64 = 1.0;
pub const SPREAD_DARK: f64 = 1.4;
pub const SPREAD_BLACK: f64 = 2.85;
/// "Blue" spread (approximate): a range of 3 ATR and more with a body under 1 ATR.
pub const SPREAD_BLUE_RANGE: f64 = 3.0;
/// Pin bars: wick / hourly ATR.
pub const PIN_LONG: f64 = 0.95;
pub const PIN_SHORT: f64 = 0.45;
/// A short pin's wick is at least this many bodies.
pub const PIN_BODIES: f64 = 2.0;
/// Next to a long wick, the other wick counts from this size (a double pin).
pub const PIN_OTHER: f64 = 0.6;
/// A volume mark: volume of at least 0.95 of the largest of the previous 56 hourly bars.
pub const VM_WINDOW: usize = 56;
pub const VM_SHARE: f64 = 0.95;
/// Grade of a mark: volume / average of the last 115 hourly bars (5 sessions).
pub const VM_MEAN: usize = 115;
pub const VM_DARK: f64 = 3.0;
pub const VM_BLACK: f64 = 5.5;
/// "Blue" = black and the largest of about a quarter (60 sessions); with a shorter chart, of
/// what is loaded, from 20 sessions on. Estimate: the saved charts are too short to fit it.
pub const VM_BLUE_BARS: usize = 1380;
pub const VM_BLUE_MIN_BARS: usize = 460;
/// Accumulation day: sum of bodies / (highest close - lowest close) of the session's hours.
pub const ACC_S: f64 = 3.45;
pub const ACC_MAX: f64 = 4.7;
/// Fewest hourly bars of a session for it to be judged.
pub const ACC_MIN_BARS: usize = 20;
/// Liquidity level: a swing with this many clear hourly bars on each side.
pub const SR_SIDE: usize = 100;
/// ... kept this many days after it is broken.
pub const SR_KEEP_DAYS: i64 = 14;
/// Volume level life: 6 calendar months; a top-rated one is prolonged for 30 days.
pub const VL_LIFE_DAYS: i64 = 183;
/// An hour makes a volume level when its volume mark is one of the two highest volumes of the
/// last 460 hourly bars (20 sessions): at most one of them is as high.
pub const VL_RECORD_BARS: usize = 460;
pub const VL_RECORD_RANK: usize = 1;
/// With less history than this no hour makes a level.
pub const VL_RECORD_MIN_BARS: usize = 115;
/// A session reached a level when price came within this share of the hourly ATR of it.
pub const TOUCH_ATR: f64 = 0.2;
/// Hourly closes beyond a level that a session is forgiven: with more of them it broke the level.
pub const HELD_CLOSES: usize = 1;
pub const PROLONG_DAYS: i64 = 30;
/// A global extreme stays marked for 23 hourly bars.
pub const QEXT_BARS: usize = 23;
/// Fewest bars of history before a bar may be called a global extreme.
pub const QEXT_MIN_BARS: usize = 230;
/// Intraday volume levels (estimates): a minute whose volume is the largest of the previous
/// 4 hours is "high", of the previous session (23 hours) "extreme".
pub const IVL_HIGH_SECS: i64 = 4 * 3600;
pub const IVL_EXTREME_SECS: i64 = 23 * 3600;
/// ... drawn for 24 hours (high) and 48 hours (extreme): the numbers 24, 48 and 3600 the original
/// keeps next to its minute-mark levels, and the lengths measured on its chart (2026-11-17).
pub const IVL_HIGH_LIFE: i64 = 24 * 3600;
pub const IVL_EXTREME_LIFE: i64 = 48 * 3600;

/// Hour of the day in New York (follows US daylight time).
pub fn ny_hour(t: i64) -> i64 {
    let off = if crate::data::us_daylight(t) { 4 } else { 5 };
    (t - off * 3600).rem_euclid(86400) / 3600
}

/// The 17:00 New York hour is the exchange's daily break: the original leaves it out of every
/// calculation (its session runs from 18:00 to the bar that starts at 16:00).
pub fn in_break(t: i64) -> bool {
    ny_hour(t) == 17
}

/// Sessions of hourly bars: (day, first index, last index, high, low).
pub fn sessions(h: &[Bar]) -> Vec<(i64, usize, usize, f64, f64)> {
    let mut out: Vec<(i64, usize, usize, f64, f64)> = Vec::new();
    for (i, b) in h.iter().enumerate() {
        let d = day_of(b.t);
        match out.last_mut() {
            Some(last) if last.0 == d => {
                last.2 = i;
                last.3 = last.3.max(b.h);
                last.4 = last.4.min(b.l);
            }
            _ => out.push((d, i, i, b.h, b.l)),
        }
    }
    out
}

/// Average range of the previous `len` sessions for each session (None for the first three).
pub fn daily_range(ranges: &[f64], len: usize) -> Vec<Option<f64>> {
    (0..ranges.len())
        .map(|k| {
            if k < 3 {
                return None;
            }
            let m = k.min(len.max(1));
            Some(ranges[k - m..k].iter().sum::<f64>() / m as f64)
        })
        .collect()
}

/// Hourly ATR of each bar (NaN while fewer than `ATR_MIN_HOURS` bars are known).
pub fn hour_atr(h: &[Bar], len: usize) -> Vec<f64> {
    let len = len.max(1);
    let mut out = vec![f64::NAN; h.len()];
    let mut sum = 0.0;
    for i in 0..h.len() {
        sum += h[i].h - h[i].l;
        if i >= len {
            sum -= h[i - len].h - h[i - len].l;
        }
        let m = (i + 1).min(len);
        if m >= ATR_MIN_HOURS.min(len) {
            out[i] = sum / m as f64;
        }
    }
    out
}

/// Spread grade of a bar: 0 ordinary, 1 above average, 2 high, 3 extreme, 4 "blue" (a small
/// body in a very wide bar).
pub fn spread_grade(b: &Bar, atr: f64) -> u8 {
    if !(atr > 0.0) {
        return 0;
    }
    let body = (b.c - b.o).abs() / atr;
    if (b.h - b.l) / atr >= SPREAD_BLUE_RANGE && body < SPREAD_LIGHT {
        4
    } else if body >= SPREAD_BLACK {
        3
    } else if body >= SPREAD_DARK {
        2
    } else if body >= SPREAD_LIGHT {
        1
    } else {
        0
    }
}

/// A pin bar: strength of the upper and of the lower wick (0 none, 1 short, 2 long) and whether
/// it is a "candle pin" (a body of 1 ATR and more that is longer than both wicks).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pin {
    pub upper: u8,
    pub lower: u8,
    pub candle: bool,
}

pub fn pin(b: &Bar, atr: f64, long: f64, short: f64) -> Option<Pin> {
    if !(atr > 0.0) {
        return None;
    }
    let body = (b.c - b.o).abs() / atr;
    let up = (b.h - b.o.max(b.c)) / atr;
    let dn = (b.o.min(b.c) - b.l) / atr;
    let level = |w: f64| {
        if w >= long {
            2
        } else if w >= short && w >= PIN_BODIES * body {
            1
        } else {
            0
        }
    };
    let (mut u, mut l) = (level(up), level(dn));
    if u == 0 && l == 0 {
        return None;
    }
    // next to a long wick the other one counts from 0.6 ATR
    if u == 2 && l == 0 && dn >= PIN_OTHER {
        l = 1;
    }
    if l == 2 && u == 0 && up >= PIN_OTHER {
        u = 1;
    }
    Some(Pin { upper: u, lower: l, candle: u.max(l) == 2 && body >= 1.0 && up.max(dn) < body })
}

/// Volume mark of each hourly bar (`v` = exchange volume): 0 none, 1 above average, 2 high for
/// the week, 3 a record of the week, 4 very high, 5 extremely high.
pub fn vol_marks(h: &[Bar]) -> Vec<u8> {
    let v: Vec<f64> = h.iter().map(|b| if b.v.is_finite() { b.v } else { 0.0 }).collect();
    let mut out = vec![0u8; h.len()];
    for k in VM_WINDOW..h.len() {
        if v[k] <= 0.0 {
            continue;
        }
        let top = v[k - VM_WINDOW..k].iter().cloned().fold(0.0, f64::max);
        if top <= 0.0 || v[k] < VM_SHARE * top {
            continue;
        }
        let from = (k + 1).saturating_sub(VM_MEAN);
        let mean = v[from..=k].iter().sum::<f64>() / (k + 1 - from) as f64;
        let r = v[k] / mean.max(1e-12);
        let record = v[from..k].iter().all(|x| *x < v[k]);
        out[k] = if r >= VM_BLACK {
            let back = k.min(VM_BLUE_BARS);
            if k >= VM_BLUE_MIN_BARS && v[k - back..k].iter().all(|x| *x < v[k]) {
                5
            } else {
                4
            }
        } else if r >= VM_DARK {
            if record {
                3
            } else {
                2
            }
        } else {
            1
        };
    }
    out
}

/// Accumulation days: (last bar of the session, grade 1 average / 2 increased potential).
/// The session still running is not judged.
pub fn accumulation(h: &[Bar], sess: &[(i64, usize, usize, f64, f64)]) -> Vec<(usize, u8)> {
    let mut out = Vec::new();
    for s in sess.iter().take(sess.len().saturating_sub(1)) {
        if s.2 + 1 - s.1 < ACC_MIN_BARS {
            continue;
        }
        let bars = &h[s.1..=s.2];
        let bodies: f64 = bars.iter().map(|b| (b.c - b.o).abs()).sum();
        let hi = bars.iter().map(|b| b.c).fold(f64::MIN, f64::max);
        let lo = bars.iter().map(|b| b.c).fold(f64::MAX, f64::min);
        if hi - lo <= 0.0 {
            continue;
        }
        let x = bodies / (hi - lo);
        if x >= ACC_MAX {
            out.push((s.2, 2));
        } else if x >= ACC_S {
            out.push((s.2, 1));
        }
    }
    out
}

/// What one session did with a level.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DayState {
    /// Price did not reach it.
    Away,
    /// Reached and held: (bar of the first touch, came from below = resistance).
    Held(usize, bool),
    /// More than one hourly bar closed beyond it: (the bar whose close broke it).
    Broken(usize),
}

/// Bars `from..=to` of a session that opened at `open`, against a level. The session reached the
/// level when a bar came within `tol` of it from the side of the open. One hourly close on the
/// far side is forgiven; a second one breaks the level.
pub fn day_state(h: &[Bar], open: f64, from: usize, to: usize, price: f64, tol: f64) -> DayState {
    if from > to || to >= h.len() {
        return DayState::Away;
    }
    let below = open < price;
    let Some(touch) = (from..=to).find(|&i| if below { h[i].h >= price - tol } else { h[i].l <= price + tol }) else { return DayState::Away };
    match (touch..=to).filter(|&i| if below { h[i].c > price } else { h[i].c < price }).nth(HELD_CLOSES) {
        Some(i) => DayState::Broken(i),
        None => DayState::Held(touch, below),
    }
}

/// How near a session has to come to a level to have reached it: a share of the hourly ATR at
/// the session's first bar.
fn touch_tol(atr: &[f64], first: usize) -> f64 {
    atr.get(first).cloned().filter(|a| a.is_finite()).unwrap_or(0.0) * TOUCH_ATR
}

/// A liquidity level (support / resistance).
#[derive(Clone, Copy, Debug)]
pub struct SrLevel {
    pub price: f64,
    /// The swing bar.
    pub at: usize,
    pub resistance: bool,
    /// Bar whose close broke it.
    pub broken: Option<usize>,
    /// Last bar it is drawn on (None: still alive at the end of the chart).
    pub to: Option<usize>,
}

/// Swing highs and lows with no more extreme bar for `side` bars on each side. A level is broken
/// by a session with more than one hourly close beyond it, and is kept for `keep_days` more days.
pub fn sr_levels(h: &[Bar], side: usize, keep_days: i64) -> Vec<SrLevel> {
    let n = h.len();
    let side = side.max(1);
    let mut out = Vec::new();
    if n < 2 * side + 1 {
        return out;
    }
    // the session each bar belongs to
    let mut day = vec![0usize; n];
    for (k, x) in sessions(h).iter().enumerate() {
        for d in day[x.1..=x.2].iter_mut() {
            *d = k + 1;
        }
    }
    for i in side..n - side {
        for resistance in [true, false] {
            let p = if resistance { h[i].h } else { h[i].l };
            let clear = if resistance {
                h[i - side..i].iter().all(|b| b.h < p) && h[i + 1..=i + side].iter().all(|b| b.h <= p)
            } else {
                h[i - side..i].iter().all(|b| b.l > p) && h[i + 1..=i + side].iter().all(|b| b.l >= p)
            };
            if !clear {
                continue;
            }
            // broken by the session's second hourly close beyond it (one is forgiven)
            let (mut cur, mut closes, mut broken) = (usize::MAX, 0usize, None);
            for j in i + side + 1..n {
                if day[j] != cur {
                    cur = day[j];
                    closes = 0;
                }
                if if resistance { h[j].c > p } else { h[j].c < p } {
                    closes += 1;
                    if closes > HELD_CLOSES {
                        broken = Some(j);
                        break;
                    }
                }
            }
            let to = broken.and_then(|j| {
                let end = h[j].t + keep_days * 86400;
                (j..n).find(|&k| h[k].t >= end).map(|k| k - 1)
            });
            out.push(SrLevel { price: p, at: i, resistance, broken, to });
        }
    }
    out
}

/// A volume level.
#[derive(Clone, Copy, Debug)]
pub struct VolLevel {
    pub price: f64,
    /// The hour that made it (for a prolonged level: the first bar of its new life).
    pub at: usize,
    /// Last bar it is drawn on (None: alive at the end of the chart).
    pub to: Option<usize>,
    /// Sessions in which price reached it and it held.
    pub touches: u32,
    /// Top rated among the levels alive at the end of the chart.
    pub top: bool,
    pub prolonged: bool,
}

/// The hours that make a volume level: a marked hour whose volume is one of the two highest of
/// the last 460 hourly bars.
pub fn level_hours(h: &[Bar], marks: &[u8]) -> Vec<bool> {
    let v: Vec<f64> = h.iter().map(|b| if b.v.is_finite() { b.v } else { 0.0 }).collect();
    (0..h.len())
        .map(|k| marks[k] > 0 && k >= VL_RECORD_MIN_BARS && v[k - k.min(VL_RECORD_BARS)..k].iter().filter(|x| **x >= v[k]).count() <= VL_RECORD_RANK)
        .collect()
}

/// Volume levels: the close of each hour of `makers`, alive for `life_days`. Every session that
/// reaches a level and holds it adds one to its rating, the rest of the session that made it
/// included; a session that broke it adds nothing and the level stays. A level that is top rated
/// when its life ends is prolonged for 30 days, rating from 0.
pub fn vol_levels(h: &[Bar], makers: &[bool], sess: &[(i64, usize, usize, f64, f64)], life_days: i64) -> Vec<VolLevel> {
    struct Live {
        lv: VolLevel,
        end: i64,
    }
    let atr = hour_atr(h, ATR_HOURS);
    let mut live: Vec<Live> = Vec::new();
    let mut done: Vec<VolLevel> = Vec::new();
    for s in sess {
        let start = h[s.1].t;
        let open = h[s.1].o;
        // lives that ended before this session; the top rated one goes on as a prolonged level
        let best = live.iter().map(|l| l.lv.touches).max().unwrap_or(0);
        let mut k = 0;
        while k < live.len() {
            if live[k].end > start {
                k += 1;
                continue;
            }
            let mut old = live.remove(k);
            old.lv.to = Some(s.1.saturating_sub(1));
            if !old.lv.prolonged && old.lv.touches > 0 && old.lv.touches == best {
                live.push(Live { lv: VolLevel { price: old.lv.price, at: s.1, to: None, touches: 0, top: false, prolonged: true }, end: old.end + PROLONG_DAYS * 86400 });
            }
            done.push(old.lv);
        }
        // the levels alive at the open against this session
        let tol = touch_tol(&atr, s.1);
        for l in live.iter_mut() {
            if let DayState::Held(..) = day_state(h, open, s.1, s.2, l.lv.price, tol) {
                l.lv.touches += 1;
            }
        }
        // the levels this session makes, against the hours left of it
        for i in s.1..=s.2 {
            if makers[i] {
                let held = matches!(day_state(h, open, i + 1, s.2, h[i].c, f64::INFINITY), DayState::Held(..));
                live.push(Live { lv: VolLevel { price: h[i].c, at: i, to: None, touches: held as u32, top: false, prolonged: false }, end: h[i].t + life_days * 86400 });
            }
        }
    }
    let best = live.iter().map(|l| l.lv.touches).max().unwrap_or(0);
    for mut l in live {
        l.lv.top = best > 0 && l.lv.touches == best;
        done.push(l.lv);
    }
    done
}

/// Reactions of price to levels: (bar of the touch, level price, towards buying, confirmed,
/// index of the session in `sess`, index of the level in `levels`), by the bar of the touch.
/// `levels` = (price, first bar it can be reacted to, last bar). A session that reached a level
/// and held it (see `day_state`) reacted to it; the session still running is unconfirmed.
pub fn reactions(h: &[Bar], sess: &[(i64, usize, usize, f64, f64)], levels: &[(f64, usize, Option<usize>)]) -> Vec<(usize, f64, bool, bool, usize, usize)> {
    let mut out = Vec::new();
    let atr = hour_atr(h, ATR_HOURS);
    for (li, (price, from, to)) in levels.iter().cloned().enumerate() {
        for (k, s) in sess.iter().enumerate() {
            if s.1 <= from || to.map(|t| s.1 > t).unwrap_or(false) {
                continue;
            }
            if let DayState::Held(i, resistance) = day_state(h, h[s.1].o, s.1, s.2, price, touch_tol(&atr, s.1)) {
                out.push((i, price, !resistance, k + 1 < sess.len(), k, li));
            }
        }
    }
    out.sort_by_key(|r| r.0);
    out
}

/// Start (unix seconds, UTC midnight) of the futures quarter that holds `t`: the Monday before
/// the third Wednesday of March, June, September and December, when the front contract stops
/// trading (estimate: the original restarts its count in those weeks).
pub fn quarter_start(t: i64) -> i64 {
    use chrono::{Datelike, NaiveDate};
    let date = chrono::DateTime::from_timestamp(t, 0).unwrap_or_default().date_naive();
    let roll = |year: i32, month: u32| -> i64 {
        let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap_or_default();
        let to_wed = (3 + 7 - first.weekday().num_days_from_sunday() as i64) % 7;
        let third_wed = first + chrono::Duration::days(to_wed + 14);
        (third_wed - chrono::Duration::days(2)).and_hms_opt(0, 0, 0).unwrap_or_default().and_utc().timestamp()
    };
    let mut best = i64::MIN;
    for year in date.year() - 1..=date.year() {
        for month in [3, 6, 9, 12] {
            let r = roll(year, month);
            if r <= t {
                best = best.max(r);
            }
        }
    }
    best
}

/// Global extremes: (bar, is a high, last bar it stays marked on). A bar is one when it makes
/// the highest high (lowest low) since the start of the quarter before the current one, so
/// the look-back is 3 to 6 months. A newer extreme of the same side ends the mark of the older.
pub fn global_extremes(h: &[Bar], shown: usize) -> Vec<(usize, bool, usize)> {
    let n = h.len();
    let mut out: Vec<(usize, bool, usize)> = Vec::new();
    let mut from = 0usize;
    let mut cycle = i64::MIN;
    let (mut hi, mut lo) = (f64::MIN, f64::MAX);
    for i in 0..n {
        let q = quarter_start(quarter_start(h[i].t) - 1);
        if q != cycle {
            cycle = q;
            from = h[..i].partition_point(|b| b.t < q);
            hi = h[from..i].iter().map(|b| b.h).fold(f64::MIN, f64::max);
            lo = h[from..i].iter().map(|b| b.l).fold(f64::MAX, f64::min);
        }
        if i - from >= QEXT_MIN_BARS {
            for top in [true, false] {
                let fresh = if top { h[i].h > hi } else { h[i].l < lo };
                if fresh {
                    if let Some(prev) = out.iter_mut().rev().find(|e| e.1 == top) {
                        prev.2 = prev.2.min(i - 1);
                    }
                    out.push((i, top, (i + shown).min(n - 1)));
                }
            }
        }
        hi = hi.max(h[i].h);
        lo = lo.min(h[i].l);
    }
    out
}

/// Intraday volume levels from fine bars of `step` seconds (`v` = exchange volume, `c` = the
/// price the level is drawn at): (bar, 1 high / 2 extreme).
pub fn minute_marks(m: &[Bar], step: i64) -> Vec<(usize, u8)> {
    let step = step.max(1);
    let (wh, we) = ((IVL_HIGH_SECS / step).max(2) as usize, (IVL_EXTREME_SECS / step).max(4) as usize);
    let mut out = Vec::new();
    for k in wh..m.len() {
        let v = m[k].v;
        if !(v > 0.0) {
            continue;
        }
        // how far back this volume is the largest
        let mut back = 0;
        while back < we && back < k && !(m[k - 1 - back].v >= v) {
            back += 1;
        }
        if back >= we {
            out.push((k, 2));
        } else if back >= wh {
            out.push((k, 1));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(t: i64, o: f64, h: f64, l: f64, c: f64, v: f64) -> Bar {
        Bar { t, o, h, l, c, v, delta: 0.0, delta_is_real: false }
    }
    /// Flat hourly bars of range 1 around 100, from a Monday 00:00 UTC.
    fn flat(n: usize) -> Vec<Bar> {
        (0..n).map(|i| bar(1_762_128_000 + i as i64 * 3600, 100.0, 100.5, 99.5, 100.0, 100.0)).collect()
    }

    #[test]
    fn spread_is_graded_by_body_over_atr() {
        let b = |o: f64, c: f64, h: f64, l: f64| bar(0, o, h, l, c, 0.0);
        assert_eq!(spread_grade(&b(100.0, 100.9, 101.0, 100.0), 1.0), 0);
        assert_eq!(spread_grade(&b(100.0, 101.2, 101.3, 100.0), 1.0), 1);
        assert_eq!(spread_grade(&b(100.0, 101.5, 101.6, 100.0), 1.0), 2);
        assert_eq!(spread_grade(&b(100.0, 103.0, 103.1, 100.0), 1.0), 3);
        // a small body in a bar of 3 ATR
        assert_eq!(spread_grade(&b(100.0, 100.5, 102.0, 99.0), 1.0), 4);
        assert_eq!(spread_grade(&b(100.0, 103.0, 103.1, 100.0), f64::NAN), 0);
    }

    #[test]
    fn pins_follow_the_wick_rules() {
        let b = |o: f64, c: f64, h: f64, l: f64| bar(0, o, h, l, c, 0.0);
        let p = |x: &Bar| pin(x, 1.0, PIN_LONG, PIN_SHORT);
        // a lower wick of half an ATR with a small body: a short pin from below
        assert_eq!(p(&b(100.0, 100.1, 100.15, 99.5)), Some(Pin { upper: 0, lower: 1, candle: false }));
        // the same wick under a body it is not twice as long as: nothing
        assert_eq!(p(&b(100.0, 100.4, 100.45, 99.5)), None);
        // a wick of one ATR is a long pin whatever the body
        assert_eq!(p(&b(100.0, 99.6, 101.0, 99.55)), Some(Pin { upper: 2, lower: 0, candle: false }));
        // a long wick and 0.6 ATR on the other side: both
        assert_eq!(p(&b(100.0, 100.1, 101.1, 99.4)), Some(Pin { upper: 2, lower: 1, candle: false }));
        // a body longer than its long wick
        assert_eq!(p(&b(100.0, 101.5, 102.5, 100.0)).map(|x| x.candle), Some(true));
    }

    #[test]
    fn hourly_atr_is_a_plain_average_of_ranges() {
        let mut h = flat(100);
        h[99].h = 170.0; // range 70.5 instead of 1
        let a = hour_atr(&h, ATR_HOURS);
        assert!(a[10].is_nan());
        assert!((a[98] - 1.0).abs() < 1e-9);
        assert!((a[99] - (68.0 + 70.5) / 69.0).abs() < 1e-9);
    }

    #[test]
    fn volume_marks_grade_by_the_week_average() {
        let mut h = flat(200);
        h[150].v = 250.0; // 2.5 x the average: above average
        h[160].v = 400.0; // 4 x, a record of the week
        h[170].v = 390.0; // 4 x, but 160 was larger
        h[180].v = 900.0; // far above
        let m = vol_marks(&h);
        assert_eq!((m[150], m[160], m[170], m[180]), (1, 3, 2, 4));
        // 0.95 of the largest of the last 56 is enough; an ordinary bar after a spike is not marked
        assert_eq!(m[181], 0);
        // nothing is marked before 56 bars are known
        assert!(m[..VM_WINDOW].iter().all(|x| *x == 0));
    }

    #[test]
    fn a_quiet_session_of_busy_bars_is_an_accumulation_day() {
        // bars that travel 1 up, 1 down: bodies add up, closes stay inside 1
        let mut h: Vec<Bar> = Vec::new();
        for i in 0..69 {
            let up = i % 2 == 0;
            let (o, c) = if up { (100.0, 101.0) } else { (101.0, 100.0) };
            // 2025-11-03 23:00 UTC is 18:00 New York: the start of a session
            h.push(bar(1_762_210_800 + i as i64 * 3600 + (i as i64 / 23) * 3600, o, 101.2, 99.8, c, 1.0));
        }
        let s = sessions(&h);
        assert_eq!(s.len(), 3, "three sessions of 23 bars");
        let acc = accumulation(&h, &s);
        // the running (last) session is not judged
        assert_eq!(acc, vec![(22, 2), (45, 2)]);
        // a session that trends is not one
        let mut t = h.clone();
        for (k, b) in t.iter_mut().enumerate().take(23) {
            *b = bar(b.t, 100.0 + k as f64, 101.2 + k as f64, 99.8 + k as f64, 101.0 + k as f64, 1.0);
        }
        assert_eq!(accumulation(&t, &sessions(&t)), vec![(45, 2)]);
    }

    #[test]
    fn a_level_is_held_or_broken_by_hourly_closes() {
        let mut h = flat(10);
        // price below 102: a bar reaches it and closes back
        h[4].h = 102.3;
        assert_eq!(day_state(&h, 100.0, 0, 9, 102.0, 0.0), DayState::Held(4, true));
        // one later hour closes above: forgiven
        h[7] = bar(h[7].t, 100.0, 103.0, 100.0, 102.5, 1.0);
        assert_eq!(day_state(&h, 100.0, 0, 9, 102.0, 0.0), DayState::Held(4, true));
        // a second one breaks it
        h[9] = bar(h[9].t, 100.0, 103.0, 100.0, 102.1, 1.0);
        assert_eq!(day_state(&h, 100.0, 0, 9, 102.0, 0.0), DayState::Broken(9));
        assert_eq!(day_state(&h, 100.0, 0, 9, 110.0, 0.0), DayState::Away);
        // coming near enough is a touch
        assert_eq!(day_state(&h, 100.0, 0, 3, 100.6, 0.0), DayState::Away);
        assert_eq!(day_state(&h, 100.0, 0, 3, 100.6, 0.15), DayState::Held(0, true));
    }

    #[test]
    fn swings_become_levels_and_leave_two_weeks_after_a_break() {
        let mut h = flat(900);
        h[200].h = 105.0; // a swing high, 100 clear bars each side
        h[250].l = 95.0; // a swing low
        h[500] = bar(h[500].t, 100.0, 106.0, 100.0, 105.5, 1.0); // closes above the high
        for b in h.iter_mut().skip(501) {
            *b = bar(b.t, 105.5, 106.0, 105.0, 105.5, 1.0);
        }
        let lv = sr_levels(&h, 100, 14);
        let top = lv.iter().find(|l| l.resistance && l.at == 200).expect("the swing high is a level");
        assert_eq!((top.price, top.broken), (105.0, Some(501))); // the second close above breaks it
        // 14 days = 336 hourly bars later it is gone
        assert_eq!(top.to, Some(501 + 336 - 1));
        let low = lv.iter().find(|l| !l.resistance && l.at == 250).expect("the swing low is a level");
        assert_eq!((low.broken, low.to), (None, None));
    }

    #[test]
    fn volume_levels_are_rated_by_the_days_that_held_them() {
        // sessions of 23 hourly bars from 18:00 New York
        let mut h: Vec<Bar> = (0..23 * 4).map(|i| bar(1_762_210_800 + (i as i64 + i as i64 / 23) * 3600, 100.0, 100.5, 99.5, 100.0, 100.0)).collect();
        let mut marks = vec![false; h.len()];
        // a level-making hour in the first session closes at 103
        h[10] = bar(h[10].t, 100.0, 103.2, 100.0, 103.0, 900.0);
        marks[10] = true;
        // the rest of that session holds it; sessions 2 and 4 reach 103 and come back
        h[23 + 5].h = 103.1;
        h[23 * 3 + 5].h = 103.4;
        let s = sessions(&h);
        assert_eq!(s.len(), 4);
        let lv = vol_levels(&h, &marks, &s, VL_LIFE_DAYS);
        assert_eq!(lv.len(), 1);
        assert_eq!((lv[0].price, lv[0].at, lv[0].touches, lv[0].top, lv[0].to), (103.0, 10, 3, true, None));
        // the reactions are the same two days, towards selling; the one of the running session is not confirmed yet
        let r = reactions(&h, &s, &[(103.0, 10, None)]);
        assert_eq!(r, vec![(23 + 5, 103.0, false, true, 1, 0), (23 * 3 + 5, 103.0, false, false, 3, 0)]);
        // a second level at the same price is told apart by its index, not by its price
        let two = reactions(&h, &s, &[(103.0, 10, None), (103.0, 23 * 2, None)]);
        assert_eq!(two.iter().map(|r| (r.4, r.5)).collect::<Vec<_>>(), vec![(1, 0), (3, 0), (3, 1)]);
        // no such hour, no level
        assert!(vol_levels(&h, &vec![false; h.len()], &s, VL_LIFE_DAYS).is_empty());
        // a life of one day: it ends before the third session; top rated, the level is prolonged
        // and its rating starts again
        let short = vol_levels(&h, &marks, &s, 1);
        assert_eq!(short.len(), 2);
        assert!(short[0].to == Some(45) && !short[0].prolonged && short[0].touches == 2);
        assert!(short[1].prolonged && short[1].price == 103.0 && short[1].at == 46 && short[1].touches == 1);
    }

    #[test]
    fn a_level_is_made_by_one_of_the_two_highest_volumes_of_twenty_sessions() {
        let mut h = flat(600);
        let mut marks = vec![0u8; h.len()];
        for (i, v) in [(200usize, 900.0), (300, 800.0), (400, 700.0), (590, 850.0)] {
            h[i].v = v;
            marks[i] = 3;
        }
        let made = level_hours(&h, &marks);
        // 200: the record; 300: second; 400: third of the 460 bars before it; 590: only the
        // hour 200 was higher
        assert_eq!((made[200], made[300], made[400], made[590]), (true, true, false, true));
        // an unmarked hour makes nothing, whatever its volume
        assert!(!made[100]);
    }

    #[test]
    fn quarters_start_on_the_monday_before_the_third_wednesday() {
        let ts = |y: i32, m: u32, d: u32| chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp();
        let day = |t: i64| chrono::DateTime::from_timestamp(t, 0).unwrap().format("%Y-%m-%d").to_string();
        // third Wednesdays: 19 March 2025, 18 June 2025, 17 December 2025
        assert_eq!(day(quarter_start(ts(2025, 4, 1))), "2025-03-17");
        assert_eq!(day(quarter_start(ts(2025, 6, 16))), "2025-06-16");
        assert_eq!(day(quarter_start(ts(2025, 6, 15))), "2025-03-17");
        assert_eq!(day(quarter_start(ts(2026, 1, 5))), "2025-12-15");
    }

    #[test]
    fn a_global_extreme_is_marked_for_23_bars() {
        let mut h = flat(600);
        h[400].h = 120.0;
        h[410].h = 125.0;
        h[500].l = 80.0;
        let e = global_extremes(&h, QEXT_BARS);
        assert_eq!(e, vec![(400, true, 409), (410, true, 433), (500, false, 523)]);
    }

    #[test]
    fn minute_marks_are_records_of_four_hours_and_of_a_session() {
        let mut m: Vec<Bar> = (0..3000).map(|i| bar(i as i64 * 60, 1.0, 1.0, 1.0, 1.0, 10.0 + (i % 7) as f64)).collect();
        m[1000].v = 50.0; // nothing as large in 4 hours, and the chart is shorter than a session before it
        m[1100].v = 40.0; // 1000 was larger and is 100 minutes back
        m[2900].v = 60.0; // the largest of the whole previous session
        m[2950].v = 30.0;
        let marks = minute_marks(&m, 60);
        assert_eq!(marks, vec![(1000, 1), (2900, 2)]);
    }

    /// The rules against the original's own saved output (its example charts on this computer):
    /// run with `cargo test -- --ignored premindi_rules_match`.
    #[test]
    #[ignore]
    fn premindi_rules_match_the_saved_example_charts() {
        let dir = std::path::PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join(".uniqunits").join("guidebook_charts");
        let Ok(list) = std::fs::read_dir(&dir) else {
            eprintln!("no saved charts in {:?}", dir);
            return;
        };
        let num = |v: &serde_json::Value| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok()));
        let (mut atr_n, mut atr_err) = (0usize, 0.0f64);
        let (mut spread_n, mut spread_ok) = (0usize, 0usize);
        let (mut pin_n, mut pin_ok) = (0usize, 0usize);
        let (mut band_n, mut band_err) = (0usize, 0.0f64);
        let (mut vm_hit, mut vm_false, mut vm_miss) = (0usize, 0usize, 0usize);
        let (mut acc_n, mut acc_ok) = (0usize, 0usize);
        for f in list.flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            // direct pairs only: the inverted ones are computed on 1 / price
            if !name.ends_with("_indicators.json") || !["EURUSD", "GBPUSD", "AUDUSD", "NZDUSD"].iter().any(|s| name.starts_with(s)) {
                continue;
            }
            let read = |p: std::path::PathBuf| std::fs::read_to_string(p).ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
            let (Some(ind), Some(candles)) = (read(f.path()), read(dir.join(name.replace("_indicators", "")))) else { continue };
            let Some(cs) = candles.as_array() else { continue };
            let hours: std::collections::HashMap<i64, &serde_json::Value> = ind["hours"].as_array().map(|a| a.iter().filter_map(|x| Some((x["ts"].as_i64()? / 1000, x))).collect()).unwrap_or_default();
            // hourly charts only, the break hour left out as the original does
            if cs.iter().any(|c| c["ts"].as_i64().unwrap_or(1) % 3_600_000 != 0) {
                continue;
            }
            let h: Vec<Bar> = cs
                .iter()
                .filter_map(|c| {
                    let t = c["ts"].as_i64()? / 1000;
                    if in_break(t) {
                        return None;
                    }
                    Some(bar(t, num(&c["o"])?, num(&c["h"])?, num(&c["l"])?, num(&c["c"])?, hours.get(&t).and_then(|x| num(&x["volume"])).unwrap_or(f64::NAN)))
                })
                .collect();
            let atr = hour_atr(&h, ATR_HOURS);
            let sess = sessions(&h);
            let d = daily_range(&sess.iter().map(|s| s.3 - s.4).collect::<Vec<_>>(), RANGE_SESSIONS);
            let marks = vol_marks(&h);
            for (k, s) in sess.iter().enumerate() {
                let (mut lo, mut hi) = (f64::MAX, f64::MIN);
                for i in s.1..=s.2 {
                    lo = lo.min(h[i].l);
                    hi = hi.max(h[i].h);
                    let Some(x) = hours.get(&h[i].t) else { continue };
                    // the bands need 5 whole sessions before this one
                    if let (Some(dd), true, Some(up), Some(dn)) = (d[k], k >= RANGE_SESSIONS + 1, num(&x["atrRUp"]), num(&x["atrRDn"])) {
                        band_n += 2;
                        band_err += ((lo + dd - up).abs() + (hi - dd - dn).abs()) / dd;
                    }
                    if i + 1 < ATR_HOURS {
                        continue;
                    }
                    if let Some(a) = num(&x["atr"]) {
                        atr_n += 1;
                        atr_err += (atr[i] - a).abs() / a;
                    }
                    let want = match x["spread"].as_str() {
                        Some("LIGHT_GREY") => 1,
                        Some("DARK_GREY") => 2,
                        Some("BLACK") => 3,
                        Some("BLUE") => 4,
                        _ => 0,
                    };
                    spread_n += 1;
                    spread_ok += (spread_grade(&h[i], atr[i]) == want) as usize;
                    pin_n += 1;
                    pin_ok += (pin(&h[i], atr[i], PIN_LONG, PIN_SHORT).is_some() == x["pinBar"].as_str().is_some()) as usize;
                    if i >= VM_MEAN {
                        match (marks[i] > 0, x["volMark"].as_str().is_some()) {
                            (true, true) => vm_hit += 1,
                            (true, false) => vm_false += 1,
                            (false, true) => vm_miss += 1,
                            _ => {}
                        }
                    }
                }
            }
            let qubes: std::collections::HashMap<i64, u8> = ind["qubes"].as_array().map(|a| a.iter().filter_map(|q| Some((q["timestamp"].as_i64()? / 1000, if q["mark"].as_str()? == "QUBE_MAX" { 2 } else { 1 }))).collect()).unwrap_or_default();
            let ours: std::collections::HashMap<i64, u8> = accumulation(&h, &sess).into_iter().map(|(i, g)| (h[i].t, g)).collect();
            for s in sess.iter().take(sess.len().saturating_sub(1)).filter(|s| s.2 + 1 - s.1 == 23) {
                let t = h[s.2].t;
                acc_n += 1;
                acc_ok += (qubes.get(&t).cloned().unwrap_or(0) == ours.get(&t).cloned().unwrap_or(0)) as usize;
            }
        }
        let pc = |a: usize, b: usize| 100.0 * a as f64 / b.max(1) as f64;
        eprintln!("hourly ATR: {} bars, mean error {:.2}%", atr_n, 100.0 * atr_err / atr_n.max(1) as f64);
        eprintln!("ATR range boundaries: {} values, mean error {:.2}% of the daily range", band_n, 100.0 * band_err / band_n.max(1) as f64);
        eprintln!("spread grade: {} bars, {:.1}% the same", spread_n, pc(spread_ok, spread_n));
        eprintln!("pin bar present or not: {} bars, {:.1}% the same", pin_n, pc(pin_ok, pin_n));
        eprintln!("volume mark present: {} same, {} only ours, {} only theirs", vm_hit, vm_false, vm_miss);
        eprintln!("accumulation day grade: {} sessions, {:.1}% the same", acc_n, pc(acc_ok, acc_n));
        assert!(atr_n > 1000 && atr_err / (atr_n as f64) < 0.05);
        assert!(band_err / (band_n.max(1) as f64) < 0.05);
        assert!(pc(spread_ok, spread_n) > 95.0);
        assert!(pc(pin_ok, pin_n) > 92.0);
        assert!(vm_hit as f64 / (vm_hit + vm_false + vm_miss).max(1) as f64 > 0.8);
        assert!(pc(acc_ok, acc_n) > 90.0);
    }
}
