//! Trading from the chart on the built-in paper account, filled at the chart's bid / ask.

use crate::data::{Class, Instrument};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Buy,
    Sell,
}

impl Side {
    pub fn sign(self) -> f64 {
        match self {
            Side::Buy => 1.0,
            Side::Sell => -1.0,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Side::Buy => "LONG",
            Side::Sell => "SHORT",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Position {
    pub id: u64,
    pub symbol: String,
    pub side: Side,
    pub lots: f64,
    pub entry: f64,
    pub sl: Option<f64>,
    pub tp: Option<f64>,
    pub opened: i64,
    /// How the stop looks after itself while the position is open.
    pub rule: Option<ExitRule>,
}

/// A limit or stop order waiting for its price.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub id: u64,
    pub symbol: String,
    pub side: Side,
    /// A stop order; otherwise a limit.
    pub stop: bool,
    pub lots: f64,
    pub price: f64,
    pub sl: Option<f64>,
    pub tp: Option<f64>,
    /// Handed to the position when the order fills.
    pub rule: Option<ExitRule>,
}

/// Buying above the market or selling below it waits as a stop order; the other way is a limit.
pub fn is_stop_order(side: Side, price: f64, bid: f64, ask: f64) -> bool {
    match side {
        Side::Buy => price > ask,
        Side::Sell => price < bid,
    }
}

pub fn order_label(side: Side, stop: bool) -> &'static str {
    match (side, stop) {
        (Side::Buy, false) => "BUY LIMIT",
        (Side::Buy, true) => "BUY STOP",
        (Side::Sell, false) => "SELL LIMIT",
        (Side::Sell, true) => "SELL STOP",
    }
}

/// How the ticket's stop and target are typed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LevelUnit {
    Price,
    /// Smallest price steps away from the entry.
    Points,
    /// Dollars lost at the stop / made at the target.
    Money,
}

/// A stop or target typed in `unit`, as a price.
pub fn level_price(inst: &Instrument, side: Side, lots: f64, entry: f64, value: f64, unit: LevelUnit, is_sl: bool) -> f64 {
    let away = side.sign() * if is_sl { -1.0 } else { 1.0 };
    match unit {
        LevelUnit::Price => value,
        LevelUnit::Points => entry + away * value * 10f64.powi(-(inst.digits as i32)),
        LevelUnit::Money => {
            // dollars per 1.0 of price move (USDxxx pairs earn in the quote currency)
            let per = lots * contract_size(inst) / if inst.class == Class::Fx && inst.cfd.starts_with("USD") && entry > 0.0 { entry } else { 1.0 };
            entry + away * value / per.max(1e-12)
        }
    }
}

/// How a position's stop moves by itself, in price distances (0 switches a part off).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExitRule {
    /// Once the position is this far in profit the stop goes to the entry...
    pub be_after: f64,
    /// ...plus this much locked in.
    pub be_plus: f64,
    /// From this much profit on (0: from the start)...
    pub trail_after: f64,
    /// ...the stop follows the price at this distance.
    pub trail_by: f64,
}

impl ExitRule {
    pub fn describe(&self, digits: usize) -> String {
        let mut parts = Vec::new();
        if self.be_after > 0.0 {
            parts.push(format!("breakeven after +{:.*}", digits, self.be_after));
        }
        if self.trail_by > 0.0 {
            parts.push(format!("trail {:.*}", digits, self.trail_by));
        }
        parts.join(" · ")
    }
}

/// Where the rule wants the stop with the position's exit price at `px`: a better stop than the
/// present one, or nothing. A stop only ever moves towards the price, never back.
pub fn managed_stop(side: Side, entry: f64, sl: Option<f64>, r: &ExitRule, px: f64) -> Option<f64> {
    let s = side.sign();
    let gain = (px - entry) * s;
    let mut best = sl;
    let mut take = |level: f64| {
        if (px - level) * s > 0.0 && best.map(|b| (level - b) * s > 1e-12).unwrap_or(true) {
            best = Some(level);
        }
    };
    if r.be_after > 0.0 && gain + 1e-9 >= r.be_after {
        take(entry + s * r.be_plus);
    }
    if r.trail_by > 0.0 && (r.trail_after <= 0.0 || gain + 1e-9 >= r.trail_after) {
        take(px - s * r.trail_by);
    }
    if best != sl { best } else { None }
}

/// A ready set of exits for a new order, in points (smallest price steps) from the entry.
/// 0 leaves a part out.
#[derive(Clone, Debug, PartialEq)]
pub struct ExitTemplate {
    pub name: String,
    pub sl: f64,
    pub tp: f64,
    pub be_after: f64,
    pub be_plus: f64,
    pub trail_after: f64,
    pub trail_by: f64,
}

impl ExitTemplate {
    pub fn new(name: String) -> ExitTemplate {
        ExitTemplate { name, sl: 0.0, tp: 0.0, be_after: 0.0, be_plus: 0.0, trail_after: 0.0, trail_by: 0.0 }
    }

    /// The moving part, for an instrument whose point is `point` of price.
    pub fn rule(&self, point: f64) -> Option<ExitRule> {
        // locking in as much as the trigger itself would put the stop at the price
        let plus = if self.be_plus < self.be_after { self.be_plus } else { 0.0 };
        let r = ExitRule { be_after: self.be_after.max(0.0) * point, be_plus: plus.max(0.0) * point, trail_after: self.trail_after.max(0.0) * point, trail_by: self.trail_by.max(0.0) * point };
        (r.be_after > 0.0 || r.trail_by > 0.0).then_some(r)
    }

