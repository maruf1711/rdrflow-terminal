//! Options chain, Black-Scholes greeks and dealer gamma / delta exposure (GEX / DEX).
//!
//! Convention (as in the open GEX tools the person linked): dealers are assumed long calls and
//! short puts as the customer's counterparty, so call gamma counts positive and put gamma
//! negative. GEX per strike = gamma x open interest x 100 x spot^2 x 1% (dollars per 1% move).

use crate::data::{seed_of, Rng};
use std::sync::mpsc::{channel, Receiver, Sender};

#[derive(Clone, Debug, Default)]
pub struct OptRow {
    pub strike: f64,
    pub days: f64,
    pub call_oi: f64,
    pub put_oi: f64,
    pub call_vol: f64,
    pub put_vol: f64,
    pub call_iv: f64,
    pub put_iv: f64,
    pub call_gamma: f64,
    pub put_gamma: f64,
    pub call_delta: f64,
    pub put_delta: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Chain {
    pub root: String,
    pub spot: f64,
    pub rows: Vec<OptRow>,
    pub source: String,
}

#[derive(Clone, Debug, Default)]
pub struct StrikeExposure {
    pub strike: f64,
    pub call_gex: f64,
    pub put_gex: f64,
    pub net_gex: f64,
    pub dex: f64,
    pub call_oi: f64,
    pub put_oi: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Exposure {
    pub strikes: Vec<StrikeExposure>,
    pub total_gex: f64,
    pub total_dex: f64,
    pub call_wall: f64,
    pub put_wall: f64,
    pub zero_gamma: Option<f64>,
    pub put_call_oi: f64,
    pub max_pain: f64,
}

pub const CONTRACT: f64 = 100.0;
pub const RATE: f64 = 0.04;

fn norm_pdf(x: f64) -> f64 {
    (-0.5 * x * x).exp() / (2.0 * std::f64::consts::PI).sqrt()
}
fn norm_cdf(x: f64) -> f64 {
    // Abramowitz-Stegun 7.1.26
    let t = 1.0 / (1.0 + 0.2316419 * x.abs());
    let d = norm_pdf(x);
    let p = d * t * (0.319381530 + t * (-0.356563782 + t * (1.781477937 + t * (-1.821255978 + t * 1.330274429))));
    if x >= 0.0 {
        1.0 - p
    } else {
        p
    }
}

/// Black-Scholes gamma and call delta.
pub fn bs(spot: f64, k: f64, days: f64, iv: f64) -> (f64, f64) {
    let t = (days / 365.0).max(1.0 / 365.0);
    let iv = iv.max(0.01);
    let d1 = ((spot / k).ln() + (RATE + 0.5 * iv * iv) * t) / (iv * t.sqrt());
    let gamma = norm_pdf(d1) / (spot * iv * t.sqrt());
    (gamma, norm_cdf(d1))
}

pub fn exposure(chain: &Chain, max_days: f64) -> Exposure {
    let s = chain.spot;
    let mut by: std::collections::BTreeMap<i64, StrikeExposure> = Default::default();
    for r in chain.rows.iter().filter(|r| r.days <= max_days) {
        let key = (r.strike * 1000.0).round() as i64;
        let e = by.entry(key).or_insert_with(|| StrikeExposure { strike: r.strike, ..Default::default() });
        let unit = CONTRACT * s * s * 0.01;
        e.call_gex += r.call_gamma * r.call_oi * unit;
        e.put_gex -= r.put_gamma * r.put_oi * unit;
        e.dex += (r.call_delta * r.call_oi + r.put_delta * r.put_oi) * CONTRACT * s;
        e.call_oi += r.call_oi;
        e.put_oi += r.put_oi;
    }
    let mut strikes: Vec<StrikeExposure> = by.into_values().collect();
    for e in strikes.iter_mut() {
        e.net_gex = e.call_gex + e.put_gex;
    }
    let total_gex = strikes.iter().map(|e| e.net_gex).sum();
    let total_dex = strikes.iter().map(|e| e.dex).sum();
    let call_wall = strikes.iter().max_by(|a, b| a.call_gex.total_cmp(&b.call_gex)).map(|e| e.strike).unwrap_or(s);
    let put_wall = strikes.iter().min_by(|a, b| a.put_gex.total_cmp(&b.put_gex)).map(|e| e.strike).unwrap_or(s);
    let coi: f64 = strikes.iter().map(|e| e.call_oi).sum();
    let poi: f64 = strikes.iter().map(|e| e.put_oi).sum();
    // max pain: strike where option holders lose most
    let max_pain = strikes
        .iter()
        .map(|k| {
            let pain: f64 = strikes.iter().map(|e| e.call_oi * (k.strike - e.strike).max(0.0) + e.put_oi * (e.strike - k.strike).max(0.0)).sum();
            (k.strike, pain)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|x| x.0)
        .unwrap_or(s);
    Exposure {
        zero_gamma: zero_gamma(chain, max_days),
        strikes,
        total_gex,
        total_dex,
        call_wall,
        put_wall,
        put_call_oi: if coi > 0.0 { poi / coi } else { 0.0 },
        max_pain,
    }
}

/// Spot level where total dealer gamma flips sign, found by re-pricing the chain across a range.
pub fn zero_gamma(chain: &Chain, max_days: f64) -> Option<f64> {
    let s0 = chain.spot;
    let total_at = |s: f64| -> f64 {
        chain
            .rows
            .iter()
            .filter(|r| r.days <= max_days)
            .map(|r| {
                // a leg quoted without volatility borrows the other leg's (same strike and
                // expiry); with neither known the row says nothing about gamma
                let civ = if r.call_iv > 0.0 { r.call_iv } else { r.put_iv };
                let piv = if r.put_iv > 0.0 { r.put_iv } else { r.call_iv };
                if civ <= 0.0 {
                    return 0.0;
                }
                let (gc, _) = bs(s, r.strike, r.days, civ);
                let (gp, _) = bs(s, r.strike, r.days, piv);
                (gc * r.call_oi - gp * r.put_oi) * CONTRACT * s * s * 0.01
            })
            .sum()
    };
    let steps = 120;
    let (lo, hi) = (s0 * 0.85, s0 * 1.15);
    let mut prev_s = lo;
    let mut prev_v = total_at(lo);
    let mut best: Option<f64> = None;
    for k in 1..=steps {
        let s = lo + (hi - lo) * k as f64 / steps as f64;
        let v = total_at(s);
        if prev_v.signum() != v.signum() && prev_v != 0.0 {
            let x = prev_s + (s - prev_s) * prev_v.abs() / (prev_v.abs() + v.abs());
            if best.map(|b| (x - s0).abs() < (b - s0).abs()).unwrap_or(true) {
                best = Some(x);
            }
        }
        prev_s = s;
        prev_v = v;
    }
    best
}

/// Practice chain: strikes around the spot with a put skew and OI clustered on round strikes.
pub fn practice_chain(root: &str, spot: f64) -> Chain {
    let mut rng = Rng::new(seed_of(root) ^ 0x9e37);
    let step = nice_step(spot);
    let center = (spot / step).round() * step;
    let mut rows = Vec::new();
    for &days in &[0.0, 2.0, 7.0, 14.0, 30.0, 60.0] {
        for k in -25..=25 {
            let strike = center + step * k as f64;
            if strike <= 0.0 {
                continue;
            }
            let m = (strike / spot).ln();
            let base_iv = 0.16 + 0.02 * (days / 60.0);
            let call_iv = (base_iv - 0.25 * m + 1.5 * m * m).max(0.05);
            let put_iv = (base_iv - 0.45 * m + 2.0 * m * m).max(0.05);
            let round = if (strike / (step * 5.0)).fract().abs() < 1e-9 { 2.5 } else { 1.0 };
            let near = (-(m / 0.05).powi(2)).exp();
            let weight = (1.0 + 4.0 / (1.0 + days / 7.0)) * round;
            let call_oi = ((2000.0 + 18000.0 * near) * weight * (0.5 + rng.f()) * if m > 0.0 { 1.3 } else { 0.6 }).round();
            let put_oi = ((2000.0 + 18000.0 * near) * weight * (0.5 + rng.f()) * if m < 0.0 { 1.5 } else { 0.5 }).round();
            let (cg, cd) = bs(spot, strike, days, call_iv);
            let (pg, pd) = bs(spot, strike, days, put_iv);
            rows.push(OptRow {
                strike,
                days,
                call_oi,
                put_oi,
                call_vol: (call_oi * 0.1 * rng.f()).round(),
                put_vol: (put_oi * 0.1 * rng.f()).round(),
                call_iv,
                put_iv,
                call_gamma: cg,
                put_gamma: pg,
                call_delta: cd,
                put_delta: pd - 1.0,
            });
        }
    }
    Chain { root: root.into(), spot, rows, source: "Practice chain (simulated)".into() }
}

pub fn nice_step(spot: f64) -> f64 {
    let raw = spot * 0.0025;
    let mag = 10f64.powf(raw.log10().floor());
    let m = raw / mag;
    let nice = if m < 1.5 {
        1.0
    } else if m < 3.5 {
        2.5
    } else if m < 7.5 {
        5.0
    } else {
        10.0
    };
    nice * mag
}

// ---------------------------------------------------------------- free delayed chain (CBOE)

pub enum ChainMsg {
    Ok(Chain),
    Err(String),
}

pub struct ChainFetcher {
    tx: Sender<ChainMsg>,
    pub rx: Receiver<ChainMsg>,
}

impl Default for ChainFetcher {
    fn default() -> Self {
        let (tx, rx) = channel();
        ChainFetcher { tx, rx }
    }
}

impl ChainFetcher {
    pub fn fetch_cboe(&self, root: String) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = cboe_chain(&root);
            let _ = tx.send(match r {
                Ok(c) => ChainMsg::Ok(c),
                Err(e) => ChainMsg::Err(e),
            });
        });
    }
}

