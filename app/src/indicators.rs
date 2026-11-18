#![allow(dead_code)]
//! Indicator library. Each indicator turns the CFD bars (plus, where it needs real volume, the
//! matching futures bars) into lines, histograms, markers, levels or a volume profile.

use crate::data::{Bar, Cluster, PriceMap, Trade};
use crate::premindi;
use egui::Color32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane {
    Overlay,
    Lower,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Trend,
    Bands,
    Oscillator,
    Volume,
    OrderFlow,
    Levels,
    /// The set modelled on the reference terminal's console (levels, volume marks, IVL).
    Premium,
    Options,
}

impl Category {
    pub const ALL: [Category; 8] = [
        Category::Trend,
        Category::Bands,
        Category::Oscillator,
        Category::Volume,
        Category::OrderFlow,
        Category::Premium,
        Category::Levels,
        Category::Options,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Category::Trend => "Moving averages & trend",
            Category::Bands => "Bands & channels",
            Category::Oscillator => "Oscillators",
            Category::Volume => "Volume",
            Category::OrderFlow => "Order flow",
            Category::Levels => "Levels & volatility",
            Category::Premium => "Premium indicators",
            Category::Options => "Options & gamma",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    Line,
    Histogram,
    Dots,
    Step,
    /// Stepped like `Step`, but the risers between steps are drawn, so the line is unbroken.
    StepJoined,
}

#[derive(Clone)]
pub struct Line {
    pub name: String,
    pub color: Color32,
    pub values: Vec<f64>,
    pub style: Style,
    pub width: f32,
    /// Per-bar colour (falls back to `color`).
    pub colors: Option<Vec<Color32>>,
    /// Zoom-dependent width: (smallest share of `width` when zoomed out, thinnest px).
    pub zoom_floor: Option<(f32, f32)>,
}

#[derive(Clone)]
pub struct Marker {
    pub idx: usize,
    pub price: f64,
    pub above: bool,
    pub color: Color32,
    pub text: String,
    pub kind: Mark,
}

/// How a marker is drawn.
#[derive(Clone, Copy, PartialEq)]
pub enum Mark {
    /// A small triangle pointing at the bar, with the text beyond it.
    Tag,
    /// A pin bar as the original draws it: a triangle standing on `price` and pointing away
    /// from the bar, with no text.
    Pin,
    /// An accumulation day as the original draws it: a battery with a bolt at the foot of the
    /// price pane (`price` is not used).
    Battery,
}

/// A coloured stretch at a fixed height of the price pane (the original's global extreme): near
/// its top (`top`) or its foot, over these chart bars.
#[derive(Clone)]
pub struct Strip {
    pub from_idx: usize,
    pub to_idx: usize,
    pub top: bool,
    pub color: Color32,
}

/// Sizes of the original's desktop chart look (`ChartElementScales` of its desktop build, see
/// MECHANICS.md, "Original look of levels and marks").
pub const SR_WIDTH_H1: f32 = 7.0 * 1.4;
pub const SR_WIDTH: f32 = 1.7 * 1.4;
pub const VOL_LEVEL_WIDTH: f32 = 0.5 * 1.3;
pub const VOL_LEVEL_WIDTH_TOP: f32 = 2.5 * 1.3;
pub const DAY_EXT_WIDTH: f32 = 1.4 * 0.6;
pub const LEVEL_TEXT: f32 = 16.0 * 1.275;
pub const LEVEL_TEXT_GAP: f32 = 2.0 * 2.5;
pub const PIN_SCALE: f32 = 1.5;
pub const PIN_MIN: f32 = 2.0 * 0.75;
pub const QUBE_SCALE: f32 = 0.6667;
pub const QUBE_MIN: f32 = 2.0;

/// The band a level reaction is drawn with, as the original's level mapper and painter set it
/// (see MECHANICS.md, "Level Reaction"): 10 units thick at normal zoom, never thinner than 8
/// for a finished day or 5 for the running one, filled at opacity 156 of 255.
pub const REACTION_BAND: f32 = 10.0;
pub const REACTION_MIN_DONE: f32 = 8.0;
pub const REACTION_MIN_RUNNING: f32 = 5.0;
pub const REACTION_ALPHA: u8 = 156;

#[derive(Clone)]
pub struct Level {
    pub price: f64,
    pub color: Color32,
    pub label: String,
    pub dashed: bool,
    pub width: f32,
    pub from_idx: Option<usize>,
    pub to_idx: Option<usize>,
    /// Over 0 for a band (a level reaction): the least thickness it keeps when zoomed out.
    /// 0 for an ordinary line.
    pub band_min: f32,
    /// A level kept at the futures price steps on the chart from day to day: (chart bar a
    /// stretch starts at, its price), oldest first; `price` is the newest one. Empty for a
    /// level at one price.
    pub steps: Vec<(usize, f64)>,
}

#[derive(Clone)]
pub struct Bubble {
    pub idx: usize,
    pub price: f64,
    pub size: f64,
    pub buy: bool,
}

#[derive(Clone, Default)]
pub struct Profile {
    /// (price low, price high, volume, buy volume)
    pub rows: Vec<(f64, f64, f64, f64)>,
    pub poc: f64,
    pub vah: f64,
    pub val: f64,
    /// 0 buy and sell, 1 total, 2 delta.
    pub mode: u8,
    /// Longest bar as a share of the chart width, percent.
    pub width_pct: f32,
}

#[derive(Clone, Default)]
pub struct Output {
    pub lines: Vec<Line>,
    pub markers: Vec<Marker>,
    pub levels: Vec<Level>,
    pub bubbles: Vec<Bubble>,
    pub profile: Option<Profile>,
    /// Filled area between two lines (indexes into `lines`).
    pub fills: Vec<(usize, usize, Color32)>,
    /// Horizontal guide values for lower panes (e.g. 30/70).
    pub guides: Vec<f64>,
    pub note: Option<String>,
    /// Per-session profiles (volume or TPO), drawn at the left edge of each session.
    pub day_profiles: Vec<DayProfile>,
    /// Per-bar number rows for a table pane (cluster statistic).
    pub table: Vec<TableRow>,
    /// Stretches at the top or the foot of the price pane.
    pub strips: Vec<Strip>,
}

/// A profile of one session in CFD prices: row k covers `lo + k*step ..`.
#[derive(Clone, Default)]
pub struct DayProfile {
    pub from_idx: usize,
    pub to_idx: usize,
    pub lo: f64,
    pub step: f64,
    pub total: Vec<f32>,
    /// Buy-aggressor part of each row's total (empty for TPO).
    pub buy: Vec<f32>,
    pub poc: usize,
    pub va_lo: usize,
    pub va_hi: usize,
    pub tpo: bool,
    /// 0 buy and sell, 1 total, 2 delta.
    pub mode: u8,
    /// Longest bar as a share of the session's width, percent.
    pub width_pct: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    /// Shaded by size, one neutral colour.
    Amount,
    /// Shaded by size, buy / sell colour by sign.
    Signed,
}

#[derive(Clone)]
pub struct TableRow {
    pub name: &'static str,
    pub values: Vec<f64>,
    pub kind: RowKind,
    pub percent: bool,
}

/// Value area around the busiest row: grow one row at a time towards the larger neighbour (ties
/// go up) until `pct` of the total is inside. Returns (poc, lowest row, highest row).
pub fn value_area(rows: &[f32], pct: f64) -> Option<(usize, usize, usize)> {
    let total: f64 = rows.iter().map(|x| *x as f64).sum();
    if total <= 0.0 {
        return None;
    }
    // first maximum from the top, so ties keep the higher price
    let mut poc = rows.len() - 1;
    for k in (0..rows.len()).rev() {
        if rows[k] > rows[poc] {
            poc = k;
        }
    }
    let (mut lo, mut hi, mut acc) = (poc, poc, rows[poc] as f64);
    let target = total * pct.clamp(0.0, 1.0);
    while acc < target && (lo > 0 || hi + 1 < rows.len()) {
        let up = if hi + 1 < rows.len() { rows[hi + 1] as f64 } else { -1.0 };
        let down = if lo > 0 { rows[lo - 1] as f64 } else { -1.0 };
        if up >= down {
            hi += 1;
            acc += up;
        } else {
            lo -= 1;
            acc += down;
        }
    }
    Some((poc, lo, hi))
}

pub struct Def {
    pub id: &'static str,
    pub name: &'static str,
    pub cat: Category,
    pub pane: Pane,
    /// Needs real exchange volume / trades: computed from the futures feed.
    pub futures: bool,
    pub params: &'static [(&'static str, f64)],
}

pub const DEFS: &[Def] = &[
    // trend
    Def { id: "sma", name: "Simple Moving Average", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("Length", 20.0)] },
    Def { id: "ema", name: "Exponential Moving Average", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("Length", 50.0)] },
    Def { id: "wma", name: "Weighted Moving Average", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("Length", 20.0)] },
    Def { id: "hma", name: "Hull Moving Average", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("Length", 21.0)] },
    Def { id: "dema", name: "Double EMA", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("Length", 21.0)] },
    Def { id: "tema", name: "Triple EMA", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("Length", 21.0)] },
    Def { id: "smma", name: "Smoothed Moving Average (RMA)", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("Length", 20.0)] },
    Def { id: "kama", name: "Kaufman Adaptive MA", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("Length", 10.0), ("Fast", 2.0), ("Slow", 30.0)] },
    Def { id: "linreg", name: "Linear Regression Curve", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("Length", 50.0)] },
    Def { id: "psar", name: "Parabolic SAR", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("Step", 0.02), ("Max", 0.2)] },
    Def { id: "supertrend", name: "Supertrend", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("ATR length", 10.0), ("Factor", 3.0)] },
    Def { id: "ichimoku", name: "Ichimoku Cloud", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("Conversion", 9.0), ("Base", 26.0), ("Span B", 52.0)] },
    Def { id: "zigzag", name: "Zig Zag", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("Deviation", 0.6), ("Measure", 0.0), ("Ignore wicks", 0.0)] },
    Def { id: "pivots", name: "Pivot Points", cat: Category::Trend, pane: Pane::Overlay, futures: false, params: &[("Formula", 0.0), ("Period", 0.0)] },
    // bands
    Def { id: "bb", name: "Bollinger Bands", cat: Category::Bands, pane: Pane::Overlay, futures: false, params: &[("Length", 20.0), ("StdDev", 2.0), ("MA type", 0.0)] },
    Def { id: "keltner", name: "Keltner Channels", cat: Category::Bands, pane: Pane::Overlay, futures: false, params: &[("Length", 20.0), ("ATR mult", 2.0)] },
    Def { id: "donchian", name: "Donchian Channels", cat: Category::Bands, pane: Pane::Overlay, futures: false, params: &[("Length", 20.0)] },
    Def { id: "envelope", name: "Envelope", cat: Category::Bands, pane: Pane::Overlay, futures: false, params: &[("Length", 20.0), ("Width", 1.0), ("Measure", 0.0)] },
    // oscillators
    Def { id: "rsi", name: "Relative Strength Index", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("Length", 14.0), ("Upper band", 70.0), ("Lower band", 30.0), ("Smoothing MA (0 = off)", 0.0)] },
    Def { id: "macd", name: "MACD", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("Fast", 12.0), ("Slow", 26.0), ("Signal", 9.0), ("MA type", 1.0), ("Signal MA type", 1.0)] },
    Def { id: "stoch", name: "Stochastic", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("%K", 14.0), ("%D", 3.0), ("Smooth", 3.0), ("Upper band", 80.0), ("Lower band", 20.0)] },
    Def { id: "stochrsi", name: "Stochastic RSI", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("RSI", 14.0), ("Stoch", 14.0), ("K", 3.0), ("D", 3.0), ("Upper band", 80.0), ("Lower band", 20.0)] },
    Def { id: "cci", name: "Commodity Channel Index", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("Length", 20.0), ("Upper band", 100.0), ("Lower band", -100.0)] },
    Def { id: "willr", name: "Williams %R", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("Length", 14.0), ("Upper band", -20.0), ("Lower band", -80.0)] },
    Def { id: "roc", name: "Rate of Change", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("Length", 9.0)] },
    Def { id: "mom", name: "Momentum", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("Length", 10.0)] },
    Def { id: "adx", name: "ADX / DMI", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("Length", 14.0)] },
    Def { id: "aroon", name: "Aroon", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("Length", 14.0)] },
    Def { id: "atr", name: "Average True Range", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("Length", 14.0), ("Smoothing type", 3.0)] },
    Def { id: "stdev", name: "Standard Deviation", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("Length", 20.0)] },
    Def { id: "trix", name: "TRIX", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("Length", 15.0)] },
    Def { id: "ao", name: "Awesome Oscillator", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[] },
    Def { id: "uo", name: "Ultimate Oscillator", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("Fast", 7.0), ("Mid", 14.0), ("Slow", 28.0)] },
    Def { id: "dpo", name: "Detrended Price Oscillator", cat: Category::Oscillator, pane: Pane::Lower, futures: false, params: &[("Length", 21.0)] },
    // volume (futures)
    Def { id: "volume", name: "Volume", cat: Category::Volume, pane: Pane::Lower, futures: true, params: &[("MA length", 20.0), ("Colour by", 0.0), ("Show", 0.0), ("Filter (highlight from)", 0.0), ("Highest line period (0 = off)", 0.0), ("Minor level (0 = off)", 0.0), ("Major level (0 = off)", 0.0)] },
    Def { id: "vwap", name: "VWAP", cat: Category::Volume, pane: Pane::Overlay, futures: true, params: &[("Band 1 StdDev", 1.0), ("Band 2 StdDev (0 = off)", 0.0), ("Band 3 StdDev (0 = off)", 0.0), ("Period", 0.0), ("Price", 0.0), ("Previous period level", 0.0), ("Mode", 0.0), ("Weight", 0.0)] },
    Def { id: "vwma", name: "Volume-Weighted MA", cat: Category::Volume, pane: Pane::Overlay, futures: true, params: &[("Length", 20.0)] },
    Def { id: "obv", name: "On-Balance Volume", cat: Category::Volume, pane: Pane::Lower, futures: true, params: &[] },
    Def { id: "mfi", name: "Money Flow Index", cat: Category::Volume, pane: Pane::Lower, futures: true, params: &[("Length", 14.0), ("Upper band", 80.0), ("Lower band", 20.0)] },
    Def { id: "cmf", name: "Chaikin Money Flow", cat: Category::Volume, pane: Pane::Lower, futures: true, params: &[("Length", 20.0)] },
    Def { id: "adl", name: "Accumulation / Distribution", cat: Category::Volume, pane: Pane::Lower, futures: true, params: &[] },
    Def { id: "vprofile", name: "Volume Profile (last days)", cat: Category::Volume, pane: Pane::Overlay, futures: true, params: &[("Days", 5.0), ("Value area %", 70.0), ("Show", 0.0), ("Width %", 20.0)] },
    Def { id: "sessionvp", name: "Session Volume Profile", cat: Category::Volume, pane: Pane::Overlay, futures: true, params: &[("Value area %", 70.0), ("Period", 0.0), ("Show", 0.0), ("Width %", 32.0)] },
    Def { id: "nakedpoc", name: "Naked POC", cat: Category::Volume, pane: Pane::Overlay, futures: true, params: &[("Period", 0.0), ("Periods back", 20.0)] },
    Def { id: "tpo", name: "TPO / Market Profile", cat: Category::Volume, pane: Pane::Overlay, futures: false, params: &[("Period, min", 30.0), ("Value area %", 70.0)] },
    // order flow
    Def { id: "delta", name: "Bar Delta", cat: Category::OrderFlow, pane: Pane::Lower, futures: true, params: &[("Bar direction", 0.0), ("Divergence marks", 0.0), ("Filter (min |delta|)", 0.0), ("Bars", 0.0), ("Delta sign", 0.0)] },
    Def { id: "cvd", name: "Cumulative Volume Delta", cat: Category::OrderFlow, pane: Pane::Lower, futures: true, params: &[("Reset", 1.0), ("View", 0.0)] },
    Def { id: "deltachange", name: "Delta Change", cat: Category::OrderFlow, pane: Pane::Lower, futures: true, params: &[] },
    Def { id: "bigtrades", name: "Big Trades", cat: Category::OrderFlow, pane: Pane::Overlay, futures: true, params: &[("Percentile", 97.0), ("Filter", 0.0), ("Minimum size", 50.0), ("Maximum size (0 = none)", 0.0), ("Side", 0.0)] },
    Def { id: "dom", name: "Depth of Market (resting orders)", cat: Category::OrderFlow, pane: Pane::Overlay, futures: true, params: &[("Levels per side", 200.0), ("Width %", 14.0), ("Sizes on the largest", 1.0), ("Minimum size", 0.0), ("Mode", 0.0)] },
    Def { id: "heatmap", name: "Depth Heatmap (order book history)", cat: Category::OrderFlow, pane: Pane::Overlay, futures: true, params: &[("Levels per side", 60.0), ("Minimum size", 0.0)] },
    Def { id: "clustersearch", name: "Cluster Search", cat: Category::OrderFlow, pane: Pane::Overlay, futures: true, params: &[("Mode", 0.0), ("Minimum", 100.0), ("Maximum (0 = none)", 0.0), ("Auto filter", 1.0), ("Price rows summed", 1.0), ("Location", 0.0), ("Candle", 0.0), ("Min % of bar", 0.0)] },
    Def { id: "unfinished", name: "Unfinished Auction", cat: Category::OrderFlow, pane: Pane::Overlay, futures: true, params: &[("Bid filter", 20.0), ("Ask filter", 20.0)] },
    Def { id: "exhaustion", name: "Exhaustion", cat: Category::OrderFlow, pane: Pane::Overlay, futures: true, params: &[("Levels", 5.0), ("Side", 0.0)] },
    Def { id: "deltaturn", name: "Delta Turnaround", cat: Category::OrderFlow, pane: Pane::Overlay, futures: true, params: &[] },
    Def { id: "bidask", name: "Bid Ask", cat: Category::OrderFlow, pane: Pane::Lower, futures: true, params: &[] },
    Def { id: "bavr", name: "Bid Ask Volume Ratio", cat: Category::OrderFlow, pane: Pane::Lower, futures: true, params: &[("Period", 10.0), ("MA type", 1.0)] },
    Def { id: "marketpower", name: "Market Power (CVD by trade size)", cat: Category::OrderFlow, pane: Pane::Lower, futures: true, params: &[("Min trade size", 0.0), ("Max trade size (0 = none)", 0.0), ("Reset each day", 1.0)] },
    Def { id: "dynlevels", name: "Dynamic Levels (developing POC / VA)", cat: Category::Volume, pane: Pane::Overlay, futures: true, params: &[("Value area %", 70.0), ("Period", 0.0)] },
    Def { id: "cumvol", name: "Cumulative Daily Volume", cat: Category::Volume, pane: Pane::Lower, futures: true, params: &[] },
    Def { id: "relvol", name: "Relative Volume", cat: Category::Volume, pane: Pane::Lower, futures: true, params: &[("Days", 20.0)] },
    Def { id: "ib", name: "Initial Balance", cat: Category::Levels, pane: Pane::Overlay, futures: false, params: &[("Minutes", 60.0), ("Extension 1 (0 = off)", 1.0), ("Extension 2 (0 = off)", 2.0), ("Extension 3 (0 = off)", 3.0)] },
    Def { id: "clusterstat", name: "Cluster Statistic", cat: Category::OrderFlow, pane: Pane::Lower, futures: true, params: &[("Volume", 1.0), ("Delta", 1.0), ("Delta %", 1.0), ("Delta change", 1.0), ("Session delta", 1.0), ("Buy volume (ask)", 0.0), ("Sell volume (bid)", 0.0), ("Session delta %", 0.0), ("Session volume", 0.0), ("Volume per second", 0.0), ("Height", 0.0)] },
    Def { id: "stackedimb", name: "Stacked Imbalance", cat: Category::OrderFlow, pane: Pane::Overlay, futures: true, params: &[("Ratio", 3.0), ("Levels", 3.0), ("Min volume", 10.0), ("Until touched", 1.0), ("Ignore zero rows", 0.0), ("Length when not until touched", 10.0)] },
    Def { id: "deltadiv", name: "Delta Divergence", cat: Category::OrderFlow, pane: Pane::Overlay, futures: true, params: &[("Lookback", 10.0)] },
    Def { id: "absorption", name: "Absorption (high volume, small move)", cat: Category::OrderFlow, pane: Pane::Overlay, futures: true, params: &[("Volume x avg", 1.8), ("Range x avg", 0.6)] },
    Def { id: "basis", name: "Price Offset (exchange)", cat: Category::OrderFlow, pane: Pane::Lower, futures: true, params: &[("Average length", 50.0)] },
    // premium indicators (the reference terminal's console)
    Def { id: "atrbands", name: "ATR Range (daily, 1.0x / 1.5x)", cat: Category::Premium, pane: Pane::Overlay, futures: false, params: &[("Sessions", 5.0), ("Opacity", 1.0), ("Inner 0.5x lines", 0.0)] },
    Def { id: "pinbars", name: "Pin Bars", cat: Category::Premium, pane: Pane::Overlay, futures: false, params: &[("ATR hours", 69.0), ("Long wick, x ATR", 0.95), ("Short wick, x ATR", 0.45)] },
    Def { id: "dayext", name: "Previous Period Extremes", cat: Category::Premium, pane: Pane::Overlay, futures: false, params: &[("Period", 0.0), ("Open and close", 0.0), ("False breakout marks", 1.0)] },
    Def { id: "globalext", name: "Global Extreme (futures quarter)", cat: Category::Premium, pane: Pane::Overlay, futures: false, params: &[("Bars it stays marked", 23.0)] },
    Def { id: "srlevels", name: "Liquidity Levels (support / resistance)", cat: Category::Premium, pane: Pane::Overlay, futures: false, params: &[("Clear bars each side", 100.0), ("Days kept after a break", 14.0), ("Levels of the past", 1.0)] },
    Def { id: "vollevels", name: "Volume Levels", cat: Category::Premium, pane: Pane::Overlay, futures: true, params: &[("Months alive", 6.0), ("Made by", 0.0)] },
    Def { id: "reaction", name: "Level Reaction", cat: Category::Premium, pane: Pane::Overlay, futures: true, params: &[("Liquidity levels", 1.0), ("Volume levels", 1.0), ("Day extremes", 0.0)] },
    Def { id: "ivl", name: "IVL (intraday volume levels)", cat: Category::Premium, pane: Pane::Overlay, futures: true, params: &[("History", 0.0), ("Extreme only", 0.0)] },
    Def { id: "spreads", name: "Spread (candle body / hourly ATR)", cat: Category::Premium, pane: Pane::Lower, futures: false, params: &[("ATR hours", 69.0)] },
    Def { id: "volmarks", name: "Volume Marks", cat: Category::Premium, pane: Pane::Lower, futures: true, params: &[] },
    Def { id: "accrual", name: "Accumulation Day", cat: Category::Premium, pane: Pane::Overlay, futures: false, params: &[] },
    Def { id: "volatility", name: "Volatility Alerts (1.0 / 1.5 ATR)", cat: Category::Levels, pane: Pane::Overlay, futures: false, params: &[("ATR length", 14.0)] },
    // options
    Def { id: "gexlevels", name: "Gamma Levels (walls, zero gamma)", cat: Category::Options, pane: Pane::Overlay, futures: false, params: &[("Top strikes", 4.0)] },
];