    /// What it does on an instrument, in that instrument's prices.
    pub fn describe(&self, point: f64, digits: usize) -> String {
        let px = |v: f64| format!("{:.*}", digits, v * point);
        let mut parts = Vec::new();
        if self.sl > 0.0 {
            parts.push(format!("stop {} away", px(self.sl)));
        }
        if self.tp > 0.0 {
            parts.push(format!("target {} away", px(self.tp)));
        }
        if self.be_after > 0.0 {
            parts.push(format!("stop to entry{} at +{}", if self.be_plus > 0.0 && self.be_plus < self.be_after { format!(" +{}", px(self.be_plus)) } else { String::new() }, px(self.be_after)));
        }
        if self.trail_by > 0.0 {
            parts.push(format!("stop follows {} behind{}", px(self.trail_by), if self.trail_after > 0.0 { format!(" from +{}", px(self.trail_after)) } else { String::new() }));
        }
        if parts.is_empty() { "nothing set yet".into() } else { parts.join(", ") }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({"name": self.name, "sl": self.sl, "tp": self.tp, "be_after": self.be_after, "be_plus": self.be_plus, "trail_after": self.trail_after, "trail_by": self.trail_by})
    }

    pub fn from_json(v: &serde_json::Value) -> Option<ExitTemplate> {
        let num = |k: &str| v[k].as_f64().filter(|n| n.is_finite() && *n >= 0.0).unwrap_or(0.0);
        Some(ExitTemplate { name: v["name"].as_str()?.to_string(), sl: num("sl"), tp: num("tp"), be_after: num("be_after"), be_plus: num("be_plus"), trail_after: num("trail_after"), trail_by: num("trail_by") })
    }
}

pub fn rule_json(r: &Option<ExitRule>) -> serde_json::Value {
    match r {
        Some(r) => serde_json::json!([r.be_after, r.be_plus, r.trail_after, r.trail_by]),
        None => serde_json::Value::Null,
    }
}

pub fn rule_of(v: &serde_json::Value) -> Option<ExitRule> {
    let n = |k: usize| v[k].as_f64().filter(|x| x.is_finite() && *x >= 0.0);
    let r = ExitRule { be_after: n(0)?, be_plus: n(1)?, trail_after: n(2)?, trail_by: n(3)? };
    (r.be_after > 0.0 || r.trail_by > 0.0).then_some(r)
}

/// Limits the person sets for themself. 0 switches one off.
#[derive(Clone, Debug, PartialEq)]
pub struct RiskLimits {
    pub on: bool,
    /// Most the account may lose in a day, USD.
    pub day_loss: f64,
    /// Most lots in one order.
    pub max_lots: f64,
    /// Most positions and waiting orders open at once.
    pub max_open: f64,
    /// Most losing trades in a day.
    pub max_losses: f64,
}

impl RiskLimits {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({"on": self.on, "day_loss": self.day_loss, "max_lots": self.max_lots, "max_open": self.max_open, "max_losses": self.max_losses})
    }
    pub fn from_json(v: &serde_json::Value) -> RiskLimits {
        let num = |k: &str| v[k].as_f64().filter(|n| n.is_finite() && *n >= 0.0).unwrap_or(0.0);
        RiskLimits { on: v["on"].as_bool().unwrap_or(false), day_loss: num("day_loss"), max_lots: num("max_lots"), max_open: num("max_open"), max_losses: num("max_losses") }
    }
}

/// One account's trading day as the limits see it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RiskDay {
    pub day: i64,
    /// What the account was worth when the day began (or when it was first seen that day).
    pub start: f64,
    /// What it is worth now, open positions included.
    pub now: f64,
    /// Why new orders are blocked for the rest of the day.
    pub locked: Option<String>,
}

impl RiskDay {
    /// Takes the account's present worth. True when this is the moment a limit was hit. A day
    /// once locked stays locked, whatever the account does afterwards.
    pub fn update(&mut self, lim: &RiskLimits, day: i64, start_if_new: f64, equity: f64, losses: Option<usize>) -> bool {
        if self.day != day {
            *self = RiskDay { day, start: start_if_new, now: equity, locked: None };
        }
        self.now = equity;
        if !lim.on || self.locked.is_some() {
            return false;
        }
        let lost = self.start - equity;
        if lim.day_loss > 0.0 && lost >= lim.day_loss {
            self.locked = Some(format!("the day is down {:.2} USD, the limit is {:.2}", lost, lim.day_loss));
        } else if let (true, Some(n)) = (lim.max_losses >= 1.0, losses) {
            if n as f64 >= lim.max_losses {
                self.locked = Some(format!("{} losing trades today, the limit is {:.0}", n, lim.max_losses));
            }
        }
        self.locked.is_some()
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({"day": self.day, "start": self.start, "now": self.now, "locked": self.locked})
    }
    pub fn from_json(v: &serde_json::Value) -> Option<RiskDay> {
        Some(RiskDay { day: v["day"].as_i64()?, start: v["start"].as_f64()?, now: v["now"].as_f64().unwrap_or(0.0), locked: v["locked"].as_str().map(|s| s.to_string()) })
    }
}