/// Black-Scholes option price.
pub fn bs_price(spot: f64, k: f64, days: f64, iv: f64, call: bool) -> f64 {
    let t = (days / 365.0).max(1.0 / 365.0);
    let iv = iv.max(0.005);
    let d1 = ((spot / k).ln() + (RATE + 0.5 * iv * iv) * t) / (iv * t.sqrt());
    let d2 = d1 - iv * t.sqrt();
    let df = (-RATE * t).exp();
    if call {
        spot * norm_cdf(d1) - k * df * norm_cdf(d2)
    } else {
        k * df * norm_cdf(-d2) - spot * norm_cdf(-d1)
    }
}

/// Implied volatility by bisection; None when the price is outside what any volatility gives.
pub fn implied_vol(spot: f64, k: f64, days: f64, price: f64, call: bool) -> Option<f64> {
    if !(price > 0.0) {
        return None;
    }
    let (mut lo, mut hi) = (0.01, 4.0);
    if bs_price(spot, k, days, lo, call) > price || bs_price(spot, k, days, hi, call) < price {
        return None;
    }
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if bs_price(spot, k, days, mid, call) > price {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Some(0.5 * (lo + hi))
}

/// Free delayed quotes: CBOE first, Nasdaq's option chain when CBOE refuses.
fn cboe_chain(root: &str) -> Result<Chain, String> {
    match cboe_only(root) {
        Ok(c) => Ok(c),
        Err(e1) => nasdaq_chain(root).map_err(|e2| format!("CBOE: {}; Nasdaq: {}", e1, e2)),
    }
}

fn nasdaq_chain(root: &str) -> Result<Chain, String> {
    let url = format!(
        "https://api.nasdaq.com/api/quote/{}/option-chain?assetclass=etf&limit=3000&fromdate=all&todate=undefined&excode=oprac&callput=callput&money=all&type=all",
        root
    );
    let v: serde_json::Value = crate::feeds::agent()?
        .get(&url)
        .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36")
        .set("Accept", "application/json")
        .call()
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())?;
    let last = v["data"]["lastTrade"].as_str().unwrap_or("");
    let spot: f64 = last
        .split('$')
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .and_then(|s| s.replace(',', "").parse().ok())
        .ok_or("no last trade price")?;
    let num = |x: &serde_json::Value| -> f64 { x.as_str().and_then(|s| s.replace(',', "").parse().ok()).unwrap_or(0.0) };
    let today = chrono::Utc::now().date_naive();
    let mut rows = Vec::new();
    for r in v["data"]["table"]["rows"].as_array().ok_or("no rows")? {
        let Some(url) = r["drillDownURL"].as_str() else { continue };
        let Some(code) = url.rsplit("---").next() else { continue };
        if code.len() < 7 {
            continue;
        }
        let Some(ymd) = code.get(0..6) else { continue };
        let Ok(exp) = chrono::NaiveDate::parse_from_str(&format!("20{}", ymd), "%Y%m%d") else { continue };
        let strike = num(&r["strike"]);
        if strike <= 0.0 || (strike / spot - 1.0).abs() > 0.2 {
            continue;
        }
        let days = (exp - today).num_days().max(0) as f64;
        let mid = |bid: f64, ask: f64, lst: f64| if bid > 0.0 && ask > 0.0 { 0.5 * (bid + ask) } else { lst };
        let cp = mid(num(&r["c_Bid"]), num(&r["c_Ask"]), num(&r["c_Last"]));
        let pp = mid(num(&r["p_Bid"]), num(&r["p_Ask"]), num(&r["p_Last"]));
        let call_iv = implied_vol(spot, strike, days, cp, true).unwrap_or(0.2);
        let put_iv = implied_vol(spot, strike, days, pp, false).unwrap_or(call_iv);
        let (cg, cd) = bs(spot, strike, days, call_iv);
        let (pg, pd) = bs(spot, strike, days, put_iv);
        rows.push(OptRow {
            strike,
            days,
            call_oi: num(&r["c_Openinterest"]),
            put_oi: num(&r["p_Openinterest"]),
            call_vol: num(&r["c_Volume"]),
            put_vol: num(&r["p_Volume"]),
            call_iv,
            put_iv,
            call_gamma: cg,
            put_gamma: pg,
            call_delta: cd,
            put_delta: pd - 1.0,
        });
    }
    if rows.is_empty() {
        return Err("empty chain".into());
    }
    Ok(Chain { root: root.into(), spot, rows, source: format!("Nasdaq delayed option chain ({}); IV from mid prices", root) })
}