/// The premium indicators, in the order of the reference console's buttons (Spreads, V. Marks,
/// Volume, Accrual, Pinbar, Range, S/R Levels, V. Levels with Prolong, Day Ext, Reaction, Q-Ext, IVL).
pub const PREMIUM_SET: [&str; 12] = ["spreads", "volmarks", "volume", "accrual", "pinbars", "atrbands", "srlevels", "vollevels", "dayext", "reaction", "globalext", "ivl"];

pub fn def(id: &str) -> &'static Def {
    DEFS.iter().find(|d| d.id == id).unwrap_or(&DEFS[0])
}

/// Whether the layer's main colour reaches the chart for this indicator. The others draw in
/// fixed colours (buy / sell, gold) or are styled line by line, so the setting is not offered.
pub fn uses_main_colour(id: &str) -> bool {
    matches!(id, 
        "sma" | "ema" | "wma" | "hma" | "dema" | "tema" | "smma" | "kama" | "linreg" | "zigzag" | "pivots" | "bb" | "keltner" | "donchian" | "envelope" | "cci" | "willr" | "roc" | "mom" | "stdev" | "trix" | "uo" | "dpo" | "vwma" | "obv" | "cmf" | "adl" | "nakedpoc" | "tpo" | "cumvol"
    )
}

pub fn buy_col() -> Color32 {
    crate::theme::pal().buy
}
pub fn sell_col() -> Color32 {
    crate::theme::pal().sell
}
pub fn gold() -> Color32 {
    crate::theme::pal().gold
}
pub fn muted() -> Color32 {
    crate::theme::pal().muted
}
fn text_col() -> Color32 {
    crate::theme::pal().text
}
/// Neutral series colour k from the theme.
pub fn ser(k: usize) -> Color32 {
    let p = crate::theme::series_palette();
    p[k % p.len()]
}

/// ATR range multiples. 1.0 (the grey zone's boundaries, server fields atrRUp/atrRDn) and 1.5 (the
/// outer lines, atrRUpOuter/atrRDnOuter) follow the original's volatility alert names
/// (ELEVATED_VOLATILITY_1_0_ATR, EXTREME_VOLATILITY_1_5_ATR) and its "ATR range" help pages.
pub const ATR_MAIN: f64 = 1.0;
pub const ATR_OUTER: f64 = 1.5;
/// The inner pair the server also sends (atrRUpInner/atrRDnInner); the original never draws it.
pub const ATR_INNER: f64 = 0.5;
/// ATR range look: the original's light style preset (ChartStyleSettings$a.f(), ARGB ints) as
/// drawn by its ATR painter (com.uniqlab.chart.a.b.b.a). Translucent ones are stored premultiplied.
pub const ATR_FILL_INNER: Color32 = Color32::from_rgba_premultiplied(46, 46, 46, 56); // 0x38D0D0D0
pub const ATR_STROKE_INNER: Color32 = Color32::from_rgba_premultiplied(21, 21, 21, 128); // 0x802A2A2A
pub const ATR_OUTER_TOP: Color32 = Color32::from_rgba_premultiplied(153, 87, 88, 153); // 0x99FF9193
pub const ATR_OUTER_BOTTOM: Color32 = Color32::from_rgb(0x91, 0xFF, 0xAE); // 0xFF91FFAE
/// Default layer opacity of the ATR band (com.uniqlab.chart.a.k "ChartLayerAlpha", default-args
/// constructor sets atrBand, pinBars, qubes and extremes to 1.0).
pub const ATR_LAYER_ALPHA: f32 = 1.0;
pub const ATR_STROKE_INNER_WIDTH: f32 = 0.5;
pub const ATR_OUTER_WIDTH: f32 = 1.7;
/// Zoomed out, the painter thins the lines: outer down to 0.23529412 of their width (at least
/// 0.5 px), inner down to 0.3 (at least 0.2 px).
pub const ATR_OUTER_ZOOM_FLOOR: f32 = 0.23529412;
pub const ATR_OUTER_MIN_PX: f32 = 0.5;
pub const ATR_INNER_ZOOM_FLOOR: f32 = 0.3;
pub const ATR_INNER_MIN_PX: f32 = 0.2;
/// Zoom range of the original's width curve (com.uniqlab.chart.a.r.a(DFFDD)F with the defaults of
/// its synthetic overload: 5 and 250): full width at 5 visible bars, the floor share at 250.
pub const ZOOM_FULL_BARS: f64 = 5.0;
pub const ZOOM_THIN_BARS: f64 = 250.0;

/// Width of a line with `visible_bars` bars on screen: straight interpolation between the full
/// width and floor x width, clamped, then never below the thinnest px (com.uniqlab.chart.a.r.a).
/// Crisp lines (com.uniqlab.chart.a.b.b.a(ZF)F): a stroke is drawn at least 1 px wide; the
/// thinner width it wanted becomes opacity instead (com.uniqlab.chart.b.d.l.a(FFF)F:
/// clamp(wanted / drawn, 0.25, 1)). Returns (drawn width, opacity factor).
pub const CRISP_MIN_PX: f32 = 1.0;
pub const CRISP_MIN_ALPHA: f32 = 0.25;
pub fn crisp_stroke(wanted: f32) -> (f32, f32) {
    let drawn = wanted.max(CRISP_MIN_PX);
    if wanted <= 0.0 {
        return (drawn, 1.0);
    }
    (drawn, (wanted / drawn).clamp(CRISP_MIN_ALPHA, 1.0))
}

pub fn zoomed_width(l: &Line, visible_bars: f64) -> f32 {
    match l.zoom_floor {
        Some((floor, min_px)) => {
            let t = ((visible_bars - ZOOM_FULL_BARS) / (ZOOM_THIN_BARS - ZOOM_FULL_BARS)).clamp(0.0, 1.0) as f32;
            let thin = l.width * floor;
            (l.width + (thin - l.width) * t).max(min_px)
        }
        None => l.width,
    }
}
/// Pin bar marker offset: 15% of the bar range beyond the extreme (original pin-bar mapper).
pub const PIN_OFFSET: f64 = 0.15;

/// Everything an indicator may read. Futures data arrives already matched to the CFD bars.
pub struct Ctx<'a> {
    pub bars: &'a [Bar],
    /// Futures bar of each CFD bar: volume and delta, prices converted to the CFD's quote
    /// convention (the basis is not taken off).
    pub fut: &'a [Option<Bar>],
    /// Smoothed futures - CFD difference per bar.
    pub basis: &'a [f64],
    /// Futures volume at CFD price rows per bar.
    pub clusters: &'a [Option<Cluster>],
    /// Futures trades in raw futures quotes.
    pub trades: &'a [Trade],
    pub map: PriceMap,
    /// Bar length in seconds.
    pub step_secs: i64,
    /// Finer futures bars than the chart's (raw futures quotes), where the feed gave them.
    pub fine: &'a [Bar],
    /// Gamma levels in CFD prices: (price, label, color)
    pub gamma_levels: &'a [(f64, String, Color32)],
    /// Which price the indicator is computed from (index into `SOURCES`).
    pub source: u8,
}

/// Settings that are a choice from a list, not a number. The stored value is the option's index.
/// A two-option "Off" / "On" list is a switch.
pub fn choices(id: &str, param: &str) -> Option<&'static [&'static str]> {
    const SWITCH: &[&str] = &["Off", "On"];
    const MA: &[&str] = &["SMA", "EMA", "WMA", "SMMA"];
    Some(match (id, param) {
        (_, "MA type") | (_, "Signal MA type") | (_, "Smoothing type") => MA,
        ("delta", "Bar direction") => &["Signed", "All up (minimised)"],
        ("delta", "Divergence marks") => SWITCH,
        ("delta", "Bars") => &["Any", "Bullish", "Bearish"],
        ("delta", "Delta sign") => &["Any", "Positive", "Negative"],
        ("vwap", "Mode") => &["VWAP", "TWAP"],
        ("vwap", "Weight") => &["Total volume", "Buy volume", "Sell volume"],
        ("stackedimb", "Ignore zero rows") => SWITCH,
        ("dom", "Mode") => &["Levels", "Cumulative"],
        ("zigzag", "Ignore wicks") => SWITCH,
        ("envelope", "Measure") => &["Percent", "Price"],
        ("clustersearch", "Mode") => &["Volume", "Bid", "Ask", "Delta", "Bar POC"],
        ("clustersearch", "Auto filter") => SWITCH,
        ("clustersearch", "Location") => &["Any", "At high", "At low", "Body", "Upper wick", "Lower wick"],
        ("clustersearch", "Candle") => &["Any", "Bullish", "Bearish"],
        ("exhaustion", "Side") => &["Bid and ask", "Bid", "Ask"],
        ("dynlevels", "Period") => &["Day", "Week", "Month"],
        ("marketpower", "Reset each day") => SWITCH,
        ("cvd", "Reset") => &["Never", "Each day", "Each week"],
        ("cvd", "View") => &["Line", "Bars"],
        ("volume", "Colour by") => &["Candle direction", "Delta"],
        ("volume", "Show") => &["Volume", "Buy volume", "Sell volume"],
        ("vwap", "Period") => &["Day", "Week", "Month", "All bars", "Hour", "4 hours"],
        ("vwap", "Price") => &["Typical (HLC3)", "Close"],
        ("vwap", "Previous period level") => SWITCH,
        ("bigtrades", "Filter") => &["Percentile", "Minimum size"],
        ("bigtrades", "Side") => &["Both", "Buys", "Sells"],
        ("stackedimb", "Until touched") => SWITCH,
        ("dayext", "Period") => &["Previous day", "Previous week", "Previous month", "Current day", "Current week", "Current month"],
        ("dayext", "Open and close") => SWITCH,
        ("dayext", "False breakout marks") => SWITCH,
        ("atrbands", "Inner 0.5x lines") => SWITCH,
        ("srlevels", "Levels of the past") => SWITCH,
        ("vollevels", "Made by") => &["Top two volumes of 20 sessions", "Every very high volume mark"],
        ("reaction", _) => SWITCH,
        ("ivl", "History") => &["Last 3 days", "Full"],
        ("ivl", "Extreme only") => SWITCH,
        ("pivots", "Formula") => &["Classic", "Fibonacci", "Camarilla", "Woodie"],
        ("pivots", "Period") => &["Day", "Week", "Month"],
        ("zigzag", "Measure") => &["Percent", "Price"],
        ("sessionvp", "Period") => &["Day", "Week", "Month"],
        ("nakedpoc", "Period") => &["Day", "Week", "Month"],
        ("sessionvp", "Show") => &["Buy and sell", "Total", "Delta"],
        ("vprofile", "Show") => &["Buy and sell", "Total", "Delta"],
        ("clusterstat", _) => SWITCH,
        ("dom", "Sizes on the largest") => SWITCH,
        _ => return None,
    })
}

/// Price sources an indicator can be computed from.
pub const SOURCES: [&str; 7] = ["Close", "Open", "High", "Low", "HL2", "HLC3", "OHLC4"];

pub fn source_value(b: &Bar, source: u8) -> f64 {
    match source {
        1 => b.o,
        2 => b.h,
        3 => b.l,
        4 => (b.h + b.l) / 2.0,
        5 => (b.h + b.l + b.c) / 3.0,
        6 => (b.o + b.h + b.l + b.c) / 4.0,
        _ => b.c,
    }
}

/// Indicators whose main input is a single price series (so "Source" applies).
pub fn has_source(id: &str) -> bool {
    matches!(id, "sma" | "ema" | "wma" | "hma" | "dema" | "tema" | "smma" | "kama" | "linreg" | "bb" | "envelope" | "rsi" | "macd" | "stochrsi" | "roc" | "mom" | "stdev" | "trix" | "dpo" | "vwma")
}

impl<'a> Ctx<'a> {
    fn fvol(&self) -> Vec<f64> {
        (0..self.bars.len()).map(|i| self.fut.get(i).copied().flatten().map(|f| f.v).unwrap_or(f64::NAN)).collect()
    }
    fn fdelta(&self) -> Vec<f64> {
        (0..self.bars.len()).map(|i| self.fut.get(i).copied().flatten().map(|f| f.delta).unwrap_or(f64::NAN)).collect()
    }
    fn raw_basis(&self) -> Vec<f64> {
        self.bars.iter().enumerate().map(|(i, b)| self.fut.get(i).copied().flatten().map(|f| f.c - b.c).unwrap_or(f64::NAN)).collect()
    }
    /// Merges the clusters of bars `from..=to` into one profile on a common grid:
    /// (lowest price, row height, total per row, buy volume per row).
    fn merged(&self, from: usize, to: usize) -> Option<(f64, f64, Vec<f32>, Vec<f32>)> {
        if self.clusters.is_empty() {
            return None;
        }
        let cl: Vec<&Cluster> = (from..=to.min(self.clusters.len() - 1)).filter_map(|i| self.clusters[i].as_ref()).collect();
        let step = cl.first()?.step;
        let lo = cl.iter().map(|c| c.lo).fold(f64::MAX, f64::min);
        let hi = cl.iter().map(|c| c.lo + c.step * c.bid.len() as f64).fold(f64::MIN, f64::max);
        let rows = (((hi - lo) / step).round() as usize).clamp(1, 20000);
        let (mut tot, mut buy) = (vec![0f32; rows], vec![0f32; rows]);
        for c in cl {
            let off = ((c.lo - lo) / step).round() as usize;
            for k in 0..c.bid.len() {
                if off + k < rows {
                    tot[off + k] += c.bid[k] + c.ask[k];
                    buy[off + k] += c.ask[k];
                }
            }
        }
        Some((lo, step, tot, buy))
    }
}

// ---------------------------------------------------------------- math helpers

fn z(x: f64) -> f64 {
    if x.is_nan() {
        0.0
    } else {
        x
    }
}

/// Simple moving average. A window that holds a missing value (NaN) has no average: counting
/// the gap as 0 would draw a warm-up ramp from zero under every oscillator built on it.
pub fn sma(v: &[f64], n: usize) -> Vec<f64> {
    let n = n.max(1);
    let mut out = vec![f64::NAN; v.len()];
    let (mut sum, mut bad) = (0.0, 0usize);
    for i in 0..v.len() {
        if v[i].is_nan() {
            bad += 1;
        } else {
            sum += v[i];
        }
        if i >= n {
            if v[i - n].is_nan() {
                bad -= 1;
            } else {
                sum -= v[i - n];
            }
        }
        if i + 1 >= n && bad == 0 {
            out[i] = sum / n as f64;
        }
    }
    out
}