/// May a new order of `lots` go out, with `open` positions and orders there already?
pub fn risk_check(lim: &RiskLimits, day: &RiskDay, lots: f64, open: usize) -> Result<(), String> {
    if !lim.on {
        return Ok(());
    }
    if let Some(why) = &day.locked {
        return Err(format!("Risk limit: {}. New orders are blocked until tomorrow.", why));
    }
    if lim.max_lots > 0.0 && lots > lim.max_lots + 1e-9 {
        return Err(format!("Risk limit: {:.2} lots is above the {:.2} allowed in one order", lots, lim.max_lots));
    }
    if lim.max_open >= 1.0 && open as f64 >= lim.max_open {
        return Err(format!("Risk limit: {} positions and orders are open, the limit is {:.0}", open, lim.max_open));
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Closed {
    pub symbol: String,
    pub side: Side,
    pub lots: f64,
    pub entry: f64,
    pub exit: f64,
    pub pnl: f64,
    pub closed: i64,
    pub reason: &'static str,
}

/// Units per 1.00 lot (the usual CFD contract sizes).
pub fn contract_size(inst: &Instrument) -> f64 {
    match (inst.class, inst.cfd) {
        (Class::Fx, _) => 100_000.0,
        (_, "XAUUSD") => 100.0,
        (_, "XAGUSD") => 5_000.0,
        _ => 1.0,
    }
}

/// Profit in USD of `lots` moved from `entry` to `price`.
pub fn pnl_usd(inst: &Instrument, side: Side, lots: f64, entry: f64, price: f64) -> f64 {
    let raw = (price - entry) * side.sign() * lots * contract_size(inst);
    // USDxxx pairs earn in the quote currency: bring it back to dollars at the current price
    if inst.class == Class::Fx && inst.cfd.starts_with("USD") && price > 0.0 {
        raw / price
    } else {
        raw
    }
}

pub struct PaperAccount {
    pub start_balance: f64,
    pub balance: f64,
    pub positions: Vec<Position>,
    pub orders: Vec<Pending>,
    pub history: Vec<Closed>,
    next_id: u64,
}

impl Default for PaperAccount {
    fn default() -> Self {
        PaperAccount { start_balance: 10_000.0, balance: 10_000.0, positions: Vec::new(), orders: Vec::new(), history: Vec::new(), next_id: 1 }
    }
}

impl PaperAccount {
    /// Opens at the ask (buy) or the bid (sell). Rejects a stop or target on the wrong side.
    pub fn open(&mut self, inst: &Instrument, side: Side, lots: f64, bid: f64, ask: f64, sl: Option<f64>, tp: Option<f64>, now: i64) -> Result<u64, String> {
        if !(lots > 0.0) || !lots.is_finite() {
            return Err("volume must be above zero".into());
        }
        let entry = if side == Side::Buy { ask } else { bid };
        if !(entry > 0.0) {
            return Err("no price yet".into());
        }
        if let Some(s) = sl {
            if (s - entry) * side.sign() >= 0.0 {
                return Err(format!("stop must be {} the entry", if side == Side::Buy { "below" } else { "above" }));
            }
        }
        if let Some(t) = tp {
            if (t - entry) * side.sign() <= 0.0 {
                return Err(format!("target must be {} the entry", if side == Side::Buy { "above" } else { "below" }));
            }
        }
        // inside the spread a level would fire on the very next price
        check_levels(side, bid, ask, sl, tp)?;
        let id = self.next_id;
        self.next_id += 1;
        self.positions.push(Position { id, symbol: inst.cfd.to_string(), side, lots, entry, sl, tp, opened: now, rule: None });
        Ok(id)
    }

    /// Places a limit or stop order; which of the two follows from the price and the market.
    #[allow(clippy::too_many_arguments)]
    pub fn place(&mut self, inst: &Instrument, side: Side, lots: f64, price: f64, sl: Option<f64>, tp: Option<f64>, bid: f64, ask: f64) -> Result<u64, String> {
        if !(lots > 0.0) || !lots.is_finite() {
            return Err("volume must be above zero".into());
        }
        if !(price > 0.0) || (price >= bid && price <= ask) {
            return Err("the order price is at the market: clear it to trade at market".into());
        }
        if sl.map(|s| (s - price) * side.sign() >= 0.0).unwrap_or(false) {
            return Err(format!("stop must be {} the order price", if side == Side::Buy { "below" } else { "above" }));
        }
        if tp.map(|t| (t - price) * side.sign() <= 0.0).unwrap_or(false) {
            return Err(format!("target must be {} the order price", if side == Side::Buy { "above" } else { "below" }));
        }
        let id = self.next_id;
        self.next_id += 1;
        self.orders.push(Pending { id, symbol: inst.cfd.to_string(), side, stop: is_stop_order(side, price, bid, ask), lots, price, sl, tp, rule: None });
        Ok(id)
    }

    /// Gives a position or a waiting order the rule its stop follows.
    pub fn set_rule(&mut self, id: u64, rule: Option<ExitRule>) {
        if let Some(p) = self.positions.iter_mut().find(|p| p.id == id) {
            p.rule = rule;
        }
        if let Some(o) = self.orders.iter_mut().find(|o| o.id == id) {
            o.rule = rule;
        }
    }

    pub fn cancel(&mut self, id: u64) {
        self.orders.retain(|o| o.id != id);
    }

    /// The id the next position or order gets: everything below it exists already.
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    /// Moves a waiting order to another price.
    pub fn move_order(&mut self, id: u64, price: f64, bid: f64, ask: f64) -> Result<(), String> {
        if !(price > 0.0) || (price >= bid && price <= ask) {
            return Err("the order price is at the market".into());
        }
        if let Some(o) = self.orders.iter_mut().find(|o| o.id == id) {
            // the order's own stop and target stay on their sides of the new price
            if o.sl.map(|s| (s - price) * o.side.sign() >= 0.0).unwrap_or(false) {
                return Err("the order would cross its own stop: move or remove the stop first".into());
            }
            if o.tp.map(|t| (t - price) * o.side.sign() <= 0.0).unwrap_or(false) {
                return Err("the order would cross its own target: move or remove the target first".into());
            }
            o.price = price;
            o.stop = is_stop_order(o.side, price, bid, ask);
        }
        Ok(())
    }

    /// Closes `lots` of a position and leaves the rest open.
    pub fn close_part(&mut self, id: u64, lots: f64, inst: &Instrument, bid: f64, ask: f64, now: i64) {
        let Some(k) = self.positions.iter().position(|p| p.id == id) else { return };
        if !(lots > 0.0) {
            return;
        }
        if lots >= self.positions[k].lots - 1e-9 {
            return self.close(id, inst, bid, ask, now, "manual");
        }
        self.positions[k].lots -= lots;
        let mut part = self.positions[k].clone();
        part.lots = lots;
        let exit = if part.side == Side::Buy { bid } else { ask };
        self.settle(part, inst, exit, now, "partial");
    }

    /// Replaces the stop and target of an open position.
    pub fn set_levels(&mut self, id: u64, sl: Option<f64>, tp: Option<f64>) {
        if let Some(p) = self.positions.iter_mut().find(|p| p.id == id) {
            p.sl = sl;
            p.tp = tp;
        }
    }

    pub fn close(&mut self, id: u64, inst: &Instrument, bid: f64, ask: f64, now: i64, reason: &'static str) {
        if let Some(k) = self.positions.iter().position(|p| p.id == id) {
            let p = self.positions.remove(k);
            let exit = if p.side == Side::Buy { bid } else { ask };
            self.settle(p, inst, exit, now, reason);
        }
    }

    fn settle(&mut self, p: Position, inst: &Instrument, exit: f64, now: i64, reason: &'static str) {
        let pnl = pnl_usd(inst, p.side, p.lots, p.entry, exit);
        self.balance += pnl;
        self.history.push(Closed { symbol: p.symbol, side: p.side, lots: p.lots, entry: p.entry, exit, pnl, closed: now, reason });
    }

    /// Checks stops and targets of `inst`'s positions against a new bid / ask.
    pub fn on_price(&mut self, inst: &Instrument, bid: f64, ask: f64, now: i64) {
        // a limit order fills at its own price; a stop order at its price or, when the market
        // has jumped past it, at the market (never better than the market)
        let mut k = 0;
        while k < self.orders.len() {
            let o = &self.orders[k];
            let hit = o.symbol == inst.cfd
                && match (o.side, o.stop) {
                    (Side::Buy, false) => ask <= o.price,
                    (Side::Buy, true) => ask >= o.price,
                    (Side::Sell, false) => bid >= o.price,
                    (Side::Sell, true) => bid <= o.price,
                };
            if hit {
                let o = self.orders.remove(k);
                let id = self.next_id;
                self.next_id += 1;
                let entry = match (o.stop, o.side) {
                    (true, Side::Buy) => ask.max(o.price),
                    (true, Side::Sell) => bid.min(o.price),
                    _ => o.price,
                };
                self.positions.push(Position { id, symbol: o.symbol, side: o.side, lots: o.lots, entry, sl: o.sl, tp: o.tp, opened: now, rule: o.rule });
            } else {
                k += 1;
            }
        }
        let mut k = 0;
        while k < self.positions.len() {
            let p = &self.positions[k];
            if p.symbol != inst.cfd {
                k += 1;
                continue;
            }
            // a long leaves at the bid, a short at the ask
            let px = if p.side == Side::Buy { bid } else { ask };
            let hit_sl = p.sl.map(|s| (px - s) * p.side.sign() <= 0.0).unwrap_or(false);
            let hit_tp = p.tp.map(|t| (px - t) * p.side.sign() >= 0.0).unwrap_or(false);
            if hit_sl || hit_tp {
                let p = self.positions.remove(k);
                // a stop is a market order once touched: after a gap it leaves at the market, not at its level
                let exit = match (hit_sl, p.side) {
                    (true, Side::Buy) => p.sl.unwrap().min(px),
                    (true, Side::Sell) => p.sl.unwrap().max(px),
                    _ => p.tp.unwrap(),
                };
                self.settle(p, inst, exit, now, if hit_sl { "stop" } else { "target" });
            } else {
                // breakeven and trailing: the stop follows for the next price to meet
                if let Some(r) = self.positions[k].rule {
                    let p = &mut self.positions[k];
                    if let Some(s) = managed_stop(p.side, p.entry, p.sl, &r, px) {
                        let q = 10f64.powi(inst.digits as i32);
                        p.sl = Some((s * q).round() / q);
                    }
                }
                k += 1;
            }
        }
    }

    pub fn open_pnl(&self, inst: &Instrument, bid: f64, ask: f64) -> f64 {
        self.positions.iter().filter(|p| p.symbol == inst.cfd).map(|p| pnl_usd(inst, p.side, p.lots, p.entry, if p.side == Side::Buy { bid } else { ask })).sum()
    }
}

/// A stop has to sit on the losing side of the current price and a target on the winning side,
/// otherwise it would fire at once.
pub fn check_levels(side: Side, bid: f64, ask: f64, sl: Option<f64>, tp: Option<f64>) -> Result<(), String> {
    // a long leaves at the bid, a short at the ask
    let px = if side == Side::Buy { bid } else { ask };
    if let Some(s) = sl {
        if (s - px) * side.sign() >= 0.0 {
            return Err(format!("Stop must be {} the current price", if side == Side::Buy { "below" } else { "above" }));
        }
    }
    if let Some(t) = tp {
        if (t - px) * side.sign() <= 0.0 {
            return Err(format!("Target must be {} the current price", if side == Side::Buy { "above" } else { "below" }));
        }
    }
    Ok(())
}

/// Share of the balance lost if the stop is hit, in percent (brand rule: risk is always shown).
pub fn risk_pct(inst: &Instrument, side: Side, lots: f64, entry: f64, sl: f64, balance: f64) -> f64 {
    if balance <= 0.0 {
        return 0.0;
    }
    (-pnl_usd(inst, side, lots, entry, sl)).max(0.0) / balance * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::instruments;

    fn inst(s: &str) -> Instrument {
        instruments().into_iter().find(|i| i.cfd == s).unwrap()
    }

    #[test]
    fn exit_rule_moves_the_stop_to_breakeven_and_then_trails() {
        let g = inst("XAUUSD");
        let mut a = PaperAccount::default();
        let id = a.open(&g, Side::Buy, 0.10, 3936.3, 3936.6, Some(3930.0), None, 0).unwrap();
        // a point of gold is 0.01: to the entry +0.20 after +3.00, then 2.00 behind from +5.00
        let t = ExitTemplate { name: "t".into(), sl: 660.0, tp: 0.0, be_after: 300.0, be_plus: 20.0, trail_after: 500.0, trail_by: 200.0 };
        a.set_rule(id, t.rule(0.01));
        a.on_price(&g, 3938.0, 3938.3, 1);
        assert_eq!(a.positions[0].sl, Some(3930.0));
        a.on_price(&g, 3939.7, 3940.0, 2);
        assert_eq!(a.positions[0].sl, Some(3936.8));
        a.on_price(&g, 3942.0, 3942.3, 3);
        assert_eq!(a.positions[0].sl, Some(3940.0));
        // the price coming back does not take the stop with it
        a.on_price(&g, 3941.0, 3941.3, 4);
        assert_eq!(a.positions[0].sl, Some(3940.0));
        let kept = PaperAccount::from_json(&a.to_json()).unwrap();
        assert_eq!(kept.positions[0].rule, t.rule(0.01));
        a.on_price(&g, 3939.9, 3940.2, 5);
        assert!(a.positions.is_empty());
        assert!((a.balance - 10_033.0).abs() < 1e-6, "{}", a.balance);
        // a waiting sell hands its rule to the position; with no start it trails from the fill
        let mut only_trail = ExitTemplate::new("s".into());
        only_trail.trail_by = 200.0;
        let o = a.place(&g, Side::Sell, 0.10, 3950.0, None, None, 3939.9, 3940.2).unwrap();
        a.set_rule(o, only_trail.rule(0.01));
        a.on_price(&g, 3950.1, 3950.4, 6);
        assert_eq!((a.positions[0].entry, a.positions[0].sl), (3950.0, Some(3952.4)));
        a.on_price(&g, 3945.0, 3945.3, 7);
        assert_eq!(a.positions[0].sl, Some(3947.3));
        a.on_price(&g, 3946.0, 3946.3, 8);
        assert_eq!(a.positions[0].sl, Some(3947.3));
        // nothing to do: no rule at all
        assert_eq!(ExitTemplate::new("n".into()).rule(0.01), None);
        assert_eq!(ExitTemplate::from_json(&t.to_json()), Some(t));
    }

    #[test]
    fn risk_limits_lock_the_day_and_refuse_orders() {
        let lim = RiskLimits { on: true, day_loss: 100.0, max_lots: 0.5, max_open: 2.0, max_losses: 3.0 };
        let mut d = RiskDay::default();
        assert!(!d.update(&lim, 20_000, 10_000.0, 9_950.0, Some(1)));
        assert!(risk_check(&lim, &d, 0.5, 1).is_ok());
        assert!(risk_check(&lim, &d, 0.51, 1).is_err(), "too large");
        assert!(risk_check(&lim, &d, 0.1, 2).is_err(), "too many open");
        // 100 down: locked at that moment, and it stays locked when the account recovers
        assert!(d.update(&lim, 20_000, 0.0, 9_900.0, Some(1)));
        assert!(!d.update(&lim, 20_000, 0.0, 10_050.0, Some(1)));
        assert!(risk_check(&lim, &d, 0.1, 0).is_err());
        assert_eq!(RiskDay::from_json(&d.to_json()), Some(d.clone()));
        // the next day starts clean, from what the account is worth then
        assert!(!d.update(&lim, 20_001, 10_050.0, 10_050.0, Some(0)));
        assert!(risk_check(&lim, &d, 0.1, 0).is_ok());
        // three losing trades lock it too
        assert!(d.update(&lim, 20_001, 0.0, 10_040.0, Some(3)));
        // switched off, nothing is refused
        let off = RiskLimits { on: false, ..lim.clone() };
        assert!(risk_check(&off, &d, 9.0, 9).is_ok());
        assert_eq!(RiskLimits::from_json(&lim.to_json()), lim);
    }

    #[test]
    fn gold_long_hits_target_and_stop() {
        let g = inst("XAUUSD");
        let mut a = PaperAccount::default();
        a.open(&g, Side::Buy, 0.10, 3936.30, 3936.60, Some(3930.0), Some(3950.0), 0).unwrap();
        a.on_price(&g, 3945.0, 3945.3, 1);
        assert_eq!(a.positions.len(), 1);
        a.on_price(&g, 3950.2, 3950.5, 2);
        assert!(a.positions.is_empty());
        // 0.10 lot = 10 oz; 3950.0 − 3936.6 = 13.4 → +134 USD
        assert!((a.balance - 10_134.0).abs() < 1e-6, "{}", a.balance);
        a.open(&g, Side::Sell, 0.10, 3950.0, 3950.3, Some(3955.0), None, 3).unwrap();
        a.on_price(&g, 3954.8, 3955.1, 4);
        assert!(a.positions.is_empty());
        // the stop at 3955.0 is touched with the ask at 3955.1: the short leaves at the market,
        // 5.1 against it on 10 oz
        assert!((a.balance - 10_083.0).abs() < 1e-6, "{}", a.balance);
        assert_eq!(a.history[1].reason, "stop");
    }

    #[test]
    fn waiting_orders_fill_at_their_price_and_positions_close_in_parts() {
        let g = inst("XAUUSD");
        let mut a = PaperAccount::default();
        // below the market a buy waits as a limit, above it as a stop
        let lim = a.place(&g, Side::Buy, 0.10, 3930.0, Some(3920.0), None, 3936.3, 3936.6).unwrap();
        let stp = a.place(&g, Side::Buy, 0.10, 3945.0, None, None, 3936.3, 3936.6).unwrap();
        assert!(!a.orders[0].stop && a.orders[1].stop);
        assert_eq!(order_label(Side::Sell, is_stop_order(Side::Sell, 3930.0, 3936.3, 3936.6)), "SELL STOP");
        assert!(a.place(&g, Side::Buy, 0.10, 3936.5, None, None, 3936.3, 3936.6).is_err(), "at the market");
        assert!(a.place(&g, Side::Buy, 0.10, 3930.0, Some(3931.0), None, 3936.3, 3936.6).is_err(), "stop above a buy");
        a.on_price(&g, 3935.0, 3935.3, 1);
        assert!(a.positions.is_empty());
        a.move_order(lim, 3934.0, 3935.0, 3935.3).unwrap();
        a.cancel(stp);
        a.on_price(&g, 3933.6, 3933.9, 2);
        assert_eq!((a.orders.len(), a.positions.len()), (0, 1));
        assert_eq!((a.positions[0].entry, a.positions[0].sl), (3934.0, Some(3920.0)));
        // close 0.04 of 0.10 at 3944.0: +10.0 * 4 oz = +40
        let id = a.positions[0].id;
        a.close_part(id, 0.04, &g, 3944.0, 3944.3, 3);
        assert!((a.positions[0].lots - 0.06).abs() < 1e-9);
        assert!((a.balance - 10_040.0).abs() < 1e-6, "{}", a.balance);
        assert_eq!(a.history[0].reason, "partial");
        a.close_part(id, 5.0, &g, 3944.0, 3944.3, 4);
        assert!(a.positions.is_empty());
    }

    #[test]
    fn stop_and_target_can_be_typed_as_points_or_money() {
        let g = inst("XAUUSD");
        // 0.10 lot of gold is 10 oz: 66 dollars is 6.6 of price
        assert!((level_price(&g, Side::Buy, 0.10, 3936.6, 66.0, LevelUnit::Money, true) - 3930.0).abs() < 1e-9);
        assert!((level_price(&g, Side::Sell, 0.10, 3936.3, 66.0, LevelUnit::Money, true) - 3942.9).abs() < 1e-9);
        // gold has 2 digits: 250 points is 2.50
        assert!((level_price(&g, Side::Buy, 0.10, 3936.6, 250.0, LevelUnit::Points, false) - 3939.1).abs() < 1e-9);
        assert_eq!(level_price(&g, Side::Buy, 0.10, 3936.6, 3950.0, LevelUnit::Price, false), 3950.0);
    }

    #[test]
    fn levels_can_be_moved_but_not_across_the_price() {
        let g = inst("XAUUSD");
        let mut a = PaperAccount::default();
        let id = a.open(&g, Side::Buy, 0.10, 3936.30, 3936.60, None, None, 0).unwrap();
        assert!(check_levels(Side::Buy, 3936.3, 3936.6, Some(3930.0), Some(3950.0)).is_ok());
        assert!(check_levels(Side::Buy, 3936.3, 3936.6, Some(3936.3), None).is_err());
        assert!(check_levels(Side::Buy, 3936.3, 3936.6, None, Some(3936.0)).is_err());
        assert!(check_levels(Side::Sell, 3936.3, 3936.6, Some(3940.0), Some(3930.0)).is_ok());
        assert!(check_levels(Side::Sell, 3936.3, 3936.6, Some(3936.0), None).is_err());
        a.set_levels(id, Some(3930.0), Some(3950.0));
        // trail the stop above the entry, then let it be hit: a profit, closed by "stop"
        a.set_levels(id, Some(3940.0), Some(3950.0));
        a.on_price(&g, 3939.9, 3940.2, 1);
        assert!(a.positions.is_empty());
        assert_eq!(a.history[0].reason, "stop");
        // out at the bid of 3939.9, not at the 3940.0 level: +3.3 on 10 oz
        assert!((a.balance - 10_033.0).abs() < 1e-6, "{}", a.balance);
    }

    #[test]
    fn wrong_side_stop_is_refused_and_usdjpy_pnl_is_in_dollars() {
        let g = inst("XAUUSD");
        let mut a = PaperAccount::default();
        assert!(a.open(&g, Side::Buy, 0.1, 3936.3, 3936.6, Some(3940.0), None, 0).is_err());
        let j = inst("USDJPY");
        // 1 lot, +1.00 yen at 154.40 → 100 000 yen ≈ 647.67 USD
        let p = pnl_usd(&j, Side::Buy, 1.0, 153.40, 154.40);
        assert!((p - 100_000.0 / 154.40).abs() < 1e-6);
        // risk: 0.10 lot gold, 6.6 away → 66 USD = 0.66 % of 10 000
        assert!((risk_pct(&g, Side::Buy, 0.10, 3936.6, 3930.0, 10_000.0) - 0.66).abs() < 1e-9);
    }

    #[test]
    fn gaps_fill_at_the_market_and_an_order_cannot_cross_its_own_stop() {
        let g = inst("XAUUSD");
        let mut a = PaperAccount::default();
        // a buy stop at 3945 seen only when the ask is already 3960 fills at 3960
        a.place(&g, Side::Buy, 0.10, 3945.0, None, None, 3936.3, 3936.6).unwrap();
        a.on_price(&g, 3959.7, 3960.0, 1);
        assert_eq!(a.positions[0].entry, 3960.0);
        // a stop loss jumped over leaves at the bid: 3960 → 3940 on 10 oz = −200
        let id = a.positions[0].id;
        a.set_levels(id, Some(3950.0), None);
        a.on_price(&g, 3940.0, 3940.3, 2);
        assert!((a.balance - 9_800.0).abs() < 1e-6, "{}", a.balance);
        // a buy limit with a stop at 3920 cannot be dragged below that stop
        let lim = a.place(&g, Side::Buy, 0.10, 3930.0, Some(3920.0), None, 3940.0, 3940.3).unwrap();
        assert!(a.move_order(lim, 3915.0, 3940.0, 3940.3).is_err());
        assert_eq!(a.orders[0].price, 3930.0);
        a.move_order(lim, 3925.0, 3940.0, 3940.3).unwrap();
        // a limit still fills at its own price
        a.on_price(&g, 3924.0, 3924.3, 3);
        assert_eq!(a.positions[0].entry, 3925.0);
    }
}

// ---------------------------------------------------------------- saving, journal

fn side_key(s: Side) -> &'static str {
    if s == Side::Buy { "buy" } else { "sell" }
}

fn side_of(v: &serde_json::Value) -> Side {
    if v.as_str() == Some("sell") { Side::Sell } else { Side::Buy }
}

impl PaperAccount {
    /// Everything of the account, to be kept between runs.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "start_balance": self.start_balance, "balance": self.balance, "next_id": self.next_id,
            "positions": self.positions.iter().map(|p| serde_json::json!({"id": p.id, "symbol": p.symbol, "side": side_key(p.side), "lots": p.lots, "entry": p.entry, "sl": p.sl, "tp": p.tp, "opened": p.opened, "rule": rule_json(&p.rule)})).collect::<Vec<_>>(),
            "orders": self.orders.iter().map(|o| serde_json::json!({"id": o.id, "symbol": o.symbol, "side": side_key(o.side), "stop": o.stop, "lots": o.lots, "price": o.price, "sl": o.sl, "tp": o.tp, "rule": rule_json(&o.rule)})).collect::<Vec<_>>(),
            "history": self.history.iter().map(|c| serde_json::json!({"symbol": c.symbol, "side": side_key(c.side), "lots": c.lots, "entry": c.entry, "exit": c.exit, "pnl": c.pnl, "closed": c.closed, "reason": c.reason})).collect::<Vec<_>>(),
        })
    }

    /// None when nothing was saved. Entries with broken numbers are left out.
    pub fn from_json(v: &serde_json::Value) -> Option<PaperAccount> {
        let balance = v["balance"].as_f64().filter(|b| b.is_finite())?;
        let num = |x: &serde_json::Value| x.as_f64().filter(|n| n.is_finite());
        let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
        let positions: Vec<Position> = list("positions")
            .iter()
            .filter_map(|p| Some(Position { id: p["id"].as_u64()?, symbol: p["symbol"].as_str()?.to_string(), side: side_of(&p["side"]), lots: num(&p["lots"]).filter(|l| *l > 0.0)?, entry: num(&p["entry"])?, sl: num(&p["sl"]), tp: num(&p["tp"]), opened: p["opened"].as_i64().unwrap_or(0), rule: rule_of(&p["rule"]) }))
            .collect();
        let orders: Vec<Pending> = list("orders")
            .iter()
            .filter_map(|o| Some(Pending { id: o["id"].as_u64()?, symbol: o["symbol"].as_str()?.to_string(), side: side_of(&o["side"]), stop: o["stop"].as_bool().unwrap_or(false), lots: num(&o["lots"]).filter(|l| *l > 0.0)?, price: num(&o["price"])?, sl: num(&o["sl"]), tp: num(&o["tp"]), rule: rule_of(&o["rule"]) }))
            .collect();
        let history: Vec<Closed> = list("history")
            .iter()
            .filter_map(|c| {
                let reason = match c["reason"].as_str().unwrap_or("") {
                    "manual" => "manual",
                    "partial" => "partial",
                    "stop" => "stop",
                    "target" => "target",
                    "replay" => "replay",
                    _ => "closed",
                };
                Some(Closed { symbol: c["symbol"].as_str()?.to_string(), side: side_of(&c["side"]), lots: num(&c["lots"])?, entry: num(&c["entry"])?, exit: num(&c["exit"])?, pnl: num(&c["pnl"])?, closed: c["closed"].as_i64().unwrap_or(0), reason })
            })
            .collect();
        let top = positions.iter().map(|p| p.id).chain(orders.iter().map(|o| o.id)).max().unwrap_or(0);
        Some(PaperAccount { start_balance: num(&v["start_balance"]).unwrap_or(10_000.0), balance, positions, orders, history, next_id: v["next_id"].as_u64().unwrap_or(1).max(top + 1) })
    }
}