fn cboe_only(root: &str) -> Result<Chain, String> {
    let url = format!("https://cdn.cboe.com/api/global/delayed_quotes/options/{}.json", root);
    let v: serde_json::Value = crate::feeds::agent()?
        .get(&url)
        .set("User-Agent", "Mozilla/5.0 rdrflow/0.1")
        .timeout(std::time::Duration::from_secs(20))
        .call()
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())?;
    let data = &v["data"];
    let spot = data["current_price"].as_f64().or_else(|| data["close"].as_f64()).ok_or("no price")?;
    let today = chrono::Utc::now().date_naive();
    let mut map: std::collections::HashMap<(i64, i64), OptRow> = Default::default();
    for o in data["options"].as_array().ok_or("no options")? {
        let sym = o["option"].as_str().unwrap_or("");
        // ROOT YYMMDD C/P STRIKE*1000 (8 digits)
        if sym.len() < 15 {
            continue;
        }
        // (by `get`: a cut inside a letter of more than one byte would stop the whole download)
        let Some(tail) = sym.get(sym.len() - 15..).filter(|t| t.is_ascii()) else { continue };
        let (date, cp, strike) = (&tail[0..6], &tail[6..7], &tail[7..15]);
        let Ok(strike) = strike.parse::<f64>() else { continue };
        let strike = strike / 1000.0;
        let Ok(exp) = chrono::NaiveDate::parse_from_str(&format!("20{}", date), "%Y%m%d") else { continue };
        let days = (exp - today).num_days().max(0) as f64;
        let key = ((strike * 1000.0) as i64, days as i64);
        let row = map.entry(key).or_insert_with(|| OptRow { strike, days, ..Default::default() });
        let oi = o["open_interest"].as_f64().unwrap_or(0.0);
        let vol = o["volume"].as_f64().unwrap_or(0.0);
        let iv = o["iv"].as_f64().unwrap_or(0.2);
        let (g0, d0) = bs(spot, strike, days, iv);
        let gamma = o["gamma"].as_f64().filter(|g| *g > 0.0).unwrap_or(g0);
        if cp == "C" {
            row.call_oi = oi;
            row.call_vol = vol;
            row.call_iv = iv;
            row.call_gamma = gamma;
            row.call_delta = o["delta"].as_f64().unwrap_or(d0);
        } else {
            row.put_oi = oi;
            row.put_vol = vol;
            row.put_iv = iv;
            row.put_gamma = gamma;
            row.put_delta = o["delta"].as_f64().unwrap_or(d0 - 1.0);
        }
    }
    let mut rows: Vec<OptRow> = map.into_values().filter(|r| (r.strike / spot - 1.0).abs() < 0.2).collect();
    rows.retain(|r| r.strike.is_finite());
    rows.sort_by(|a, b| a.strike.total_cmp(&b.strike));
    if rows.is_empty() {
        return Err("empty chain".into());
    }
    Ok(Chain { root: root.into(), spot, rows, source: format!("CBOE delayed quotes ({}), ~15 min late", root) })
}