/// Average of the values present in the window, for series with gaps in the middle (bars
/// without a futures bar): a gap neither counts as 0 nor blanks the next `n` bars.
pub fn sma_gaps(v: &[f64], n: usize) -> Vec<f64> {
    let n = n.max(1);
    let mut out = vec![f64::NAN; v.len()];
    let (mut sum, mut cnt) = (0.0, 0usize);
    for i in 0..v.len() {
        if !v[i].is_nan() {
            sum += v[i];
            cnt += 1;
        }
        if i >= n && !v[i - n].is_nan() {
            sum -= v[i - n];
            cnt -= 1;
        }
        if i + 1 >= n && cnt > 0 {
            out[i] = sum / cnt as f64;
        }
    }
    out
}

pub fn ema(v: &[f64], n: usize) -> Vec<f64> {
    smooth(v, 2.0 / (n.max(1) as f64 + 1.0), n)
}

/// Wilder's smoothing (RMA).
pub fn rma(v: &[f64], n: usize) -> Vec<f64> {
    smooth(v, 1.0 / n.max(1) as f64, n)
}

fn smooth(v: &[f64], k: f64, n: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; v.len()];
    let mut acc = f64::NAN;
    let mut seen = 0usize;
    let mut seed = 0.0;
    for i in 0..v.len() {
        if v[i].is_nan() {
            out[i] = acc;
            continue;
        }
        if acc.is_nan() {
            seen += 1;
            seed += v[i];
            if seen >= n.max(1) {
                acc = seed / seen as f64;
            }
        } else {
            acc += k * (v[i] - acc);
        }
        out[i] = acc;
    }
    out
}

pub fn wma(v: &[f64], n: usize) -> Vec<f64> {
    let n = n.max(1);
    let denom = (n * (n + 1)) as f64 / 2.0;
    (0..v.len())
        .map(|i| {
            if i + 1 < n {
                return f64::NAN;
            }
            let mut s = 0.0;
            for k in 0..n {
                s += v[i + 1 - n + k] * (k + 1) as f64;
            }
            s / denom
        })
        .collect()
}

pub fn stdev(v: &[f64], n: usize) -> Vec<f64> {
    let m = sma(v, n);
    (0..v.len())
        .map(|i| {
            if m[i].is_nan() {
                return f64::NAN;
            }
            let s: f64 = v[i + 1 - n..=i].iter().map(|x| (x - m[i]).powi(2)).sum();
            (s / n as f64).sqrt()
        })
        .collect()
}

pub fn true_range(b: &[Bar]) -> Vec<f64> {
    (0..b.len())
        .map(|i| {
            if i == 0 {
                b[i].h - b[i].l
            } else {
                let pc = b[i - 1].c;
                (b[i].h - b[i].l).max((b[i].h - pc).abs()).max((b[i].l - pc).abs())
            }
        })
        .collect()
}

pub fn atr(b: &[Bar], n: usize) -> Vec<f64> {
    rma(&true_range(b), n)
}

fn highest(v: &[f64], n: usize, i: usize) -> f64 {
    let s = (i + 1).saturating_sub(n);
    v[s..=i].iter().cloned().fold(f64::MIN, f64::max)
}
fn lowest(v: &[f64], n: usize, i: usize) -> f64 {
    let s = (i + 1).saturating_sub(n);
    v[s..=i].iter().cloned().fold(f64::MAX, f64::min)
}

fn rsi_of(v: &[f64], n: usize) -> Vec<f64> {
    let mut up = vec![f64::NAN; v.len()];
    let mut dn = vec![f64::NAN; v.len()];
    for i in 1..v.len() {
        let d = v[i] - v[i - 1];
        up[i] = d.max(0.0);
        dn[i] = (-d).max(0.0);
    }
    let au = rma(&up, n);
    let ad = rma(&dn, n);
    au.iter()
        .zip(ad.iter())
        .map(|(u, d)| if d.is_nan() { f64::NAN } else if *d == 0.0 { 100.0 } else { 100.0 - 100.0 / (1.0 + u / d) })
        .collect()
}

fn stoch_of(v: &[f64], hi: &[f64], lo: &[f64], n: usize) -> Vec<f64> {
    (0..v.len())
        .map(|i| {
            if i + 1 < n || v[i].is_nan() || hi[i + 1 - n].is_nan() || lo[i + 1 - n].is_nan() {
                return f64::NAN;
            }
            let h = highest(hi, n, i);
            let l = lowest(lo, n, i);
            if h.is_nan() || l.is_nan() {
                f64::NAN
            } else if h > l {
                100.0 * (v[i] - l) / (h - l)
            } else {
                50.0
            }
        })
        .collect()
}