/// What the closed trades add up to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub trades: usize,
    pub wins: usize,
    pub losses: usize,
    pub net: f64,
    pub gross_win: f64,
    pub gross_loss: f64,
    pub best: f64,
    pub worst: f64,
    /// Largest fall of the running result from a peak.
    pub drawdown: f64,
    /// Longest run of losing trades one after another.
    pub losing_run: usize,
}

impl Stats {
    pub fn win_rate(&self) -> f64 {
        if self.trades > 0 { 100.0 * self.wins as f64 / self.trades as f64 } else { 0.0 }
    }
    pub fn profit_factor(&self) -> f64 {
        if self.gross_loss > 0.0 { self.gross_win / self.gross_loss } else { f64::NAN }
    }
    pub fn avg_win(&self) -> f64 {
        if self.wins > 0 { self.gross_win / self.wins as f64 } else { 0.0 }
    }
    /// What a trade brings on average.
    pub fn expectancy(&self) -> f64 {
        if self.trades > 0 { self.net / self.trades as f64 } else { 0.0 }
    }
    pub fn avg_loss(&self) -> f64 {
        if self.losses > 0 { -self.gross_loss / self.losses as f64 } else { 0.0 }
    }
}

pub fn stats(history: &[Closed]) -> Stats {
    let mut s = Stats::default();
    let (mut run, mut peak) = (0.0f64, 0.0f64);
    let mut streak = 0;
    for c in history {
        streak = if c.pnl < 0.0 { streak + 1 } else { 0 };
        s.losing_run = s.losing_run.max(streak);
        s.trades += 1;
        s.net += c.pnl;
        if c.pnl > 0.0 {
            s.wins += 1;
            s.gross_win += c.pnl;
        } else if c.pnl < 0.0 {
            s.losses += 1;
            s.gross_loss -= c.pnl;
        }
        s.best = s.best.max(c.pnl);
        s.worst = s.worst.min(c.pnl);
        run += c.pnl;
        peak = peak.max(run);
        s.drawdown = s.drawdown.max(peak - run);
    }
    s
}

/// The closed trades in groups (by symbol, by day, ...), each with its own figures, in the
/// order the groups first appear.
pub fn breakdown(history: &[Closed], key: impl Fn(&Closed) -> String) -> Vec<(String, Stats)> {
    let mut groups: Vec<(String, Vec<Closed>)> = Vec::new();
    for c in history {
        let k = key(c);
        match groups.iter_mut().find(|g| g.0 == k) {
            Some(g) => g.1.push(c.clone()),
            None => groups.push((k, vec![c.clone()])),
        }
    }
    groups.into_iter().map(|(k, list)| (k, stats(&list))).collect()
}

/// The running result after every closed trade, starting from zero.
pub fn equity_curve(history: &[Closed]) -> Vec<f64> {
    let mut run = 0.0;
    std::iter::once(0.0).chain(history.iter().map(|c| {
        run += c.pnl;
        run
    })).collect()
}

/// The closed trades as a table for a spreadsheet.
pub fn journal_csv(history: &[Closed]) -> String {
    let mut out = String::from("closed_utc,symbol,side,lots,entry,exit,pnl_usd,reason\n");
    for c in history {
        out.push_str(&format!("{},{},{},{},{},{},{:.2},{}\n", chrono::DateTime::from_timestamp(c.closed, 0).map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default(), c.symbol, c.side.label(), c.lots, c.entry, c.exit, c.pnl, c.reason));
    }
    out
}