/// Trading day of a timestamp. CFD days roll at 22:00 UTC (17:00 New York): the Sunday evening
/// open belongs to Monday's session, and Friday ends at its 22:00 close. Splitting on calendar
/// days instead would turn the two Sunday hours into a "day" of their own.
pub const DAY_ROLL_SECS: i64 = 22 * 3600;
thread_local! {
    static WEEKEND_DAYS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// Crypto trades through the weekend: its Saturday and Sunday are days of their own.
pub fn set_weekend_days(on: bool) {
    WEEKEND_DAYS.with(|w| w.set(on));
}
/// The roll follows New York: 21:00 UTC while the US is on daylight time. A bar that starts
/// before the Sunday open's roll (a 4-hour bar, say) still belongs to Monday.
pub fn day_of(t: i64) -> i64 {
    let roll = if crate::data::us_daylight(t) { DAY_ROLL_SECS - 3600 } else { DAY_ROLL_SECS };
    let d = (t + 86400 - roll).div_euclid(86400);
    if WEEKEND_DAYS.with(|w| w.get()) {
        return d;
    }
    // day 0 was a Thursday
    match (d + 4).rem_euclid(7) {
        6 => d + 2,
        0 => d + 1,
        _ => d,
    }
}

fn weekend_days() -> bool {
    WEEKEND_DAYS.with(|w| w.get())
}

/// The chart as hourly bars: the premium indicators' rules are written for them. A finer chart is
/// joined into hours, a coarser one is taken bar by bar (`exact` is false then). The exchange's
/// break hour (17:00 New York) is left out, as the original leaves it out. `v` is the futures
/// volume (NaN where it is not known).
pub struct Hours {
    pub bars: Vec<Bar>,
    /// First and last chart bar of each hour.
    pub first: Vec<usize>,
    pub last: Vec<usize>,
    pub exact: bool,
}

pub const NOT_HOURLY: &str = "the rule is for 1-hour bars; on this timeframe it is applied to the chart's own bars";

impl Hours {
    pub fn of(ctx: &Ctx) -> Hours {
        let coarse = ctx.step_secs > 3600;
        let weekend = weekend_days();
        let mut h = Hours { bars: Vec::new(), first: Vec::new(), last: Vec::new(), exact: !coarse };
        for (i, b) in ctx.bars.iter().enumerate() {
            let fv = ctx.fut.get(i).copied().flatten().map(|f| f.v).unwrap_or(f64::NAN);
            if !coarse && !weekend && premindi::in_break(b.t) {
                continue;
            }
            let t = if coarse { b.t } else { b.t.div_euclid(3600) * 3600 };
            match h.bars.last_mut() {
                Some(x) if x.t == t => {
                    x.h = x.h.max(b.h);
                    x.l = x.l.min(b.l);
                    x.c = b.c;
                    if fv.is_finite() {
                        x.v = z(x.v) + fv;
                    }
                    if let Some(l) = h.last.last_mut() {
                        *l = i;
                    }
                }
                _ => {
                    h.bars.push(Bar { t, o: b.o, h: b.h, l: b.l, c: b.c, v: fv, delta: 0.0, delta_is_real: false });
                    h.first.push(i);
                    h.last.push(i);
                }
            }
        }
        h
    }
    /// The hours at the future's price level (each bar moved by the futures - CFD difference of
    /// its time), and that difference for each hour. The original keeps a level at the futures price it
    /// was made at and brings it to the chart with the day's difference, so its levels drift
    /// by a pip or so a day and step when the contract rolls; levels found on these bars and
    /// drawn with `day_steps` do the same.
    pub fn at_futures_level(&self, ctx: &Ctx) -> (Vec<Bar>, Vec<f64>) {
        let mut shift: Vec<f64> = (0..self.bars.len()).map(|k| ctx.basis.get(self.last[k]).cloned().unwrap_or(f64::NAN)).collect();
        // hours without a futures bar take the nearest known difference
        let mut known = f64::NAN;
        for x in shift.iter_mut() {
            if x.is_finite() {
                known = *x;
            } else {
                *x = known;
            }
        }
        let first = shift.iter().cloned().find(|x| x.is_finite()).unwrap_or(0.0);
        let bars = self.bars.iter().zip(shift.iter()).map(|(b, s)| {
            let s = if s.is_finite() { *s } else { first };
            Bar { o: b.o + s, h: b.h + s, l: b.l + s, c: b.c + s, ..*b }
        });
        let bars: Vec<Bar> = bars.collect();
        for x in shift.iter_mut() {
            if !x.is_finite() {
                *x = first;
            }
        }
        (bars, shift)
    }
    /// A futures-price level on the chart, day by day: one stretch per session it lives in,
    /// from hour `from` to hour `to` (or to the end), each at the level's price less that
    /// session's last difference. The original gets a price per day for every level and draws
    /// each day as its own stretch (see MECHANICS.md, "Levels step by day").
    pub fn day_steps(&self, sess: &[(i64, usize, usize, f64, f64)], shift: &[f64], price: f64, from: usize, to: Option<usize>) -> Vec<(usize, f64)> {
        let end = to.unwrap_or(usize::MAX);
        sess.iter().filter(|s| s.2 >= from && s.1 <= end).map(|s| (self.first[s.1.max(from)], price - shift[s.2.min(end)])).collect()
    }
    /// The chart bar of hour `k` that made its high (or its low).
    pub fn extreme(&self, bars: &[Bar], k: usize, high: bool) -> usize {
        let mut best = self.first[k];
        for i in self.first[k]..=self.last[k] {
            if if high { bars[i].h > bars[best].h } else { bars[i].l < bars[best].l } {
                best = i;
            }
        }
        best
    }
}

fn line(name: &str, color: Color32, values: Vec<f64>) -> Line {
    Line { name: name.into(), color, values, style: Style::Line, width: 1.5, colors: None, zoom_floor: None }
}

fn hist(name: &str, values: Vec<f64>, colors: Vec<Color32>) -> Line {
    Line { name: name.into(), color: buy_col(), values, style: Style::Histogram, width: 1.0, colors: Some(colors), zoom_floor: None }
}

pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    // plain premultiply (egui's own conversion goes through linear light and comes out far
    // brighter for small alphas on a dark background)
    let m = |v: u8| ((v as u32 * a as u32 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(m(c.r()), m(c.g()), m(c.b()), a)
}

/// The full colour a `with_alpha` colour was made from (egui's `to_opaque` divides in linear
/// light and comes out far darker).
pub fn without_alpha(c: Color32) -> Color32 {
    let a = c.a() as u32;
    if a == 0 {
        return c;
    }
    let u = |v: u8| ((v as u32 * 255 + a / 2) / a).min(255) as u8;
    Color32::from_rgb(u(c.r()), u(c.g()), u(c.b()))
}

/// Moving average of the chosen kind: 0 simple, 1 exponential, 2 weighted, 3 smoothed (Wilder).
pub fn ma(v: &[f64], n: usize, kind: usize) -> Vec<f64> {
    match kind {
        1 => ema(v, n),
        2 => wma(v, n),
        3 => rma(v, n),
        _ => sma(v, n),
    }
}

/// Key of the period a bar belongs to: 0 trading day, 1 week (from Monday), 2 calendar month.
pub fn period_key(t: i64, period: usize) -> i64 {
    let d = day_of(t);
    match period {
        1 => (d + 3).div_euclid(7),
        2 => {
            use chrono::Datelike;
            // the trading day's own date: the session that starts Sunday 22:00 is Monday's
            let date = chrono::DateTime::from_timestamp(d * 86400, 0).unwrap_or_default();
            date.year() as i64 * 12 + date.month0() as i64
        }
        _ => d,
    }
}

/// Summary of bars per period (see `period_key`): (key, first index, last index, open, high, low, close).
pub fn periods(bars: &[Bar], period: usize) -> Vec<(i64, usize, usize, f64, f64, f64, f64)> {
    let mut out: Vec<(i64, usize, usize, f64, f64, f64, f64)> = Vec::new();
    for (i, b) in bars.iter().enumerate() {
        let d = period_key(b.t, period);
        match out.last_mut() {
            Some(last) if last.0 == d => {
                last.2 = i;
                last.4 = last.4.max(b.h);
                last.5 = last.5.min(b.l);
                last.6 = b.c;
            }
            _ => out.push((d, i, i, b.o, b.h, b.l, b.c)),
        }
    }
    out
}

/// Daily summary of bars: (day, first index, last index, open, high, low, close).
pub fn days(bars: &[Bar]) -> Vec<(i64, usize, usize, f64, f64, f64, f64)> {
    let mut out: Vec<(i64, usize, usize, f64, f64, f64, f64)> = Vec::new();
    for (i, b) in bars.iter().enumerate() {
        let d = day_of(b.t);
        match out.last_mut() {
            Some(last) if last.0 == d => {
                last.2 = i;
                last.4 = last.4.max(b.h);
                last.5 = last.5.min(b.l);
                last.6 = b.c;
            }
            _ => out.push((d, i, i, b.o, b.h, b.l, b.c)),
        }
    }
    out
}

/// Average daily ATR over the previous `len` days for each day (None for the first 3 days).
/// A day's true range = max(high, previous close) - min(low, previous close).
fn daily_atr(ds: &[(i64, usize, usize, f64, f64, f64, f64)], len: usize) -> Vec<Option<f64>> {
    let mut ranges: Vec<f64> = Vec::new();
    let mut out = Vec::with_capacity(ds.len());
    let mut prev_close: Option<f64> = None;
    for d in ds {
        if ranges.len() >= 3 {
            let k = ranges.len().min(len);
            out.push(Some(ranges[ranges.len() - k..].iter().sum::<f64>() / k as f64));
        } else {
            out.push(None);
        }
        let (h, l) = match prev_close {
            Some(pc) => (d.4.max(pc), d.5.min(pc)),
            None => (d.4, d.5),
        };
        ranges.push(h - l);
        prev_close = Some(d.6);
    }
    out
}

// ---------------------------------------------------------------- compute

pub fn compute(id: &str, p: &[f64], color: Color32, ctx: &Ctx) -> Output {
    let b = ctx.bars;
    let n = b.len();
    let mut o = Output::default();
    if n == 0 {
        return o;
    }
    let pi = |k: usize| p.get(k).cloned().unwrap_or(14.0).max(1.0) as usize;
    let pf = |k: usize| p.get(k).cloned().unwrap_or(1.0);
    // `c` is the chosen source series (close unless the person picked another)
    let c: Vec<f64> = b.iter().map(|x| source_value(x, ctx.source)).collect();
    let hi: Vec<f64> = b.iter().map(|x| x.h).collect();
    let lo: Vec<f64> = b.iter().map(|x| x.l).collect();
    let hl2: Vec<f64> = b.iter().map(|x| (x.h + x.l) / 2.0).collect();
    let tp: Vec<f64> = b.iter().map(|x| (x.h + x.l + x.c) / 3.0).collect();
    match id {
        "sma" => o.lines.push(line(&format!("SMA {}", pi(0)), color, sma(&c, pi(0)))),
        "ema" => o.lines.push(line(&format!("EMA {}", pi(0)), color, ema(&c, pi(0)))),
        "wma" => o.lines.push(line(&format!("WMA {}", pi(0)), color, wma(&c, pi(0)))),
        "smma" => o.lines.push(line(&format!("SMMA {}", pi(0)), color, rma(&c, pi(0)))),
        "hma" => {
            let len = pi(0);
            let a = wma(&c, (len / 2).max(1));
            let bb = wma(&c, len);
            let raw: Vec<f64> = a.iter().zip(bb.iter()).map(|(x, y)| if y.is_nan() { f64::NAN } else { 2.0 * x - y }).collect();
            let h = wma(&raw, ((len as f64).sqrt() as usize).max(1));
            o.lines.push(line(&format!("HMA {}", len), color, h));
        }
        "dema" => {
            let e1 = ema(&c, pi(0));
            let e2 = ema(&e1, pi(0));
            o.lines.push(line(&format!("DEMA {}", pi(0)), color, e1.iter().zip(e2.iter()).map(|(a, b)| 2.0 * a - b).collect()));
        }
        "tema" => {
            let e1 = ema(&c, pi(0));
            let e2 = ema(&e1, pi(0));
            let e3 = ema(&e2, pi(0));
            o.lines.push(line(&format!("TEMA {}", pi(0)), color, (0..n).map(|i| 3.0 * e1[i] - 3.0 * e2[i] + e3[i]).collect()));
        }
        "kama" => {
            let len = pi(0);
            let fast = 2.0 / (pf(1) + 1.0);
            let slow = 2.0 / (pf(2) + 1.0);
            let mut out = vec![f64::NAN; n];
            if n > len {
                let mut k = c[len - 1];
                for i in len..n {
                    let change = (c[i] - c[i - len]).abs();
                    let vol: f64 = (i + 1 - len..=i).map(|j| (c[j] - c[j - 1]).abs()).sum();
                    let er = if vol > 0.0 { change / vol } else { 0.0 };
                    let sc = (er * (fast - slow) + slow).powi(2);
                    k += sc * (c[i] - k);
                    out[i] = k;
                }
            }
            o.lines.push(line(&format!("KAMA {}", len), color, out));
        }
        "linreg" => {
            let len = pi(0).max(2);
            let out = (0..n)
                .map(|i| {
                    if i + 1 < len {
                        return f64::NAN;
                    }
                    let (mut sx, mut sy, mut sxy, mut sxx) = (0.0, 0.0, 0.0, 0.0);
                    for k in 0..len {
                        let x = k as f64;
                        let y = c[i + 1 - len + k];
                        sx += x;
                        sy += y;
                        sxy += x * y;
                        sxx += x * x;
                    }
                    let l = len as f64;
                    let slope = (l * sxy - sx * sy) / (l * sxx - sx * sx);
                    let icpt = (sy - slope * sx) / l;
                    icpt + slope * (l - 1.0)
                })
                .collect();
            o.lines.push(line(&format!("LinReg {}", len), color, out));
        }
        "psar" => {
            let (step, mx) = (pf(0), pf(1));
            let mut out = vec![f64::NAN; n];
            let mut cols = vec![buy_col(); n];
            if n > 2 {
                let mut up = b[1].c >= b[0].c;
                let mut sar = if up { b[0].l } else { b[0].h };
                let mut ep = if up { b[1].h } else { b[1].l };
                let mut af = step;
                for i in 1..n {
                    sar += af * (ep - sar);
                    if up {
                        sar = sar.min(b[i - 1].l);
                        if i >= 2 {
                            sar = sar.min(b[i - 2].l);
                        }
                        if b[i].l < sar {
                            up = false;
                            sar = ep;
                            ep = b[i].l;
                            af = step;
                        } else if b[i].h > ep {
                            ep = b[i].h;
                            af = (af + step).min(mx);
                        }
                    } else {
                        sar = sar.max(b[i - 1].h);
                        if i >= 2 {
                            sar = sar.max(b[i - 2].h);
                        }
                        if b[i].h > sar {
                            up = true;
                            sar = ep;
                            ep = b[i].h;
                            af = step;
                        } else if b[i].l < ep {
                            ep = b[i].l;
                            af = (af + step).min(mx);
                        }
                    }
                    out[i] = sar;
                    cols[i] = if up { buy_col() } else { sell_col() };
                }
            }
            let mut l = line("SAR", color, out);
            l.style = Style::Dots;
            l.colors = Some(cols);
            o.lines.push(l);
        }
        "supertrend" => {
            let a = atr(b, pi(0));
            let f = pf(1);
            let mut out = vec![f64::NAN; n];
            let mut cols = vec![buy_col(); n];
            let mut fu = f64::NAN;
            let mut fl = f64::NAN;
            // as on TradingView: the line starts above the price until a close goes over it
            let mut dir_up = false;
            for i in 0..n {
                if a[i].is_nan() {
                    continue;
                }
                let bu = hl2[i] + f * a[i];
                let bl = hl2[i] - f * a[i];
                fu = if fu.is_nan() || bu < fu || (i > 0 && c[i - 1] > fu) { bu } else { fu };
                fl = if fl.is_nan() || bl > fl || (i > 0 && c[i - 1] < fl) { bl } else { fl };
                if dir_up && c[i] < fl {
                    dir_up = false;
                } else if !dir_up && c[i] > fu {
                    dir_up = true;
                }
                out[i] = if dir_up { fl } else { fu };
                cols[i] = if dir_up { buy_col() } else { sell_col() };
            }
            let mut l = line("Supertrend", color, out);
            l.colors = Some(cols);
            l.width = 2.0;
            o.lines.push(l);
        }
        "ichimoku" => {
            let (cv, bs, sb) = (pi(0), pi(1), pi(2));
            let mid = |len: usize| -> Vec<f64> {
                (0..n).map(|i| if i + 1 < len { f64::NAN } else { (highest(&hi, len, i) + lowest(&lo, len, i)) / 2.0 }).collect()
            };
            let tenkan = mid(cv);
            let kijun = mid(bs);
            let sbv = mid(sb);
            let mut span_a = vec![f64::NAN; n];
            let mut span_b = vec![f64::NAN; n];
            // the usual displacement is the base length less one (26 → 25 bars)
            let sh = bs.saturating_sub(1);
            for i in sh..n {
                span_a[i] = (tenkan[i - sh] + kijun[i - sh]) / 2.0;
                span_b[i] = sbv[i - sh];
            }
            let mut lag = vec![f64::NAN; n];
            for i in 0..n.saturating_sub(sh) {
                lag[i] = c[i + sh];
            }
            o.lines.push(line("Conversion", ser(3), tenkan));
            o.lines.push(line("Base", sell_col(), kijun));
            o.lines.push(line("Lagging", buy_col(), lag));
            o.lines.push(line("Lead A", with_alpha(buy_col(), 150), span_a));
            o.lines.push(line("Lead B", with_alpha(sell_col(), 150), span_b));
            o.fills.push((3, 4, with_alpha(buy_col(), 26)));
        }
        "zigzag" => {
            // reversal size: a percentage of price, or an absolute price move
            let by_price = pf(1) >= 0.5;
            let above = |lp: f64| if by_price { lp + pf(0) } else { lp * (1.0 + pf(0) / 100.0) };
            let below = |lp: f64| if by_price { lp - pf(0) } else { lp * (1.0 - pf(0) / 100.0) };
            // with "ignore wicks" the swings are measured on candle bodies
            let ignore_wicks = pf(2) >= 0.5;
            let zh = |i: usize| if ignore_wicks { b[i].o.max(b[i].c) } else { b[i].h };
            let zl = |i: usize| if ignore_wicks { b[i].o.min(b[i].c) } else { b[i].l };
            let mut out = vec![f64::NAN; n];
            let mut piv: Vec<(usize, f64)> = vec![(0, b[0].c)];
            let mut dir = 0i32;
            for i in 1..n {
                let (_, lp) = *piv.last().unwrap();
                match dir {
                    1 => {
                        if zh(i) >= lp {
                            *piv.last_mut().unwrap() = (i, zh(i));
                        } else if zl(i) < below(lp) {
                            piv.push((i, zl(i)));
                            dir = -1;
                        }
                    }
                    -1 => {
                        if zl(i) <= lp {
                            *piv.last_mut().unwrap() = (i, zl(i));
                        } else if zh(i) > above(lp) {
                            piv.push((i, zh(i)));
                            dir = 1;
                        }
                    }
                    _ => {
                        if zh(i) > above(lp) {
                            piv.push((i, zh(i)));
                            dir = 1;
                        } else if zl(i) < below(lp) {
                            piv.push((i, zl(i)));
                            dir = -1;
                        }
                    }
                }
            }
            for w in piv.windows(2) {
                let (i0, p0) = w[0];
                let (i1, p1) = w[1];
                for (i, v) in out.iter_mut().enumerate().take(i1 + 1).skip(i0) {
                    let t = if i1 > i0 { (i - i0) as f64 / (i1 - i0) as f64 } else { 0.0 };
                    *v = p0 + (p1 - p0) * t;
                }
            }
            let mut l = line("ZigZag", color, out);
            l.width = 2.0;
            o.lines.push(l);
        }
        "pivots" => {
            // Levels from the previous period's high, low and close. Formulas:
            //   classic   P=(H+L+C)/3  R1=2P-L  S1=2P-H  R2=P+(H-L)  S2=P-(H-L)  R3=H+2(P-L)  S3=L-2(H-P)
            //   fibonacci P as classic; R / S = P ± 0.382, 0.618, 1.000 of the range
            //   camarilla P as classic; R / S = C ± range × 1.1/12, 1.1/6, 1.1/4
            //   woodie    P=(H+L+2C)/4, then as classic
            let formula = pf(0).round() as usize;
            let ds = periods(b, (pf(1).round() as usize).min(2));
            let mut v: Vec<Vec<f64>> = vec![vec![f64::NAN; n]; 7];
            for w in ds.windows(2) {
                let (_, _, _, _, h, l, cl) = w[0];
                let r = h - l;
                let pv = if formula == 3 { (h + l + 2.0 * cl) / 4.0 } else { (h + l + cl) / 3.0 };
                // P, R1, S1, R2, S2, R3, S3
                let lv = match formula {
                    1 => [pv, pv + 0.382 * r, pv - 0.382 * r, pv + 0.618 * r, pv - 0.618 * r, pv + r, pv - r],
                    2 => [pv, cl + r * 1.1 / 12.0, cl - r * 1.1 / 12.0, cl + r * 1.1 / 6.0, cl - r * 1.1 / 6.0, cl + r * 1.1 / 4.0, cl - r * 1.1 / 4.0],
                    _ => [pv, 2.0 * pv - l, 2.0 * pv - h, pv + r, pv - r, h + 2.0 * (pv - l), l - 2.0 * (h - pv)],
                };
                for i in w[1].1..=w[1].2 {
                    for k in 0..7 {
                        v[k][i] = lv[k];
                    }
                }
            }
            for (k, vals) in v.into_iter().enumerate() {
                let (name, col) = [("P", color), ("R1", sell_col()), ("S1", buy_col()), ("R2", sell_col()), ("S2", buy_col()), ("R3", sell_col()), ("S3", buy_col())][k];
                let mut l = line(name, if k >= 5 { with_alpha(col, 150) } else { col }, vals);
                l.style = Style::Step;
                l.width = 1.0;
                o.lines.push(l);
            }
        }
        "bb" | "keltner" | "donchian" | "envelope" => {
            let len = pi(0);
            let (mid, up, dn): (Vec<f64>, Vec<f64>, Vec<f64>) = match id {
                "bb" => {
                    let m = ma(&c, len, p.get(2).cloned().unwrap_or(0.0).round() as usize);
                    let s = stdev(&c, len);
                    let k = pf(1);
                    (m.clone(), (0..n).map(|i| m[i] + k * s[i]).collect(), (0..n).map(|i| m[i] - k * s[i]).collect())
                }
                "keltner" => {
                    let m = ema(&c, len);
                    let a = atr(b, len);
                    let k = pf(1);
                    (m.clone(), (0..n).map(|i| m[i] + k * a[i]).collect(), (0..n).map(|i| m[i] - k * a[i]).collect())
                }
                "donchian" => {
                    let up: Vec<f64> = (0..n).map(|i| if i + 1 < len { f64::NAN } else { highest(&hi, len, i) }).collect();
                    let dn: Vec<f64> = (0..n).map(|i| if i + 1 < len { f64::NAN } else { lowest(&lo, len, i) }).collect();
                    ((0..n).map(|i| (up[i] + dn[i]) / 2.0).collect(), up, dn)
                }
                _ => {
                    let m = sma(&c, len);
                    if pf(2) >= 0.5 {
                        let w = pf(1);
                        (m.clone(), m.iter().map(|x| x + w).collect(), m.iter().map(|x| x - w).collect())
                    } else {
                        let k = pf(1) / 100.0;
                        (m.clone(), m.iter().map(|x| x * (1.0 + k)).collect(), m.iter().map(|x| x * (1.0 - k)).collect())
                    }
                }
            };
            o.lines.push(line("Basis", gold(), mid));
            o.lines.push(line("Upper", color, up));
            o.lines.push(line("Lower", color, dn));
            o.fills.push((1, 2, with_alpha(color, 22)));
        }
        "rsi" => {
            let r = rsi_of(&c, pi(0));
            let ma_len = pf(3);
            let ma = (ma_len >= 1.0).then(|| sma(&r, ma_len as usize));
            o.lines.push(line(&format!("RSI {}", pi(0)), ser(2), r));
            if let Some(ma) = ma {
                o.lines.push(line("MA", gold(), ma));
            }
            o.guides = vec![pf(2), 50.0, pf(1)];
        }
        "macd" => {
            let kind = p.get(3).cloned().unwrap_or(1.0).round() as usize;
            let f = ma(&c, pi(0), kind);
            let s = ma(&c, pi(1), kind);
            let m: Vec<f64> = (0..n).map(|i| f[i] - s[i]).collect();
            let sig = ma(&m, pi(2), p.get(4).cloned().unwrap_or(1.0).round() as usize);
            let h: Vec<f64> = (0..n).map(|i| m[i] - sig[i]).collect();
            let cols = (0..n)
                .map(|i| {
                    let rising = i > 0 && h[i] > h[i - 1];
                    match (h[i] >= 0.0, rising) {
                        (true, true) => buy_col(),
                        (true, false) => with_alpha(buy_col(), 110),
                        (false, true) => with_alpha(sell_col(), 110),
                        (false, false) => sell_col(),
                    }
                })
                .collect();
            o.lines.push(hist("Histogram", h, cols));
            o.lines.push(line("MACD", ser(3), m));
            o.lines.push(line("Signal", gold(), sig));
            o.guides = vec![0.0];
        }
        "stoch" => {
            let k = sma(&stoch_of(&c, &hi, &lo, pi(0)), pi(2));
            let d = sma(&k, pi(1));
            o.lines.push(line("%K", ser(3), k));
            o.lines.push(line("%D", gold(), d));
            o.guides = vec![pf(4), pf(3)];
        }
        "stochrsi" => {
            let r = rsi_of(&c, pi(0));
            let st = stoch_of(&r, &r, &r, pi(1));
            let k = sma(&st, pi(2));
            let d = sma(&k, pi(3));
            o.lines.push(line("K", ser(3), k));
            o.lines.push(line("D", gold(), d));
            o.guides = vec![pf(5), pf(4)];
        }
        "cci" => {
            let len = pi(0);
            let m = sma(&tp, len);
            let out = (0..n)
                .map(|i| {
                    if m[i].is_nan() {
                        return f64::NAN;
                    }
                    let md: f64 = tp[i + 1 - len..=i].iter().map(|x| (x - m[i]).abs()).sum::<f64>() / len as f64;
                    if md > 0.0 {
                        (tp[i] - m[i]) / (0.015 * md)
                    } else {
                        0.0
                    }
                })
                .collect();
            o.lines.push(line("CCI", color, out));
            o.guides = vec![pf(2), 0.0, pf(1)];
        }
        "willr" => {
            let s = stoch_of(&c, &hi, &lo, pi(0));
            o.lines.push(line("%R", color, s.iter().map(|x| x - 100.0).collect()));
            o.guides = vec![pf(2), pf(1)];
        }
        "roc" => {
            let len = pi(0);
            o.lines.push(line("ROC", color, (0..n).map(|i| if i < len { f64::NAN } else { 100.0 * (c[i] / c[i - len] - 1.0) }).collect()));
            o.guides = vec![0.0];
        }
        "mom" => {
            let len = pi(0);
            o.lines.push(line("Mom", color, (0..n).map(|i| if i < len { f64::NAN } else { c[i] - c[i - len] }).collect()));
            o.guides = vec![0.0];
        }
        "adx" => {
            let len = pi(0);
            let mut pdm = vec![0.0; n];
            let mut ndm = vec![0.0; n];
            for i in 1..n {
                let up = b[i].h - b[i - 1].h;
                let dn = b[i - 1].l - b[i].l;
                pdm[i] = if up > dn && up > 0.0 { up } else { 0.0 };
                ndm[i] = if dn > up && dn > 0.0 { dn } else { 0.0 };
            }
            let tr = rma(&true_range(b), len);
            let p = rma(&pdm, len);
            let m = rma(&ndm, len);
            let pdi: Vec<f64> = (0..n).map(|i| 100.0 * p[i] / tr[i]).collect();
            let ndi: Vec<f64> = (0..n).map(|i| 100.0 * m[i] / tr[i]).collect();
            let dx: Vec<f64> = (0..n).map(|i| 100.0 * (pdi[i] - ndi[i]).abs() / (pdi[i] + ndi[i]).max(1e-9)).collect();
            o.lines.push(line("ADX", sell_col(), rma(&dx, len)));
            o.lines.push(line("+DI", buy_col(), pdi));
            o.lines.push(line("-DI", sell_col(), ndi));
            o.guides = vec![25.0];
        }
        "aroon" => {
            let len = pi(0);
            let mut up = vec![f64::NAN; n];
            let mut dn = vec![f64::NAN; n];
            for i in len..n {
                let (mut hi_i, mut lo_i) = (i - len, i - len);
                for j in i - len..=i {
                    if b[j].h >= b[hi_i].h {
                        hi_i = j;
                    }
                    if b[j].l <= b[lo_i].l {
                        lo_i = j;
                    }
                }
                up[i] = 100.0 * (len - (i - hi_i)) as f64 / len as f64;
                dn[i] = 100.0 * (len - (i - lo_i)) as f64 / len as f64;
            }
            o.lines.push(line("Up", gold(), up));
            o.lines.push(line("Down", ser(3), dn));
        }
        "atr" => o.lines.push(line(&format!("ATR {}", pi(0)), sell_col(), ma(&true_range(b), pi(0), p.get(1).cloned().unwrap_or(3.0).round() as usize))),
        "stdev" => o.lines.push(line("StdDev", color, stdev(&c, pi(0)))),
        "trix" => {
            let e = ema(&ema(&ema(&c, pi(0)), pi(0)), pi(0));
            o.lines.push(line("TRIX", color, (0..n).map(|i| if i == 0 { f64::NAN } else { 10000.0 * (e[i] / e[i - 1] - 1.0) }).collect()));
            o.guides = vec![0.0];
        }
        "ao" => {
            let f = sma(&hl2, 5);
            let s = sma(&hl2, 34);
            let v: Vec<f64> = (0..n).map(|i| f[i] - s[i]).collect();
            let cols = (0..n).map(|i| if i > 0 && v[i] >= v[i - 1] { buy_col() } else { sell_col() }).collect();
            o.lines.push(hist("AO", v, cols));
            o.guides = vec![0.0];
        }
        "uo" => {
            let mut bp = vec![0.0; n];
            let mut trv = vec![0.0; n];
            for i in 1..n {
                let ml = b[i].l.min(b[i - 1].c);
                bp[i] = b[i].c - ml;
                trv[i] = b[i].h.max(b[i - 1].c) - ml;
            }
            let avg = |len: usize| -> Vec<f64> {
                let a = sma(&bp, len);
                let t = sma(&trv, len);
                (0..n).map(|i| a[i] / t[i].max(1e-12)).collect()
            };
            let (a1, a2, a3) = (avg(pi(0)), avg(pi(1)), avg(pi(2)));
            o.lines.push(line("UO", color, (0..n).map(|i| 100.0 * (4.0 * a1[i] + 2.0 * a2[i] + a3[i]) / 7.0).collect()));
            o.guides = vec![30.0, 70.0];
        }
        "dpo" => {
            let len = pi(0);
            let m = sma(&c, len);
            let sh = len / 2 + 1;
            o.lines.push(line("DPO", color, (0..n).map(|i| if i < sh { f64::NAN } else { c[i] - m[i - sh] }).collect()));
            o.guides = vec![0.0];
        }
        // ------------------------------------------------ volume from the futures feed
        "volume" => {
            let total = ctx.fvol();
            let d = ctx.fdelta();
            // 0 all volume, 1 buy-aggressor volume, 2 sell-aggressor volume
            let v: Vec<f64> = match pf(2).round() as usize {
                1 => (0..n).map(|i| (total[i] + d[i]) / 2.0).collect(),
                2 => (0..n).map(|i| (total[i] - d[i]) / 2.0).collect(),
                _ => total,
            };
            let by_delta = pf(1) >= 0.5;
            let filter = pf(3);
            let cols = (0..n)
                .map(|i| {
                    if filter > 0.0 && v[i] >= filter {
                        return gold();
                    }
                    let up = if by_delta { d[i] >= 0.0 } else { b[i].c >= b[i].o };
                    with_alpha(if up { buy_col() } else { sell_col() }, 140)
                })
                .collect();
            let avg = sma_gaps(&v, pi(0));
            let hp = pf(4);
            let vz: Vec<f64> = v.iter().map(|x| z(*x)).collect();
            let highest_line = (hp >= 1.0).then(|| (0..n).map(|i| highest(&vz, hp as usize, i)).collect::<Vec<f64>>());
            o.lines.push(hist("Volume", v, cols));
            o.lines.push(line("MA", ser(3), avg));
            if let Some(hl) = highest_line {
                let mut l = line("Highest", gold(), hl);
                l.style = Style::Step;
                o.lines.push(l);
            }
            for level in [pf(5), pf(6)] {
                if level > 0.0 {
                    o.guides.push(level);
                }
            }
        }
        "vwap" => {
            let v = ctx.fvol();
            let ks = [pf(0), pf(1), pf(2)];
            // 0 day, 1 week, 2 month, 3 the whole loaded history
            let period = pf(3).round() as usize;
            let price: &[f64] = if pf(4) >= 0.5 { &c } else { &tp };
            // weight: all volume, or only the buy / sell aggressor part; TWAP weighs every bar the same
            let twap = pf(6) >= 0.5;
            let fd = ctx.fdelta();
            let v: Vec<f64> = match (twap, pf(7).round() as usize) {
                (true, _) => vec![1.0; n],
                (_, 1) => (0..n).map(|i| (v[i] + fd[i]) / 2.0).collect(),
                (_, 2) => (0..n).map(|i| (v[i] - fd[i]) / 2.0).collect(),
                _ => v,
            };
            let key = |t: i64| match period {
                4 => t.div_euclid(3600),
                5 => t.div_euclid(14400),
                p => period_key(t, p.min(2)),
            };
            let mut out = vec![f64::NAN; n];
            let mut bands: Vec<(Vec<f64>, Vec<f64>)> = ks.iter().map(|_| (vec![f64::NAN; n], vec![f64::NAN; n])).collect();
            let mut prev_level = vec![f64::NAN; n];
            let (mut pv, mut vv, mut pv2) = (0.0, 0.0, 0.0);
            let mut last_vwap = f64::NAN;
            let mut carried = f64::NAN;
            for i in 0..n {
                // a new period starts the average again; its first bar is left empty so the line
                // and the shaded band break there instead of drawing a jump
                let reset = i == 0 || (period != 3 && key(b[i].t) != key(b[i - 1].t));
                if reset {
                    carried = last_vwap;
                    pv = 0.0;
                    vv = 0.0;
                    pv2 = 0.0;
                }
                let w = z(v[i]);
                pv += price[i] * w;
                pv2 += price[i] * price[i] * w;
                vv += w;
                if vv > 0.0 {
                    let m = pv / vv;
                    last_vwap = m;
                    let alone = reset && (i + 1 == n || key(b[i + 1].t) != key(b[i].t));
                    if !reset || period == 3 || alone {
                        let sd = (pv2 / vv - m * m).max(0.0).sqrt();
                        out[i] = m;
                        for (k, band) in bands.iter_mut().enumerate() {
                            if ks[k] > 0.0 {
                                band.0[i] = m + ks[k] * sd;
                                band.1[i] = m - ks[k] * sd;
                            }
                        }
                    }
                }
                prev_level[i] = carried;
            }
            let mut l = line(if twap { "TWAP" } else { "VWAP" }, ser(3), out);
            l.width = 2.0;
            o.lines.push(l);
            for (k, (up, dn)) in bands.into_iter().enumerate() {
                if ks[k] <= 0.0 {
                    continue;
                }
                let a = [200u8, 140, 100][k];
                let first = o.lines.len();
                o.lines.push(line(&format!("Upper {}", k + 1), with_alpha(buy_col(), a), up));
                o.lines.push(line(&format!("Lower {}", k + 1), with_alpha(buy_col(), a), dn));
                if k == 0 {
                    o.fills.push((first, first + 1, with_alpha(ser(3), 22)));
                }
            }
            if pf(5) >= 0.5 {
                let mut l = line("Previous VWAP", gold(), prev_level);
                l.style = Style::Step;
                o.lines.push(l);
            }
        }
        "vwma" => {
            let v: Vec<f64> = ctx.fvol().iter().map(|x| z(*x)).collect();
            let pvv: Vec<f64> = (0..n).map(|i| c[i] * v[i]).collect();
            let a = sma(&pvv, pi(0));
            let bb = sma(&v, pi(0));
            o.lines.push(line("VWMA", color, (0..n).map(|i| if bb[i] > 0.0 { a[i] / bb[i] } else { f64::NAN }).collect()));
        }
        "obv" => {
            let v = ctx.fvol();
            let mut acc = 0.0;
            let out = (0..n)
                .map(|i| {
                    if i > 0 {
                        if c[i] > c[i - 1] {
                            acc += z(v[i]);
                        } else if c[i] < c[i - 1] {
                            acc -= z(v[i]);
                        }
                    }
                    acc
                })
                .collect();
            o.lines.push(line("OBV", color, out));
        }
        "mfi" => {
            let len = pi(0);
            let v = ctx.fvol();
            let mut pos = vec![0.0; n];
            let mut neg = vec![0.0; n];
            for i in 1..n {
                let mf = tp[i] * z(v[i]);
                if tp[i] > tp[i - 1] {
                    pos[i] = mf;
                } else if tp[i] < tp[i - 1] {
                    neg[i] = mf;
                }
            }
            let ps = sma(&pos, len);
            let ns = sma(&neg, len);
            // no money flow at all (no volume): nothing to show, not an "oversold" zero
            o.lines.push(line("MFI", ser(2), (0..n).map(|i| if ps[i] + ns[i] > 0.0 { 100.0 - 100.0 / (1.0 + ps[i] / ns[i].max(1e-12)) } else { f64::NAN }).collect()));
            o.guides = vec![pf(2), pf(1)];
        }
        "cmf" | "adl" => {
            let v = ctx.fvol();
            let mfv: Vec<f64> = (0..n)
                .map(|i| {
                    let r = b[i].h - b[i].l;
                    let m = if r > 0.0 { ((c[i] - b[i].l) - (b[i].h - c[i])) / r } else { 0.0 };
                    m * z(v[i])
                })
                .collect();
            if id == "cmf" {
                let len = pi(0);
                let a = sma(&mfv, len);
                let vv = sma(&v.iter().map(|x| z(*x)).collect::<Vec<_>>(), len);
                o.lines.push(line("CMF", color, (0..n).map(|i| if vv[i] > 0.0 { a[i] / vv[i] } else { f64::NAN }).collect()));
                o.guides = vec![0.0];
            } else {
                let mut acc = 0.0;
                o.lines.push(line(
                    "A/D",
                    color,
                    mfv.iter()
                        .map(|x| {
                            acc += x;
                            acc
                        })
                        .collect(),
                ));
            }
        }
        "vprofile" => {
            // Real volume at price of the last N sessions, on the CFD price scale.
            let ds = days(b);
            let first = ds.iter().rev().nth(pi(0).saturating_sub(1)).or(ds.first()).map(|d| d.1).unwrap_or(0);
            match ctx.merged(first, n - 1).and_then(|(lo_p, step, tot, buy)| value_area(&tot, pf(1) / 100.0).map(|va| (lo_p, step, tot, buy, va))) {
                Some((lo_p, step, tot, buy, (poc, va_lo, va_hi))) => {
                    let mut prof = Profile { mode: pf(2).round().clamp(0.0, 2.0) as u8, width_pct: p.get(3).cloned().unwrap_or(20.0).clamp(3.0, 60.0) as f32, ..Default::default() };
                    for r in 0..tot.len() {
                        prof.rows.push((lo_p + step * r as f64, lo_p + step * (r + 1) as f64, tot[r] as f64, buy[r] as f64));
                    }
                    prof.poc = lo_p + step * (poc as f64 + 0.5);
                    prof.vah = lo_p + step * (va_hi as f64 + 1.0);
                    prof.val = lo_p + step * va_lo as f64;
                    o.levels.push(Level { price: prof.poc, color: gold(), label: "VPOC".into(), dashed: false, width: 1.5, from_idx: Some(first), to_idx: None, band_min: 0.0, steps: Vec::new() });
                    o.levels.push(Level { price: prof.vah, color: muted(), label: "VAH".into(), dashed: true, width: 1.0, from_idx: Some(first), to_idx: None, band_min: 0.0, steps: Vec::new() });
                    o.levels.push(Level { price: prof.val, color: muted(), label: "VAL".into(), dashed: true, width: 1.0, from_idx: Some(first), to_idx: None, band_min: 0.0, steps: Vec::new() });
                    o.profile = Some(prof);
                }
                None => o.note = Some("needs futures volume".into()),
            }
        }
        "sessionvp" => {
            // One profile per day, week or month.
            for d in periods(b, (pf(1).round() as usize).min(2)) {
                let Some((lo_p, step, tot, buy)) = ctx.merged(d.1, d.2) else { continue };
                let Some((poc, va_lo, va_hi)) = value_area(&tot, pf(0) / 100.0) else { continue };
                o.day_profiles.push(DayProfile { from_idx: d.1, to_idx: d.2, lo: lo_p, step, total: tot, buy, poc, va_lo, va_hi, tpo: false, mode: pf(2).round().clamp(0.0, 2.0) as u8, width_pct: p.get(3).cloned().unwrap_or(32.0).clamp(5.0, 100.0) as f32 });
            }
            if o.day_profiles.is_empty() {
                o.note = Some("needs futures volume".into());
            }
        }
        "nakedpoc" => {
            // The busiest price of every finished day (week, month) that no later bar has
            // traded at again: a line from the end of that period to the right edge.
            let ps = periods(b, (pf(0).round() as usize).min(2));
            let done = ps.len().saturating_sub(1);
            let keep = pf(1).clamp(1.0, 200.0) as usize;
            for d in ps.iter().take(done).skip(done.saturating_sub(keep)) {
                let Some((lo_p, step, tot, _)) = ctx.merged(d.1, d.2) else { continue };
                let Some((poc, _, _)) = value_area(&tot, 0.7) else { continue };
                let price = lo_p + (poc as f64 + 0.5) * step;
                if (d.2 + 1..n).all(|i| b[i].h < price || b[i].l > price) {
                    o.levels.push(Level { price, color, label: format!("nPOC {}", crate::fmt::date(b[d.1].t, "%d %b")), dashed: true, width: 1.0, from_idx: Some(d.2), to_idx: None, band_min: 0.0, steps: Vec::new() });
                }
            }
            if ctx.clusters.is_empty() {
                o.note = Some("needs futures volume".into());
            }
        }
        "tpo" => {
            // One mark per period for every price row the period traded through.
            if ctx.step_secs >= 86400 {
                o.note = Some("use an intraday timeframe".into());
            } else {
                let period = (pf(0).max(1.0) as i64 * 60).max(ctx.step_secs);
                let step = ctx.clusters.iter().flatten().next().map(|c| c.step).unwrap_or_else(|| crate::data::cluster_step(b, 0.0, 12.0));
                for d in days(b) {
                    let lo_p = (lo[d.1..=d.2].iter().cloned().fold(f64::MAX, f64::min) / step).floor() * step;
                    let hi_p = hi[d.1..=d.2].iter().cloned().fold(f64::MIN, f64::max);
                    let rows = ((((hi_p - lo_p) / step).floor() as usize) + 1).min(20000);
                    let mut tot = vec![0f32; rows];
                    let mut i = d.1;
                    while i <= d.2 {
                        // brackets are counted from the session's first bar
                        let t0 = b[d.1].t;
                        let bucket = (b[i].t - t0).div_euclid(period);
                        let (mut pl, mut ph) = (f64::MAX, f64::MIN);
                        while i <= d.2 && (b[i].t - t0).div_euclid(period) == bucket {
                            pl = pl.min(b[i].l);
                            ph = ph.max(b[i].h);
                            i += 1;
                        }
                        let r0 = (((pl - lo_p) / step).floor().max(0.0) as usize).min(rows - 1);
                        let r1 = (((ph - lo_p) / step).floor().max(0.0) as usize).min(rows - 1);
                        for r in r0..=r1 {
                            tot[r] += 1.0;
                        }
                    }
                    let Some((poc, va_lo, va_hi)) = value_area(&tot, pf(1) / 100.0) else { continue };
                    o.day_profiles.push(DayProfile { from_idx: d.1, to_idx: d.2, lo: lo_p, step, total: tot, buy: Vec::new(), poc, va_lo, va_hi, tpo: true, mode: 1, width_pct: 90.0 });
                }
            }
        }
        // ------------------------------------------------ order flow
        "delta" => {
            let d = ctx.fdelta();
            // a bar of the wrong direction, or a delta of the wrong sign, is zeroed (as ATAS does)
            let (dir, sign) = (pf(3).round() as usize, pf(4).round() as usize);
            let d: Vec<f64> = (0..n)
                .map(|i| {
                    let bull = b[i].c >= b[i].o;
                    if (dir == 1 && !bull) || (dir == 2 && bull) || (sign == 1 && d[i] < 0.0) || (sign == 2 && d[i] > 0.0) {
                        0.0
                    } else {
                        d[i]
                    }
                })
                .collect();
            let minimised = pf(0) >= 0.5;
            let divergence = pf(1) >= 0.5;
            let filter = pf(2).abs();
            let cols: Vec<Color32> = (0..n)
                .map(|i| {
                    let base = if d[i] >= 0.0 { buy_col() } else { sell_col() };
                    // price and delta disagree: an up bar on net selling, or the reverse
                    if divergence && d[i].is_finite() && ((b[i].c > b[i].o && d[i] < 0.0) || (b[i].c < b[i].o && d[i] > 0.0)) {
                        gold()
                    } else if filter > 0.0 && d[i].abs() < filter {
                        with_alpha(base, 70)
                    } else {
                        base
                    }
                })
                .collect();
            let vals = if minimised { d.iter().map(|x| x.abs()).collect() } else { d };
            o.lines.push(hist("Delta", vals, cols));
            o.guides = vec![0.0];
        }
        "cvd" => {
            let d = ctx.fdelta();
            // 0 never, 1 each trading day, 2 each week
            let reset = pf(0).round() as usize;
            let mut acc = 0.0;
            let out: Vec<f64> = (0..n)
                .map(|i| {
                    if reset > 0 && i > 0 && period_key(b[i].t, reset - 1) != period_key(b[i - 1].t, reset - 1) {
                        acc = 0.0;
                    }
                    acc += z(d[i]);
                    acc
                })
                .collect();
            let cols: Vec<Color32> = (0..n).map(|i| if i > 0 && out[i] >= out[i - 1] { buy_col() } else { sell_col() }).collect();
            if pf(1) >= 0.5 {
                o.lines.push(hist("CVD", out, cols));
            } else {
                let mut l = line("CVD", color, out);
                l.colors = Some(cols);
                l.width = 2.0;
                o.lines.push(l);
            }
            o.guides = vec![0.0];
        }
        "deltachange" => {
            let d = ctx.fdelta();
            let v: Vec<f64> = (0..n).map(|i| if i == 0 { f64::NAN } else { d[i] - d[i - 1] }).collect();
            let cols = v.iter().map(|x| if *x >= 0.0 { buy_col() } else { sell_col() }).collect();
            o.lines.push(hist("Delta change", v, cols));
            o.guides = vec![0.0];
        }
        "bigtrades" => {
            // Large prints placed on the CFD price scale. The threshold is either a percentile of
            // all trade sizes or a fixed minimum size; an upper limit and a side filter are optional.
            if ctx.trades.is_empty() {
                o.note = Some("needs the futures tape (Rithmic, Binance for bitcoin, or Demo)".into());
            } else {
                let min = if pf(1) >= 0.5 {
                    pf(2).max(1.0)
                } else {
                    let mut sizes: Vec<f64> = ctx.trades.iter().map(|t| t.size).collect();
                    sizes.sort_by(|a, b| a.total_cmp(b));
                    let q = (pf(0).clamp(0.0, 99.99) / 100.0 * (sizes.len() - 1) as f64).round() as usize;
                    sizes[q].max(1.0)
                };
                let max = if pf(3) > 0.0 { pf(3) } else { f64::MAX };
                let side = pf(4).round() as usize;
                for t in ctx.trades.iter().filter(|t| t.size >= min && t.size <= max) {
                    let buy = t.buy != ctx.map.inverse;
                    if (side == 1 && !buy) || (side == 2 && buy) {
                        continue;
                    }
                    // the bar that was open at the trade; bars need not be of equal length
                    let j = b.partition_point(|x| x.t <= t.t);
                    if j == 0 {
                        continue;
                    }
                    let j = j - 1;
                    let basis = ctx.basis.get(j).cloned().filter(|x| x.is_finite()).unwrap_or(0.0);
                    o.bubbles.push(Bubble { idx: j, price: ctx.map.conv(t.price) - basis, size: t.size / min, buy });
                }
                if o.bubbles.len() > 4000 {
                    let cut = o.bubbles.len() - 4000;
                    o.bubbles.drain(..cut);
                }
            }
        }
        "clusterstat" => {
            // Each row can be switched on or off; the order follows ATAS's Cluster Statistic.
            let v = ctx.fvol();
            let d = ctx.fdelta();
            let on = |k: usize| p.get(k).cloned().unwrap_or(if k < 5 { 1.0 } else { 0.0 }) >= 0.5;
            let new_day = |i: usize| i > 0 && day_of(b[i].t) != day_of(b[i - 1].t);
            let (mut sd, mut sv) = (0.0, 0.0);
            let mut ses_delta = vec![0.0; n];
            let mut ses_vol = vec![0.0; n];
            for i in 0..n {
                if new_day(i) {
                    sd = 0.0;
                    sv = 0.0;
                }
                sd += z(d[i]);
                sv += z(v[i]);
                ses_delta[i] = sd;
                ses_vol[i] = sv;
            }
            let mut row = |show: bool, name: &'static str, values: Vec<f64>, kind: RowKind, percent: bool| {
                if show {
                    o.table.push(TableRow { name, values, kind, percent });
                }
            };
            row(on(5), "Buy volume", (0..n).map(|i| (v[i] + d[i]) / 2.0).collect(), RowKind::Amount, false);
            row(on(6), "Sell volume", (0..n).map(|i| (v[i] - d[i]) / 2.0).collect(), RowKind::Amount, false);
            row(on(1), "Delta", d.clone(), RowKind::Signed, false);
            row(on(2), "Delta %", (0..n).map(|i| if v[i] > 0.0 { 100.0 * d[i] / v[i] } else { f64::NAN }).collect(), RowKind::Signed, true);
            row(on(4), "Session delta", ses_delta.clone(), RowKind::Signed, false);
            row(on(7), "Session delta %", (0..n).map(|i| if ses_vol[i] > 0.0 { 100.0 * ses_delta[i] / ses_vol[i] } else { f64::NAN }).collect(), RowKind::Signed, true);
            row(on(3), "Delta chg", (0..n).map(|i| if i == 0 { f64::NAN } else { d[i] - d[i - 1] }).collect(), RowKind::Signed, false);
            row(on(0), "Volume", v.clone(), RowKind::Amount, false);
            row(on(9), "Volume / sec", v.iter().map(|x| x / ctx.step_secs.max(1) as f64).collect(), RowKind::Amount, false);
            row(on(8), "Session volume", ses_vol, RowKind::Amount, false);
            row(on(10), "Height", b.iter().map(|x| x.h - x.l).collect(), RowKind::Amount, false);
            if o.table.is_empty() {
                o.note = Some("every row is switched off (settings)".into());
            }
        }
        "stackedimb" => {
            // Diagonal imbalance: buyers at a row against sellers one row lower (and the reverse).
            // `levels` or more adjacent rows form a zone that runs until price trades back into it.
            let (ratio, need, minv) = (pf(0).max(1.0) as f32, pi(1).max(2), pf(2) as f32);
            let mut any = false;
            for i in 0..n {
                let Some(c) = ctx.clusters.get(i).and_then(|c| c.as_ref()) else { continue };
                any = true;
                let rows = c.bid.len();
                for buy_side in [true, false] {
                    // a zero on the other side counts as an imbalance unless "ignore zero rows" is on
                    let ignore_zero = pf(4) >= 0.5;
                    let hit = |k: usize| -> bool {
                        if buy_side {
                            k >= 1 && c.ask[k] >= minv && c.ask[k] >= ratio * c.bid[k - 1].max(0.5) && (!ignore_zero || c.bid[k - 1] > 0.0)
                        } else {
                            k + 1 < rows && c.bid[k] >= minv && c.bid[k] >= ratio * c.ask[k + 1].max(0.5) && (!ignore_zero || c.ask[k + 1] > 0.0)
                        }
                    };
                    let mut k = 0;
                    while k < rows {
                        if !hit(k) {
                            k += 1;
                            continue;
                        }
                        let s0 = k;
                        while k < rows && hit(k) {
                            k += 1;
                        }
                        if k - s0 < need {
                            continue;
                        }
                        let mid = c.lo + c.step * (s0 + k) as f64 / 2.0;
                        let end = if pf(3) >= 0.5 { (i + 1..n).find(|j| b[*j].l <= mid && b[*j].h >= mid) } else { Some((i + p.get(5).cloned().unwrap_or(10.0).max(1.0) as usize).min(n - 1)) };
                        o.levels.push(Level {
                            price: mid,
                            color: if buy_side { buy_col() } else { sell_col() },
                            label: format!("{} x{}", if buy_side { "Buy imb" } else { "Sell imb" }, k - s0),
                            dashed: false,
                            width: 2.0,
                            from_idx: Some(i),
                            to_idx: Some(end.unwrap_or(n - 1)),
                            band_min: 0.0,
                            steps: Vec::new(),
                        });
                    }
                }
            }
            if !any {
                o.note = Some("needs futures volume".into());
            } else if o.levels.len() > 400 {
                let cut = o.levels.len() - 400;
                o.levels.drain(..cut);
            }
        }
        "deltadiv" => {
            let lb = pi(0);
            let d = ctx.fdelta();
            for i in lb.max(1)..n {
                let prev_hi = highest(&hi, lb, i - 1);
                let prev_lo = lowest(&lo, lb, i - 1);
                if b[i].h > prev_hi && d[i] < 0.0 && b[i].c < b[i].o {
                    o.markers.push(Marker { idx: i, price: b[i].h, above: true, color: sell_col(), text: "DIV".into(), kind: Mark::Tag });
                }
                if b[i].l < prev_lo && d[i] > 0.0 && b[i].c > b[i].o {
                    o.markers.push(Marker { idx: i, price: b[i].l, above: false, color: buy_col(), text: "DIV".into(), kind: Mark::Tag });
                }
            }
        }
        "absorption" => {
            let v: Vec<f64> = ctx.fvol().iter().map(|x| z(*x)).collect();
            let av = sma(&v, 20);
            let tr = true_range(b);
            let ar = sma(&tr, 20);
            for i in 20..n {
                if v[i] > av[i] * pf(0) && tr[i] < ar[i] * pf(1) {
                    let above = b[i].c < b[i].o;
                    o.markers.push(Marker { idx: i, price: if above { b[i].h } else { b[i].l }, above, color: gold(), text: "ABS".into(), kind: Mark::Tag });
                }
            }
        }
        "basis" => {
            let bs = ctx.raw_basis();
            let mut l = line("Offset", ser(2), bs.clone());
            l.width = 2.0;
            o.lines.push(l);
            o.lines.push(line("Average", muted(), sma_gaps(&bs, pi(0))));
            o.lines.push(line("Applied", gold(), ctx.basis.to_vec()));
        }
        // ------------------------------------------------ levels & volatility
        "atrbands" => {
            // "ATR range": D = the average (high - low) of the previous 5 sessions; the grey zone
            // runs from the session's running high - D to its running low + D, the thick outer
            // lines stand at 1.5 D (fitted on the original's saved output: exact on every hour).
            let skip = |t: i64| ctx.step_secs <= 3600 && !weekend_days() && premindi::in_break(t);
            let ds = days(b);
            let ranges: Vec<f64> = ds
                .iter()
                .map(|d| {
                    let used = (d.1..=d.2).filter(|&i| !skip(b[i].t));
                    let (h, l) = used.fold((f64::MIN, f64::MAX), |(h, l), i| (h.max(b[i].h), l.min(b[i].l)));
                    (h - l).max(0.0)
                })
                .collect();
            let da = premindi::daily_range(&ranges, pi(0));
            let inner = p.get(2).cloned().unwrap_or(0.0) >= 0.5;
            let mut v: Vec<Vec<f64>> = vec![vec![f64::NAN; n]; if inner { 6 } else { 4 }];
            for (d, a) in ds.iter().zip(da.iter()) {
                let Some(a) = a else { continue };
                let (mut dh, mut dl) = (f64::MIN, f64::MAX);
                for i in d.1..=d.2 {
                    if skip(b[i].t) {
                        continue;
                    }
                    dh = dh.max(b[i].h);
                    dl = dl.min(b[i].l);
                    v[0][i] = dl + a * ATR_MAIN;
                    v[1][i] = dh - a * ATR_MAIN;
                    v[2][i] = dl + a * ATR_OUTER;
                    v[3][i] = dh - a * ATR_OUTER;
                    if inner {
                        v[4][i] = dl + a * ATR_INNER;
                        v[5][i] = dh - a * ATR_INNER;
                    }
                }
            }
            let names = ["ATR range upper", "ATR range lower", "ATR 1.5x upper", "ATR 1.5x lower", "ATR 0.5x upper", "ATR 0.5x lower"];
            // layer opacity multiplies every colour, as the painter does with ChartLayerAlpha.atrBand
            let op = p.get(1).cloned().unwrap_or(ATR_LAYER_ALPHA as f64).clamp(0.0, 1.0) as f32;
            // brand rule: direction is sky / amber, so the outer lines take sell (top) and buy (bottom)
            let cols = [with_alpha(muted(), 128), with_alpha(muted(), 128), with_alpha(sell_col(), 153), buy_col(), with_alpha(muted(), 90), with_alpha(muted(), 90)].map(|c| c.gamma_multiply(op));
            for (k, vals) in v.into_iter().enumerate() {
                let mut l = line(names[k], cols[k], vals);
                // the outer boundaries are one continuous line (the person's choice, 2026-11-13);
                // the inner zone keeps the original's separate steps
                let outer = k == 2 || k == 3;
                l.style = if outer { Style::StepJoined } else { Style::Step };
                l.width = if outer { ATR_OUTER_WIDTH } else { ATR_STROKE_INNER_WIDTH };
                l.zoom_floor = Some(if outer { (ATR_OUTER_ZOOM_FLOOR, ATR_OUTER_MIN_PX) } else { (ATR_INNER_ZOOM_FLOOR, ATR_INNER_MIN_PX) });
                o.lines.push(l);
            }
            o.fills.push((0, 1, with_alpha(muted(), 30).gamma_multiply(op)));
        }
        "pinbars" => {
            // Wicks measured in hourly ATRs (the average range of the last 69 hours): a wick of
            // 0.95 ATR is a long pin; one of 0.45 ATR that is twice the body is a short pin.
            let hs = Hours::of(ctx);
            let a = premindi::hour_atr(&hs.bars, pi(0));
            for k in 0..hs.bars.len() {
                let hb = hs.bars[k];
                let Some(pin) = premindi::pin(&hb, a[k], pf(1), pf(2)) else { continue };
                let off = (hb.h - hb.l) * PIN_OFFSET;
                // (drawn as the original draws a pin: one neutral colour, no text; it has no
                // separate look for a long or a candle pin)
                if pin.lower > 0 {
                    o.markers.push(Marker { idx: hs.extreme(b, k, false), price: hb.l - off, above: false, color: text_col(), text: String::new(), kind: Mark::Pin });
                }
                if pin.upper > 0 {
                    o.markers.push(Marker { idx: hs.extreme(b, k, true), price: hb.h + off, above: true, color: text_col(), text: String::new(), kind: Mark::Pin });
                }
            }
            if !hs.exact {
                o.note = Some(NOT_HOURLY.into());
            }
        }
        "spreads" => {
            // The body of each hourly candle against the hourly ATR, graded: above average from
            // 1.0, high from 1.4, extreme from 2.85; gold = a small body inside a bar of 3 ATR.
            let hs = Hours::of(ctx);
            let a = premindi::hour_atr(&hs.bars, pi(0));
            let mut vals = vec![f64::NAN; n];
            let mut cols = vec![muted(); n];
            for k in 0..hs.bars.len() {
                let hb = hs.bars[k];
                let col = match premindi::spread_grade(&hb, a[k]) {
                    1 => with_alpha(muted(), 150),
                    2 => with_alpha(text_col(), 150),
                    3 => text_col(),
                    4 => gold(),
                    _ => with_alpha(muted(), 60),
                };
                for i in hs.first[k]..=hs.last[k] {
                    vals[i] = (hb.c - hb.o).abs() / a[k];
                    cols[i] = col;
                }
            }
            o.lines.push(hist("Body / ATR", vals, cols));
            o.guides = vec![premindi::SPREAD_LIGHT, premindi::SPREAD_DARK, premindi::SPREAD_BLACK];
            if !hs.exact {
                o.note = Some(NOT_HOURLY.into());
            }
        }
        "volmarks" => {
            // Hourly exchange volume ranked by strength. A bar is marked when it reaches 0.95 of
            // the largest of the previous 56 hours; its grade is its size against the average of
            // the last 115 hours.
            let hs = Hours::of(ctx);
            let marks = premindi::vol_marks(&hs.bars);
            let mut vals = vec![f64::NAN; n];
            let mut cols = vec![muted(); n];
            for k in 0..hs.bars.len() {
                let col = match marks[k] {
                    1 => with_alpha(muted(), 190),
                    2 => with_alpha(gold(), 130),
                    3 => gold(),
                    4 => text_col(),
                    5 => ser(2),
                    _ => with_alpha(muted(), 60),
                };
                for i in hs.first[k]..=hs.last[k] {
                    vals[i] = hs.bars[k].v;
                    cols[i] = col;
                }
            }
            if hs.bars.iter().all(|x| !x.v.is_finite()) {
                o.note = Some("no exchange volume for this chart yet".into());
            } else if !hs.exact {
                o.note = Some(NOT_HOURLY.into());
            }
            o.lines.push(hist("Hourly volume", vals, cols));
        }
        "accrual" => {
            // Accumulation day: the session's hourly bodies add up to several times the band its
            // closes stayed in. Marked on the session's last bar, once the session is over: a
            // battery at the foot of the chart, as in the original (the stronger grade in the
            // text colour).
            let hs = Hours::of(ctx);
            if hs.exact {
                let sess = premindi::sessions(&hs.bars);
                for (k, grade) in premindi::accumulation(&hs.bars, &sess) {
                    let i = hs.last[k];
                    o.markers.push(Marker { idx: i, price: hs.bars[k].h, above: true, color: if grade == 2 { text_col() } else { gold() }, text: String::new(), kind: Mark::Battery });
                }
            } else {
                o.note = Some("needs a chart of 1 hour or finer".into());
            }
        }
        "dayext" => {
            // High and low (optionally open and close) of the previous day, week or month, drawn
            // across the current one; a bar that pokes through and closes back is a false breakout.
            let choice = (pf(0).round() as usize).min(5);
            let (period, current) = (choice % 3, choice >= 3);
            let (tag, with_oc, with_fb) = (if current { ["D", "W", "M"][period] } else { ["PD", "PW", "PM"][period] }, pf(1) >= 0.5, p.get(2).cloned().unwrap_or(1.0) >= 0.5);
            let ds = periods(b, period);
            if current {
                // the period's own open, high and low, across the period itself
                for d in ds.iter() {
                    let (_, first, last, op, h, l, _) = *d;
                    for (price, name) in [(h, ""), (l, ""), (op, "O")] {
                        if name != "O" || with_oc {
                            let label = if name.is_empty() { String::new() } else { format!("{}{}", tag, name) };
                            o.levels.push(Level { price, color: muted(), label, dashed: true, width: if name.is_empty() { DAY_EXT_WIDTH } else { 1.0 }, from_idx: Some(first), to_idx: Some(last), band_min: 0.0, steps: Vec::new() });
                        }
                    }
                }
            }
            for w in ds.windows(2).filter(|_| !current) {
                let (_, _, _, op, h, l, cl) = w[0];
                let cur = w[1];
                let mut level = |price: f64, color: Color32, name: &str, width: f32| {
                    let label = if name.is_empty() { String::new() } else { format!("{}{}", tag, name) };
                    o.levels.push(Level { price, color, label, dashed: true, width, from_idx: Some(cur.1), to_idx: Some(cur.2), band_min: 0.0, steps: Vec::new() });
                };
                // (the high and the low as the original draws a day extreme: one neutral colour,
                // thin long dashes, no name)
                level(h, muted(), "", DAY_EXT_WIDTH);
                level(l, muted(), "", DAY_EXT_WIDTH);
                if with_oc {
                    level(op, muted(), "O", 1.0);
                    level(cl, gold(), "C", 1.0);
                }
                if with_fb {
                    if let Some(i) = (cur.1..=cur.2).find(|&i| b[i].h > h && b[i].c < h) {
                        o.markers.push(Marker { idx: i, price: b[i].h, above: true, color: sell_col(), text: "FB".into(), kind: Mark::Tag });
                    }
                    if let Some(i) = (cur.1..=cur.2).find(|&i| b[i].l < l && b[i].c > l) {
                        o.markers.push(Marker { idx: i, price: b[i].l, above: false, color: buy_col(), text: "FB".into(), kind: Mark::Tag });
                    }
                }
            }
        }
        "globalext" => {
            // The high and the low of the futures quarter: a bar that makes a new one is marked,
            // and the mark stays for 23 hourly bars.
            let hs = Hours::of(ctx);
            let ev = premindi::global_extremes(&hs.bars, pi(0));
            // (drawn as the original draws it: not at a price, but as a stretch near the top of
            // the pane for a high and near its foot for a low, over the marked hours)
            for (i, top, to) in ev.iter().cloned() {
                o.strips.push(Strip { from_idx: hs.first[i], to_idx: hs.last[to], top, color: if top { sell_col() } else { buy_col() } });
            }
            if ev.is_empty() {
                o.note = Some(format!("no new extreme of the quarter in the loaded bars (needs {} hourly bars of history)", premindi::QEXT_MIN_BARS));
            } else if !hs.exact {
                o.note = Some(NOT_HOURLY.into());
            }
        }
        "srlevels" => {
            // Liquidity levels: the high (resistance) or the low (support) of a swing bar with no
            // more extreme bar for 100 hourly bars on each side. A session's second hourly close
            // beyond breaks a level; it leaves the chart 14 days later.
            let hs = Hours::of(ctx);
            let past = p.get(2).cloned().unwrap_or(1.0) >= 0.5;
            let (fb, shift) = hs.at_futures_level(ctx);
            let sess = premindi::sessions(&fb);
            for lv in premindi::sr_levels(&fb, pi(0), pf(1).max(0.0) as i64) {
                if lv.to.is_some() && !past {
                    continue;
                }
                let steps = hs.day_steps(&sess, &shift, lv.price, lv.at, lv.to);
                o.levels.push(Level {
                    price: steps.last().map(|s| s.1).unwrap_or(lv.price),
                    // (a broken level looks the same: the original does not dim it)
                    color: with_alpha(if lv.resistance { sell_col() } else { buy_col() }, 170),
                    label: if lv.resistance { "R" } else { "S" }.into(),
                    dashed: false,
                    width: if ctx.step_secs == 3600 { SR_WIDTH_H1 } else { SR_WIDTH },
                    from_idx: Some(hs.extreme(b, lv.at, lv.resistance)),
                    to_idx: lv.to.map(|k| hs.last[k]),
                    band_min: 0.0,
                    steps,
                });
            }
            if !hs.exact {
                o.note = Some(NOT_HOURLY.into());
            } else if hs.bars.len() < 2 * pi(0) + 1 {
                o.note = Some(format!("needs {} hourly bars of history", 2 * pi(0) + 1));
            }
        }
        "vollevels" => {
            // Volume levels: the close of a marked hour whose volume is one of the two highest
            // of 20 sessions, alive for six months. The rating counts the days that reached the
            // level and held it (one hourly close beyond is forgiven); the top rated one is drawn
            // thick, and is prolonged ("P") when its six months end.
            let hs = Hours::of(ctx);
            let marks = premindi::vol_marks(&hs.bars);
            let makers: Vec<bool> = if pf(1) >= 0.5 { marks.iter().map(|m| *m >= 4).collect() } else { premindi::level_hours(&hs.bars, &marks) };
            let life = (p.first().cloned().unwrap_or(6.0).max(0.1) * 30.5).round() as i64;
            let (fb, shift) = hs.at_futures_level(ctx);
            // (sessions of the shifted bars: the levels live at the futures price)
            let sess = premindi::sessions(&fb);
            for lv in premindi::vol_levels(&fb, &makers, &sess, life) {
                let steps = hs.day_steps(&sess, &shift, lv.price, lv.at, lv.to);
                o.levels.push(Level {
                    price: steps.last().map(|s| s.1).unwrap_or(lv.price),
                    color: if lv.prolonged { with_alpha(gold(), 150) } else { gold() },
                    // (the name as in the original: the rating alone, "P" for a prolonged level)
                    label: if lv.prolonged { "P".to_string() } else if lv.touches > 0 { lv.touches.to_string() } else { String::new() },
                    dashed: false,
                    width: if lv.top || lv.prolonged { VOL_LEVEL_WIDTH_TOP } else { VOL_LEVEL_WIDTH },
                    from_idx: Some(hs.first[lv.at]),
                    to_idx: lv.to.map(|k| hs.last[k]),
                    band_min: 0.0,
                    steps,
                });
            }
            if hs.bars.iter().all(|x| !x.v.is_finite()) {
                o.note = Some("no exchange volume for this chart yet".into());
            } else if !hs.exact {
                o.note = Some(NOT_HOURLY.into());
            }
        }
        "reaction" => {
            // A day that reached a level and closed at most one hour beyond it reacted to it:
            // towards buying when it came from above, towards selling from below. The running
            // day's reaction is not confirmed until the day is over. Drawn as the original does:
            // a coloured band over the level for the length of that day, and over a volume level
            // the rating the level had after it, always over the band.
            let hs = Hours::of(ctx);
            let mut levels: Vec<(f64, usize, Option<usize>)> = Vec::new();
            // the rating each of `levels` has now (None: not a volume level)
            let mut rating: Vec<Option<u32>> = Vec::new();
            let (fb, shift) = hs.at_futures_level(ctx);
            let sess = premindi::sessions(&fb);
            if pf(0) >= 0.5 {
                let side = premindi::SR_SIDE;
                // (a swing is known to be one only `side` bars later)
                levels.extend(premindi::sr_levels(&fb, side, premindi::SR_KEEP_DAYS).iter().map(|l| (l.price, l.at + side, l.broken.or(l.to))));
            }
            if pf(1) >= 0.5 {
                let marks = premindi::vol_marks(&hs.bars);
                let vl = premindi::vol_levels(&fb, &premindi::level_hours(&hs.bars, &marks), &sess, premindi::VL_LIFE_DAYS);
                rating.resize(levels.len(), None);
                levels.extend(vl.iter().map(|l| (l.price, l.at, l.to)));
                rating.extend(vl.iter().map(|l| Some(l.touches)));
            }
            // (day extremes come last: their finished reactions are grey, as in the original)
            let extremes_from = levels.len();
            if pf(2) >= 0.5 {
                // (the sessions' highs and lows on the same shifted bars)
                for w in premindi::sessions(&fb).windows(2) {
                    levels.push((w[0].3, w[1].1 - 1, Some(w[1].2)));
                    levels.push((w[0].4, w[1].1 - 1, Some(w[1].2)));
                }
            }
            rating.resize(levels.len(), None);
            let found = premindi::reactions(&fb, &sess, &levels);
            // the rating after each day: the level's own rating now, one less for every later day
            // of that same level (walked from the newest; a level's days come in order)
            let mut labels = vec![String::new(); found.len()];
            for (j, r) in found.iter().enumerate().rev() {
                if let Some(left) = rating[r.5].as_mut() {
                    if *left > 0 {
                        labels[j] = left.to_string();
                        *left -= 1;
                    }
                }
            }
            // two levels at one price share one band a day; the band keeps the rating if either has one
            let mut drawn: std::collections::HashMap<(usize, u64), usize> = std::collections::HashMap::new();
            for ((_, price, buy, confirmed, si, li), label) in found.iter().cloned().zip(labels) {
                let s = sess[si];
                if let Some(at) = drawn.get(&(si, price.to_bits())) {
                    if o.levels[*at].label.is_empty() {
                        o.levels[*at].label = label;
                    }
                    continue;
                }
                drawn.insert((si, price.to_bits()), o.levels.len());
                let color = if !confirmed {
                    ser(2)
                } else if li >= extremes_from {
                    Color32::from_rgb(0xBB, 0xBB, 0xBB)
                } else if buy {
                    buy_col()
                } else {
                    sell_col()
                };
                o.levels.push(Level {
                    // (at that day's own difference, where the level's stretch of the day is)
                    price: price - shift[s.2],
                    color: with_alpha(color, REACTION_ALPHA),
                    label,
                    dashed: false,
                    width: REACTION_BAND,
                    from_idx: Some(hs.first[s.1]),
                    to_idx: Some(hs.last[s.2]),
                    band_min: if confirmed { REACTION_MIN_DONE } else { REACTION_MIN_RUNNING },
                    steps: Vec::new(),
                });
            }
            if !hs.exact {
                o.note = Some("needs a chart of 1 hour or finer".into());
                o.levels.clear();
            }
        }
        "ivl" => {
            // Intraday volume levels: the close of a minute whose exchange volume stands out,
            // drawn as a segment to the right. The original's thresholds are made on its server and
            // could not be recovered: "high" here is the largest minute of the last 4 hours,
            // "extreme" the largest of the last session.
            let last_basis = ctx.basis.iter().rev().find(|x| x.is_finite()).cloned();
            // (minute bars, the chart bar each one belongs to, their length)
            let fine_step = ctx.fine.windows(2).take(200).map(|w| w[1].t - w[0].t).filter(|d| *d > 0).min().unwrap_or(0);
            let fine_ok = fine_step > 0 && fine_step <= 300 && fine_step < ctx.step_secs;
            let (m, at, step): (Vec<Bar>, Vec<usize>, i64) = if ctx.step_secs <= 60 || (!fine_ok && ctx.step_secs <= 300) {
                // the chart's own bars are the finest there is
                let m = (0..n).map(|i| Bar { v: ctx.fut.get(i).copied().flatten().map(|f| f.v).unwrap_or(f64::NAN), ..b[i] }).collect();
                (m, (0..n).collect(), ctx.step_secs.max(1))
            } else {
                let step = fine_step;
                let (mut m, mut at) = (Vec::new(), Vec::new());
                if fine_ok {
                    for f in ctx.fine.iter() {
                        let i = b.partition_point(|x| x.t <= f.t);
                        if i == 0 || f.t >= b[i - 1].t + ctx.step_secs {
                            continue;
                        }
                        // the futures price at the CFD's level
                        let basis = ctx.basis.get(i - 1).cloned().filter(|x| x.is_finite()).or(last_basis).unwrap_or(f64::NAN);
                        m.push(Bar { c: ctx.map.conv(f.c) - basis, ..*f });
                        at.push(i - 1);
                    }
                }
                (m, at, step)
            };
            if m.is_empty() {
                o.note = Some("no 1-minute or 5-minute exchange volume came with this chart: open a chart of 1 to 30 minutes".into());
            } else {
                let full = pf(0) >= 0.5;
                let only_extreme = pf(1) >= 0.5;
                // "last 3 days": only the marks of the last three sessions
                let ds = days(b);
                let since = ds.get(ds.len().saturating_sub(3)).map(|d| b[d.1].t).unwrap_or(i64::MIN);
                for (k, grade) in premindi::minute_marks(&m, step) {
                    if !m[k].c.is_finite() || (only_extreme && grade < 2) || (!full && m[k].t < since) {
                        continue;
                    }
                    // a level is a segment: a day long (high) or two (extreme), counted in bars so
                    // that a weekend does not eat it; a fresh one runs on past the last bar
                    let life = if grade == 2 { premindi::IVL_EXTREME_LIFE } else { premindi::IVL_HIGH_LIFE };
                    let to_idx = Some(at[k] + (life / ctx.step_secs.max(1)).max(1) as usize);
                    o.levels.push(Level { price: m[k].c, color: if grade == 2 { text_col() } else { with_alpha(muted(), 200) }, label: String::new(), dashed: false, width: if grade == 2 { 1.2 } else { 0.7 }, from_idx: Some(at[k]), to_idx, band_min: 0.0, steps: Vec::new() });
                }
                o.note = Some(if step > 60 { format!("from {}-minute volume here (1-minute on a chart of 1 to 30 minutes); thresholds are an estimate", step / 60) } else { "thresholds are an estimate of the original's".to_string() });
            }
        }
        "volatility" => {
            let ds = days(b);
            let da = daily_atr(&ds, pi(0));
            for (d, a) in ds.iter().zip(da.iter()) {
                let Some(a) = a else { continue };
                let (mut dh, mut dl) = (f64::MIN, f64::MAX);
                let (mut hit1, mut hit15) = (false, false);
                for i in d.1..=d.2 {
                    dh = dh.max(b[i].h);
                    dl = dl.min(b[i].l);
                    let r = dh - dl;
                    if !hit1 && r >= a * ATR_MAIN {
                        hit1 = true;
                        o.markers.push(Marker { idx: i, price: b[i].h, above: true, color: gold(), text: "1 ATR".into(), kind: Mark::Tag });
                    }
                    if !hit15 && r >= a * ATR_OUTER {
                        hit15 = true;
                        o.markers.push(Marker { idx: i, price: b[i].h, above: true, color: sell_col(), text: "1.5 ATR".into(), kind: Mark::Tag });
                    }
                }
            }
        }
        "clustersearch" => {
            // Marks price rows inside bars whose volume (or bid, ask, delta) passes the filters.
            let mode = pf(0).round() as usize;
            let window = pi(4).clamp(1, 50);
            let (loc, candle, min_pct) = (pf(5).round() as usize, pf(6).round() as usize, pf(7));
            let mut found: Vec<(usize, f64, f64, bool)> = Vec::new();
            for i in 0..n {
                let Some(cl) = ctx.clusters.get(i).and_then(|c| c.as_ref()) else { continue };
                let bull = b[i].c >= b[i].o;
                if (candle == 1 && !bull) || (candle == 2 && bull) {
                    continue;
                }
                let rows = cl.bid.len();
                let bar_total: f64 = (0..rows).map(|k| cl.total(k) as f64).sum();
                let (body_lo, body_hi) = (b[i].o.min(b[i].c), b[i].o.max(b[i].c));
                let poc = cl.poc();
                for k in 0..rows {
                    if mode == 4 && poc != Some(k) {
                        continue;
                    }
                    let hi_k = (k + window).min(rows);
                    let (bid, ask): (f64, f64) = (k..hi_k).fold((0.0, 0.0), |a, r| (a.0 + cl.bid[r] as f64, a.1 + cl.ask[r] as f64));
                    let value = match mode {
                        1 => bid,
                        2 => ask,
                        3 => (ask - bid).abs(),
                        _ => bid + ask,
                    };
                    if value <= 0.0 || (min_pct > 0.0 && bar_total > 0.0 && 100.0 * (bid + ask) / bar_total < min_pct) {
                        continue;
                    }
                    let price = cl.lo + cl.step * (k as f64 + (hi_k - k) as f64 / 2.0);
                    let ok = match loc {
                        1 => price >= b[i].h - cl.step * window as f64,
                        2 => price <= b[i].l + cl.step * window as f64,
                        3 => price >= body_lo && price <= body_hi,
                        4 => price > body_hi,
                        5 => price < body_lo,
                        _ => true,
                    };
                    if ok {
                        found.push((i, price, value, ask >= bid));
                    }
                }
            }
            if ctx.clusters.iter().all(|c| c.is_none()) {
                o.note = Some("needs futures volume".into());
            } else if !found.is_empty() {
                // auto filter: the threshold is the 11th-largest value found
                let min = if pf(3) >= 0.5 {
                    let mut vals: Vec<f64> = found.iter().map(|f| f.2).collect();
                    vals.sort_by(|a, b| b.total_cmp(a));
                    vals[vals.len().min(11) - 1]
                } else {
                    pf(1).max(1e-9)
                };
                let max = if pf(2) > 0.0 { pf(2) } else { f64::MAX };
                for (i, price, value, buy) in found.into_iter().filter(|f| f.2 >= min && f.2 <= max) {
                    o.bubbles.push(Bubble { idx: i, price, size: value / min, buy });
                }
                if o.bubbles.len() > 3000 {
                    let cut = o.bubbles.len() - 3000;
                    o.bubbles.drain(..cut);
                }
            }
        }
        "unfinished" => {
            // Both sides traded at a bar's extreme: the auction did not finish there. The level
            // runs until price comes back to it.
            let (bid_f, ask_f) = (pf(0) as f32, pf(1) as f32);
            for i in 0..n {
                let Some(cl) = ctx.clusters.get(i).and_then(|c| c.as_ref()) else { continue };
                let Some(lo_k) = (0..cl.bid.len()).find(|k| cl.total(*k) > 0.0) else { continue };
                let hi_k = (0..cl.bid.len()).rev().find(|k| cl.total(*k) > 0.0).unwrap_or(lo_k);
                let mut ray = |k: usize, color: Color32| {
                    let price = cl.price(k);
                    let end = (i + 1..n).find(|j| b[*j].l <= price && b[*j].h >= price);
                    o.levels.push(Level { price, color, label: "UA".into(), dashed: true, width: 1.0, from_idx: Some(i), to_idx: Some(end.unwrap_or(n - 1)), band_min: 0.0, steps: Vec::new() });
                };
                if cl.ask[lo_k] > 0.0 && cl.bid[lo_k] > bid_f {
                    ray(lo_k, buy_col());
                }
                if cl.bid[hi_k] > 0.0 && cl.ask[hi_k] > ask_f {
                    ray(hi_k, sell_col());
                }
            }
            if o.levels.len() > 300 {
                let cut = o.levels.len() - 300;
                o.levels.drain(..cut);
            }
            if ctx.clusters.iter().all(|c| c.is_none()) {
                o.note = Some("needs futures volume".into());
            }
        }
        "exhaustion" => {
            // Volume fading towards a bar's extreme: N rows in a row, each larger than the one
            // nearer the extreme (sellers at the low, buyers at the high).
            let need = pi(0).max(2);
            let side = pf(1).round() as usize;
            for i in 0..n {
                let Some(cl) = ctx.clusters.get(i).and_then(|c| c.as_ref()) else { continue };
                let rows = cl.bid.len();
                if rows < need {
                    continue;
                }
                let Some(lo_k) = (0..rows).find(|k| cl.total(*k) > 0.0) else { continue };
                let hi_k = (0..rows).rev().find(|k| cl.total(*k) > 0.0).unwrap_or(lo_k);
                if side != 2 && lo_k + need <= rows && (lo_k..lo_k + need - 1).all(|k| cl.bid[k + 1] > cl.bid[k]) {
                    o.markers.push(Marker { idx: i, price: b[i].l, above: false, color: buy_col(), text: "EXH".into(), kind: Mark::Tag });
                }
                if side != 1 && hi_k + 1 >= need && (hi_k + 1 - need..hi_k).all(|k| cl.ask[k] > cl.ask[k + 1]) {
                    o.markers.push(Marker { idx: i, price: b[i].h, above: true, color: sell_col(), text: "EXH".into(), kind: Mark::Tag });
                }
            }
        }
        "deltaturn" => {
            // Two bars one way, then a bar the other way that still made a new extreme, with
            // delta already against the old direction.
            let d = ctx.fdelta();
            for i in 2..n {
                let (b2, b1, b0) = (&b[i - 2], &b[i - 1], &b[i]);
                if b2.c > b2.o && b1.c > b1.o && b0.c < b0.o && b0.h >= b1.h && d[i] < 0.0 {
                    o.markers.push(Marker { idx: i, price: b0.h, above: true, color: sell_col(), text: "DT".into(), kind: Mark::Tag });
                }
                if b2.c < b2.o && b1.c < b1.o && b0.c > b0.o && b0.l <= b1.l && d[i] > 0.0 {
                    o.markers.push(Marker { idx: i, price: b0.l, above: false, color: buy_col(), text: "DT".into(), kind: Mark::Tag });
                }
            }
        }
        "bidask" => {
            // buy-aggressor volume above zero, sell-aggressor volume below
            let (v, d) = (ctx.fvol(), ctx.fdelta());
            o.lines.push(hist("Ask", (0..n).map(|i| (v[i] + d[i]) / 2.0).collect(), vec![buy_col(); n]));
            o.lines.push(hist("Bid", (0..n).map(|i| -(v[i] - d[i]) / 2.0).collect(), vec![sell_col(); n]));
            o.guides = vec![0.0];
        }
        "bavr" => {
            // 100 x (ask - bid) / (ask + bid), smoothed
            let (v, d) = (ctx.fvol(), ctx.fdelta());
            let raw: Vec<f64> = (0..n).map(|i| if v[i] > 0.0 { 100.0 * d[i] / v[i] } else { f64::NAN }).collect();
            let sm = ma(&raw, pi(0), p.get(1).cloned().unwrap_or(1.0).round() as usize);
            let cols = sm.iter().map(|x| if *x >= 0.0 { buy_col() } else { sell_col() }).collect();
            o.lines.push(hist("Ratio", sm, cols));
            o.guides = vec![0.0];
        }
        "marketpower" => {
            // Cumulative delta of the trades whose size is inside [min, max].
            if ctx.trades.is_empty() {
                o.note = Some("needs the futures tape (Rithmic, Binance for bitcoin, or Demo)".into());
            } else {
                let (min, max) = (pf(0), if pf(1) > 0.0 { pf(1) } else { f64::MAX });
                let mut per_bar = vec![0.0; n];
                for t in ctx.trades.iter().filter(|t| t.size >= min && t.size <= max) {
                    let j = b.partition_point(|x| x.t <= t.t);
                    if j > 0 {
                        per_bar[j - 1] += if t.buy != ctx.map.inverse { t.size } else { -t.size };
                    }
                }
                let reset = p.get(2).cloned().unwrap_or(1.0) >= 0.5;
                let mut acc = 0.0;
                let out: Vec<f64> = (0..n)
                    .map(|i| {
                        if reset && i > 0 && day_of(b[i].t) != day_of(b[i - 1].t) {
                            acc = 0.0;
                        }
                        acc += per_bar[i];
                        acc
                    })
                    .collect();
                let cols = (0..n).map(|i| if i > 0 && out[i] >= out[i - 1] { buy_col() } else { sell_col() }).collect();
                let mut l = line("Market power", color, out);
                l.colors = Some(cols);
                l.width = 2.0;
                o.lines.push(l);
                o.guides = vec![0.0];
            }
        }
        "dynlevels" => {
            // Point of control and value area as they developed bar by bar inside each period.
            let pct = pf(0) / 100.0;
            let mut poc_l = vec![f64::NAN; n];
            let mut vah_l = vec![f64::NAN; n];
            let mut val_l = vec![f64::NAN; n];
            for d in periods(b, (pf(1).round() as usize).min(2)) {
                let Some((lo_p, step, tot, _)) = ctx.merged(d.1, d.2) else { continue };
                let rows = tot.len();
                let mut acc = vec![0f32; rows];
                for i in d.1..=d.2 {
                    if let Some(cl) = ctx.clusters.get(i).and_then(|c| c.as_ref()) {
                        let off = ((cl.lo - lo_p) / step).round() as usize;
                        for k in 0..cl.bid.len() {
                            if off + k < rows {
                                acc[off + k] += cl.bid[k] + cl.ask[k];
                            }
                        }
                    }
                    if let Some((poc, va_lo, va_hi)) = value_area(&acc, pct) {
                        poc_l[i] = lo_p + step * (poc as f64 + 0.5);
                        vah_l[i] = lo_p + step * (va_hi as f64 + 1.0);
                        val_l[i] = lo_p + step * va_lo as f64;
                    }
                }
            }
            if poc_l.iter().all(|x| x.is_nan()) {
                o.note = Some("needs futures volume".into());
            }
            for (name, col, vals, w) in [("POC", gold(), poc_l, 1.6), ("VAH", muted(), vah_l, 1.0), ("VAL", muted(), val_l, 1.0)] {
                let mut l = line(name, col, vals);
                l.style = Style::Step;
                l.width = w;
                o.lines.push(l);
            }
        }
        "cumvol" => {
            let v = ctx.fvol();
            let mut acc = 0.0;
            let out = (0..n)
                .map(|i| {
                    if i > 0 && day_of(b[i].t) != day_of(b[i - 1].t) {
                        acc = 0.0;
                    }
                    acc += z(v[i]);
                    acc
                })
                .collect();
            o.lines.push(line("Cumulative volume", color, out));
        }
        "relvol" => {
            // Volume against the average volume of the same time of day over the last N days.
            if ctx.step_secs >= 86400 {
                o.note = Some("use an intraday timeframe".into());
            } else {
                let v = ctx.fvol();
                let days_back = pi(0);
                let mut by_slot: std::collections::HashMap<i64, std::collections::VecDeque<f64>> = Default::default();
                let mut avg = vec![f64::NAN; n];
                for i in 0..n {
                    let q = by_slot.entry(b[i].t.rem_euclid(86400)).or_default();
                    if !q.is_empty() {
                        avg[i] = q.iter().sum::<f64>() / q.len() as f64;
                    }
                    if v[i].is_finite() {
                        q.push_back(v[i]);
                        if q.len() > days_back {
                            q.pop_front();
                        }
                    }
                }
                let cols = (0..n).map(|i| with_alpha(if v[i] >= avg[i] { buy_col() } else { muted() }, 150)).collect();
                o.lines.push(hist("Volume", v, cols));
                o.lines.push(line("Average at this time", gold(), avg));
            }
        }
        "ib" => {
            // High, low and middle of the first N minutes of each trading day, with extensions
            // of the range above and below.
            if ctx.step_secs >= 86400 {
                o.note = Some("use an intraday timeframe".into());
            } else {
                let span = pf(0).max(1.0) as i64 * 60;
                for d in days(b) {
                    let (first, last) = (d.1, d.2);
                    let t0 = b[first].t;
                    let ib_end = (first..=last).take_while(|i| b[*i].t < t0 + span).last().unwrap_or(first);
                    let (mut h, mut l) = (f64::MIN, f64::MAX);
                    for i in first..=ib_end {
                        h = h.max(b[i].h);
                        l = l.min(b[i].l);
                    }
                    let r = h - l;
                    let mut level = |price: f64, color: Color32, label: String, dashed: bool| {
                        o.levels.push(Level { price, color, label, dashed, width: if dashed { 1.0 } else { 1.5 }, from_idx: Some(first), to_idx: Some(last), band_min: 0.0, steps: Vec::new() });
                    };
                    level(h, sell_col(), "IBH".into(), false);
                    level(l, buy_col(), "IBL".into(), false);
                    level((h + l) / 2.0, muted(), "IBM".into(), true);
                    for k in 1..=3 {
                        let x = pf(k);
                        if x > 0.0 && r > 0.0 {
                            level(h + r * x, with_alpha(sell_col(), 150), format!("IBH x{}", x), true);
                            level(l - r * x, with_alpha(buy_col(), 150), format!("IBL x{}", x), true);
                        }
                    }
                }
            }
        }
        "gexlevels" => {
            for (k, (price, label, col)) in ctx.gamma_levels.iter().enumerate() {
                if k >= 3 + pi(0) {
                    break;
                }
                o.levels.push(Level { price: *price, color: *col, label: label.clone(), dashed: k >= 3, width: if k < 3 { 2.0 } else { 1.0 }, from_idx: None, to_idx: None, band_min: 0.0, steps: Vec::new() });
            }
            if ctx.gamma_levels.is_empty() {
                o.note = Some("Load an options chain (Options panel) to see gamma levels".into());
            }
        }
        _ => {}
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(t: i64, h: f64, l: f64) -> Bar {
        Bar { t, o: l, h, l, c: h, v: 0.0, delta: 0.0, delta_is_real: false }
    }

    #[test]
    fn a_futures_level_steps_with_each_days_difference() {
        // three sessions of two hours each, one chart bar per hour; the futures stood 35 over
        // the chart on the first day, 20 on the second and 2 on the third
        let hs = Hours { bars: Vec::new(), first: (0..6).collect(), last: (0..6).collect(), exact: true };
        let sess = [(1, 0, 1, 0.0, 0.0), (2, 2, 3, 0.0, 0.0), (3, 4, 5, 0.0, 0.0)];
        let shift = [35.0, 35.0, 20.0, 20.0, 2.0, 2.0];
        // a level made in the second hour and still alive: one stretch a day, each at its own price
        assert_eq!(hs.day_steps(&sess, &shift, 4437.0, 1, None), vec![(1, 4402.0), (2, 4417.0), (4, 4435.0)]);
        // one that ended in the first hour of the second day keeps that day's price at its end
        assert_eq!(hs.day_steps(&sess, &shift, 4437.0, 0, Some(2)), vec![(0, 4402.0), (2, 4417.0)]);
    }

    #[test]
    fn sunday_open_belongs_to_monday() {
        let ts = |d: u32, h: u32| chrono::NaiveDate::from_ymd_opt(2026, 11, d).unwrap().and_hms_opt(h, 0, 0).unwrap().and_utc().timestamp();
        // Friday 6 Nov 21:00, Sunday 8 Nov 22:00 and 23:00, Monday 9 Nov 00:00 and 21:00, Monday 22:00
        assert_ne!(day_of(ts(6, 21)), day_of(ts(8, 22)));
        assert_eq!(day_of(ts(8, 22)), day_of(ts(8, 23)));
        assert_eq!(day_of(ts(8, 22)), day_of(ts(9, 0)));
        assert_eq!(day_of(ts(8, 22)), day_of(ts(9, 21)));
        assert_ne!(day_of(ts(9, 21)), day_of(ts(9, 22)));
        // previous-day extremes on Monday are Friday's, not the Sunday hours'
        let bars = vec![bar(ts(6, 10), 4150.0, 4060.0), bar(ts(6, 21), 4100.0, 4080.0), bar(ts(8, 22), 4075.0, 4055.0), bar(ts(9, 10), 4110.0, 4050.0)];
        let ds = days(&bars);
        assert_eq!(ds.len(), 2, "Friday, then Sunday evening + Monday as one session");
        assert_eq!((ds[0].4, ds[0].5), (4150.0, 4060.0));
        assert_eq!((ds[1].1, ds[1].2), (2, 3));
    }

    /// Every indicator, with its default settings and with each price source, on an ordinary
    /// pair and on an inverted one: no panic, and every line as long as the chart.
    #[test]
    fn every_indicator_computes() {
        use crate::data::*;
        for sym in ["XAUUSD", "USDJPY"] {
            for tf in [Timeframe::M5, Timeframe::H1, Timeframe::D1] {
                let inst = instruments().into_iter().find(|i| i.cfd == sym).unwrap();
                let md = demo_data(&inst, tf, 400, 1_794_000_000);
                let map = PriceMap::detect(inst.inverse, md.fut.last().unwrap().c, md.cfd.last().unwrap().c);
                let md = MarketData { map, ..md };
                let aligned = align_futures(&md.cfd, &md.fut, tf, map);
                let basis = basis_series(&md.cfd, &aligned, 30);
                let clusters = build_clusters(&md, &aligned, &basis, tf, cluster_step(&md.cfd, 0.0, 16.0));
                let levels = vec![(md.cfd[0].c, "Call wall".to_string(), Color32::WHITE)];
                for d in DEFS {
                    for source in 0..SOURCES.len() as u8 {
                        if source > 0 && !has_source(d.id) {
                            continue;
                        }
                        let params: Vec<f64> = d.params.iter().map(|p| p.1).collect();
                        let ctx = Ctx { bars: &md.cfd, fut: &aligned, basis: &basis, clusters: &clusters, trades: &md.trades, map, step_secs: tf.secs(), fine: &md.fine, gamma_levels: &levels, source };
                        let o = compute(d.id, &params, Color32::WHITE, &ctx);
                        for l in o.lines.iter() {
                            assert_eq!(l.values.len(), md.cfd.len(), "{} line {} on {} {:?}", d.id, l.name, sym, tf);
                        }
                        // an indicator that draws nothing must at least say why
                        let empty = o.lines.is_empty() && o.levels.is_empty() && o.markers.is_empty() && o.bubbles.is_empty() && o.profile.is_none() && o.day_profiles.is_empty() && o.table.is_empty() && o.strips.is_empty();
                        // the depth layer is drawn from the live book, and some pattern markers can honestly find nothing
                        let may_be_empty = matches!(d.id, "dom" | "heatmap" | "unfinished" | "exhaustion" | "deltaturn" | "pinbars" | "deltadiv" | "absorption" | "volatility" | "stackedimb" | "srlevels" | "vollevels" | "zigzag" | "accrual" | "reaction");
                        assert!(!empty || o.note.is_some() || may_be_empty, "{} draws nothing on {} {:?}", d.id, sym, tf);
                    }
                }
            }
        }
    }

    /// Two years of hourly bars (what the 1-hour chart loads): the premium set must stay quick.
    #[test]
    fn premium_set_is_quick_on_two_years_of_hours() {
        use crate::data::*;
        let inst = instruments().into_iter().find(|i| i.cfd == "EURUSD").unwrap();
        let tf = Timeframe::H1;
        let md = demo_data(&inst, tf, 12_400, 1_794_000_000);
        let map = PriceMap::detect(inst.inverse, md.fut.last().unwrap().c, md.cfd.last().unwrap().c);
        let md = MarketData { map, ..md };
        let aligned = align_futures(&md.cfd, &md.fut, tf, map);
        let basis = basis_series(&md.cfd, &aligned, 30);
        let ctx = Ctx { bars: &md.cfd, fut: &aligned, basis: &basis, clusters: &[], trades: &[], map, step_secs: tf.secs(), fine: &md.fine, gamma_levels: &[], source: 0 };
        let mut total = std::time::Duration::ZERO;
        for id in PREMIUM_SET {
            let params: Vec<f64> = def(id).params.iter().map(|p| p.1).collect();
            let t0 = std::time::Instant::now();
            let o = compute(id, &params, Color32::WHITE, &ctx);
            let dt = t0.elapsed();
            eprintln!("{:10} {:>7.1} ms  levels {} markers {}", id, dt.as_secs_f64() * 1000.0, o.levels.len(), o.markers.len());
            total += dt;
        }
        assert!(total.as_millis() < 1500, "the premium set took {} ms on {} bars", total.as_millis(), md.cfd.len());
    }

    /// Every option of every list / switch setting, one at a time: no panic, lines stay as long
    /// as the chart, and a switch that adds something really adds it.
    #[test]
    fn every_choice_of_every_setting_computes() {
        use crate::data::*;
        let inst = instruments().into_iter().find(|i| i.cfd == "XAUUSD").unwrap();
        let tf = Timeframe::H1;
        let md = demo_data(&inst, tf, 500, 1_794_000_000);
        let map = PriceMap::detect(inst.inverse, md.fut.last().unwrap().c, md.cfd.last().unwrap().c);
        let md = MarketData { map, ..md };
        let aligned = align_futures(&md.cfd, &md.fut, tf, map);
        let basis = basis_series(&md.cfd, &aligned, 30);
        let clusters = build_clusters(&md, &aligned, &basis, tf, cluster_step(&md.cfd, 0.0, 16.0));
        let ctx = Ctx { bars: &md.cfd, fut: &aligned, basis: &basis, clusters: &clusters, trades: &md.trades, map, step_secs: tf.secs(), fine: &md.fine, gamma_levels: &[], source: 0 };
        let mut tried = 0;
        for d in DEFS {
            for (j, (name, _)) in d.params.iter().enumerate() {
                let Some(opts) = choices(d.id, name) else { continue };
                for k in 0..opts.len() {
                    let mut params: Vec<f64> = d.params.iter().map(|p| p.1).collect();
                    params[j] = k as f64;
                    let o = compute(d.id, &params, Color32::WHITE, &ctx);
                    for l in o.lines.iter() {
                        assert_eq!(l.values.len(), md.cfd.len(), "{} with {} = {}", d.id, name, opts[k]);
                    }
                    tried += 1;
                }
            }
        }
        assert!(tried > 60, "only {} option combinations were exercised", tried);

        let run = |id: &str, set: &[(usize, f64)]| {
            let mut params: Vec<f64> = def(id).params.iter().map(|p| p.1).collect();
            for (k, v) in set {
                params[*k] = *v;
            }
            compute(id, &params, Color32::WHITE, &ctx)
        };
        // VWAP: bands 2 and 3 and the previous-period level add lines
        assert_eq!(run("vwap", &[]).lines.len(), 3);
        assert_eq!(run("vwap", &[(1, 2.0), (2, 3.0), (5, 1.0)]).lines.len(), 8);
        // cluster statistic: five rows by default, eleven with everything on, none with everything off
        assert_eq!(run("clusterstat", &[]).table.len(), 5);
        assert_eq!(run("clusterstat", &(0..11).map(|k| (k, 1.0)).collect::<Vec<_>>()).table.len(), 11);
        assert!(run("clusterstat", &(0..11).map(|k| (k, 0.0)).collect::<Vec<_>>()).note.is_some());
        // previous-period extremes: open and close double the levels; weekly gives fewer than daily
        let day = run("dayext", &[]).levels.len();
        assert_eq!(run("dayext", &[(1, 1.0)]).levels.len(), day * 2);
        assert!(run("dayext", &[(0, 1.0)]).levels.len() < day);
        assert!(run("dayext", &[(2, 0.0)]).markers.is_empty());
        // pivots: seven lines, and the formulas really differ
        let classic = run("pivots", &[]);
        let cam = run("pivots", &[(0, 2.0)]);
        assert_eq!(classic.lines.len(), 7);
        let last = md.cfd.len() - 1;
        assert!((classic.lines[1].values[last] - cam.lines[1].values[last]).abs() > 1e-9);
        // buy volume + sell volume = volume
        let (all, buy, sell) = (run("volume", &[]), run("volume", &[(2, 1.0)]), run("volume", &[(2, 2.0)]));
        assert!((buy.lines[0].values[last] + sell.lines[0].values[last] - all.lines[0].values[last]).abs() < 1e-6);
        // a minimum-size filter above every print leaves no big trades
        assert!(run("bigtrades", &[(1, 1.0), (2, 1e12)]).bubbles.is_empty());
        assert!(!run("bigtrades", &[]).bubbles.is_empty());
        // buys only / sells only split the default set
        let (both, buys, sells) = (run("bigtrades", &[]).bubbles.len(), run("bigtrades", &[(4, 1.0)]).bubbles.len(), run("bigtrades", &[(4, 2.0)]).bubbles.len());
        assert_eq!(buys + sells, both);
    }

    #[test]
    fn rsi_bands_and_source_follow_the_settings() {
        use crate::data::*;
        let inst = instruments().into_iter().find(|i| i.cfd == "XAUUSD").unwrap();
        let md = demo_data(&inst, Timeframe::H1, 200, 1_794_000_000);
        let ctx = |source| Ctx { bars: &md.cfd, fut: &[], basis: &[], clusters: &[], trades: &[], map: PriceMap::default(), step_secs: 3600, fine: &[], gamma_levels: &[], source };
        let o = compute("rsi", &[14.0, 80.0, 25.0, 9.0], Color32::WHITE, &ctx(0));
        assert_eq!(o.guides, vec![25.0, 50.0, 80.0]);
        assert_eq!(o.lines.len(), 2, "RSI plus its smoothing average");
        let plain = compute("rsi", &[14.0, 70.0, 30.0, 0.0], Color32::WHITE, &ctx(0));
        assert_eq!(plain.lines.len(), 1);
        let on_high = compute("rsi", &[14.0, 70.0, 30.0, 0.0], Color32::WHITE, &ctx(2));
        assert!(plain.lines[0].values.iter().zip(on_high.lines[0].values.iter()).any(|(a, b)| a.is_finite() && b.is_finite() && (a - b).abs() > 1e-9), "source changes the result");
    }

    #[test]
    fn value_area_grows_to_the_larger_neighbour() {
        let rows = [1.0f32, 5.0, 10.0, 4.0, 1.0];
        let (poc, lo, hi) = value_area(&rows, 0.7).unwrap();
        assert_eq!(poc, 2);
        // 10, then +5 (below, larger than 4 above) = 15, then +4 = 19 of 21 >= 14.7
        assert_eq!((lo, hi), (1, 2));
    }

    #[test]
    fn averages_do_not_count_a_gap_as_zero() {
        let nan = f64::NAN;
        // warm-up of the input stays a warm-up of the average
        let s = sma(&[nan, nan, 4.0, 6.0, 8.0], 2);
        assert!(s[0].is_nan() && s[1].is_nan() && s[2].is_nan());
        assert_eq!((s[3], s[4]), (5.0, 7.0));
        // a hole in the middle: the strict average waits, the gap-tolerant one uses what is there
        let v = [2.0, 4.0, nan, 8.0, 10.0];
        let strict = sma(&v, 2);
        assert!(strict[2].is_nan() && strict[3].is_nan());
        assert_eq!((strict[1], strict[4]), (3.0, 9.0));
        let g = sma_gaps(&v, 2);
        assert_eq!((g[1], g[2], g[3], g[4]), (3.0, 4.0, 8.0, 9.0));
    }

    /// The "Main colour" setting is offered exactly where changing it changes what is drawn.
    #[test]
    fn main_colour_is_offered_where_it_is_used() {
        use crate::data::*;
        let (ca, cb) = (Color32::from_rgb(1, 2, 3), Color32::from_rgb(201, 202, 203));
        let mut found: Vec<&str> = vec!["tpo"]; // its histogram is filled with the layer colour by the chart
        for sym in ["XAUUSD", "USDJPY"] {
            for tf in [Timeframe::M5, Timeframe::H1, Timeframe::D1] {
                let inst = instruments().into_iter().find(|i| i.cfd == sym).unwrap();
                let md = demo_data(&inst, tf, 400, 1_794_000_000);
                let map = PriceMap::detect(inst.inverse, md.fut.last().unwrap().c, md.cfd.last().unwrap().c);
                let md = MarketData { map, ..md };
                let aligned = align_futures(&md.cfd, &md.fut, tf, map);
                let basis = basis_series(&md.cfd, &aligned, 30);
                let clusters = build_clusters(&md, &aligned, &basis, tf, cluster_step(&md.cfd, 0.0, 16.0));
                let levels = vec![(md.cfd[0].c, "Call wall".to_string(), Color32::WHITE)];
                let ctx = Ctx { bars: &md.cfd, fut: &aligned, basis: &basis, clusters: &clusters, trades: &md.trades, map, step_secs: tf.secs(), fine: &md.fine, gamma_levels: &levels, source: 0 };
                let colours = |o: &Output| -> Vec<Color32> {
                    let mut v: Vec<Color32> = Vec::new();
                    for l in o.lines.iter() {
                        // a line coloured bar by bar never shows its own colour
                        match &l.colors {
                            Some(c) => v.extend(c.iter().cloned()),
                            None => v.push(l.color),
                        }
                    }
                    v.extend(o.markers.iter().map(|m| m.color));
                    v.extend(o.levels.iter().map(|l| l.color));
                    v.extend(o.fills.iter().map(|f| f.2));
                    v
                };
                for d in DEFS {
                    // every choice of every setting, one at a time
                    let base: Vec<f64> = d.params.iter().map(|p| p.1).collect();
                    let mut sets = vec![base.clone()];
                    for k in 0..base.len() {
                        for alt in [0.0, 1.0, 2.0, 3.0] {
                            let mut q = base.clone();
                            q[k] = alt;
                            sets.push(q);
                        }
                    }
                    for q in sets {
                        if colours(&compute(d.id, &q, ca, &ctx)) != colours(&compute(d.id, &q, cb, &ctx)) && !found.contains(&d.id) {
                            found.push(d.id);
                        }
                    }
                }
            }
        }
        let listed: Vec<&str> = DEFS.iter().map(|d| d.id).filter(|id| uses_main_colour(id)).collect();
        let mut found_sorted: Vec<&str> = DEFS.iter().map(|d| d.id).filter(|id| found.contains(id)).collect();
        found_sorted.dedup();
        assert_eq!(listed, found_sorted, "uses_main_colour() is out of step with compute()");
    }
}