#[cfg(test)]
mod journal_tests {
    use super::*;

    #[test]
    fn account_is_saved_and_the_journal_adds_up() {
        let mut a = PaperAccount::default();
        a.balance = 10_150.0;
        a.positions.push(Position { id: 7, symbol: "XAUUSD".into(), side: Side::Sell, lots: 0.1, entry: 3900.0, sl: Some(3910.0), tp: None, opened: 100, rule: None });
        a.orders.push(Pending { id: 9, symbol: "EURUSD".into(), side: Side::Buy, stop: true, lots: 0.5, price: 1.11, sl: None, tp: Some(1.12), rule: None });
        for (pnl, reason) in [(100.0, "target"), (-40.0, "stop"), (-30.0, "manual"), (120.0, "target")] {
            a.history.push(Closed { symbol: "XAUUSD".into(), side: Side::Buy, lots: 0.1, entry: 1.0, exit: 2.0, pnl, closed: 1_700_000_000, reason });
        }
        let b = PaperAccount::from_json(&a.to_json()).unwrap();
        assert_eq!((b.balance, b.positions.len(), b.orders.len(), b.history.len()), (10_150.0, 1, 1, 4));
        assert_eq!((b.positions[0].side, b.positions[0].sl, b.positions[0].tp), (Side::Sell, Some(3910.0), None));
        assert_eq!(b.orders[0], a.orders[0]);
        assert_eq!(b.history[1].reason, "stop");
        // a new order does not reuse an id that is in use
        assert!(b.next_id > 9);
        assert!(PaperAccount::from_json(&serde_json::Value::Null).is_none());
        let s = stats(&a.history);
        assert_eq!((s.trades, s.wins, s.net, s.best, s.worst), (4, 2, 150.0, 120.0, -40.0));
        assert_eq!((s.win_rate(), s.avg_win(), s.avg_loss()), (50.0, 110.0, -35.0));
        assert!((s.profit_factor() - 220.0 / 70.0).abs() < 1e-12);
        // the result went 100 → 60 → 30 → 150: the deepest fall from a peak is 70
        assert_eq!(s.drawdown, 70.0);
        assert_eq!((s.losing_run, s.expectancy()), (2, 37.5));
        assert_eq!(equity_curve(&a.history), vec![0.0, 100.0, 60.0, 30.0, 150.0]);
        let by = breakdown(&a.history, |c| c.reason.to_string());
        assert_eq!(by.iter().map(|g| (g.0.as_str(), g.1.trades, g.1.net)).collect::<Vec<_>>(), vec![("target", 2, 220.0), ("stop", 1, -40.0), ("manual", 1, -30.0)]);
        assert_eq!(journal_csv(&a.history).lines().count(), 5);
    }
}
