//! rdrflow terminal: application state, data flow and the frame loop. The chart is always the
//! CFD the person trades; volume, delta, profiles, footprint and the tape come from the matching
//! CME future and are moved onto the CFD price scale (see `data::PriceMap` / `basis_series`).

use crate::data::*;
use crate::feeds::{CfdSource, FeedMsg, FutPack, FutSource, Hub};
use crate::indicators::{self as ind, Category};
use crate::options::{self, Chain, ChainFetcher, ChainMsg, Exposure};
use crate::rithmic::{RBar, RithmicClient, RithmicConfig, RithmicEvent};
use crate::theme;
use crate::trade::{PaperAccount, Side};
use egui::Color32;
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChartType {
    Candles,
    Bars,
    Line,
    Heikin,
    Footprint,
}

impl ChartType {
    pub const ALL: [ChartType; 5] = [ChartType::Candles, ChartType::Bars, ChartType::Line, ChartType::Heikin, ChartType::Footprint];
    pub fn label(self) -> &'static str {
        match self {
            ChartType::Candles => "Candles",
            ChartType::Bars => "Bars",
            ChartType::Line => "Line",
            ChartType::Heikin => "Heikin Ashi",
            ChartType::Footprint => "Footprint",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Cursor,
    Trend,
    Ray,
    HLine,
    VLine,
    Rect,
    Fib,
    Measure,
    Text,
    /// A planned trade: entry, target and stop with the risk to reward.
    Long,
    Short,
    /// Volume profile of the bars between two moments.
    VolRange,
    /// Volume-weighted average price counted from one chosen bar.
    Avwap,
}

impl Tool {
    pub fn key(self) -> &'static str {
        match self {
            Tool::Cursor => "cursor",
            Tool::Trend => "trend",
            Tool::Ray => "ray",
            Tool::HLine => "hline",
            Tool::VLine => "vline",
            Tool::Rect => "rect",
            Tool::Fib => "fib",
            Tool::Measure => "measure",
            Tool::Text => "text",
            Tool::Long => "long",
            Tool::Short => "short",
            Tool::VolRange => "volrange",
            Tool::Avwap => "avwap",
        }
    }
    pub fn from_key(s: &str) -> Option<Tool> {
        [Tool::Trend, Tool::Ray, Tool::HLine, Tool::VLine, Tool::Rect, Tool::Fib, Tool::Measure, Tool::Text, Tool::Long, Tool::Short, Tool::VolRange, Tool::Avwap].into_iter().find(|t| t.key() == s)
    }
}

/// A drawing, anchored in time (unix seconds) and price so it survives timeframe changes.
#[derive(Clone, Debug)]
pub struct Drawing {
    pub sym: String,
    pub tool: Tool,
    pub a: (f64, f64),
    pub b: (f64, f64),
    pub text: String,
    /// None: the theme's accent.
    pub color: Option<Color32>,
    pub width: f32,
    pub dashed: bool,
    /// Levels and look of a Fibonacci retracement (unused by the other tools).
    pub fib: FibCfg,
    /// Stop price of a planned trade (entry is `a`, target is `b`).
    pub c: f64,
    /// Tell when the price crosses this line (trend line, ray, level); it fires once.
    pub alert: bool,
    /// Which side of the line the price was on when last looked at (not saved).
    pub alert_side: Option<bool>,
    /// The alert is kept but switched off for now.
    pub alert_paused: bool,
}

impl Drawing {
    pub fn new(sym: &str, tool: Tool, a: (f64, f64), b: (f64, f64)) -> Drawing {
        Drawing { sym: sym.to_string(), tool, a, b, text: String::new(), color: None, width: 1.5, dashed: false, fib: FibCfg::default(), c: f64::NAN, alert: false, alert_side: None, alert_paused: false }
    }
    pub fn tool_name(&self) -> &'static str {
        match self.tool {
            Tool::Trend => "Trend line",
            Tool::Ray => "Ray",
            Tool::HLine => "Horizontal level",
            Tool::VLine => "Vertical line",
            Tool::Rect => "Zone",
            Tool::Fib => "Fibonacci retracement",
            Tool::Measure => "Measure",
            Tool::Text => "Note",
            Tool::Long => "Long position",
            Tool::Short => "Short position",
            Tool::VolRange => "Volume profile of a range",
            Tool::Avwap => "Anchored VWAP",
            Tool::Cursor => "",
        }
    }
    /// Whether the two anchor points can be dragged separately.
    pub fn has_handles(&self) -> bool {
        matches!(self.tool, Tool::Trend | Tool::Ray | Tool::Rect | Tool::Fib | Tool::Long | Tool::Short | Tool::VolRange)
    }
}

/// What a drag on the chart is doing to the selected drawing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DragMode {
    None,
    Move,
    HandleA,
    HandleB,
    /// The stop of a long / short position tool.
    HandleC,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dock {
    Watch,
    Trade,
    Options,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OptSource {
    Delayed,
    Demo,
}

/// What a tab shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TabKind {
    Chart,
    /// Time & sales of the future, on the CFD price scale.
    Tape,
    /// Depth of market of the future.
    Dom,
}

impl TabKind {
    pub fn key(self) -> &'static str {
        match self {
            TabKind::Chart => "chart",
            TabKind::Tape => "tape",
            TabKind::Dom => "dom",
        }
    }
    pub fn from_key(s: &str) -> TabKind {
        match s {
            "tape" => TabKind::Tape,
            "dom" => TabKind::Dom,
            _ => TabKind::Chart,
        }
    }
}

/// Everything received live for one futures contract. It belongs to the connection, not to a
/// chart, so it survives tab, symbol and timeframe changes.
#[derive(Default)]
pub struct LiveFut {
    /// Prints with a known aggressor (raw futures prices).
    pub trades: Vec<Trade>,
    /// Prints removed from the front of `trades` so far: a chart remembers how far it has read
    /// as `dropped + index`, which stays right when old prints are let go.
    pub dropped: usize,
    /// One-minute bars of every print, including those without an aggressor.
    pub m1: Vec<Bar>,
    pub unknown_side: u64,
    /// Order book: price in ticks → size.
    pub bids: std::collections::BTreeMap<i64, f64>,
    pub asks: std::collections::BTreeMap<i64, f64>,
    /// Traded since connecting, per price in ticks: (sold, bought).
    pub vap: std::collections::BTreeMap<i64, (f64, f64)>,
    pub tick: f64,
    pub last: f64,
    pub book_seen: bool,
}

/// Keeps a chart's own list of prints bounded: the oldest go, and the footprint is told from
/// which moment the list is still whole.
pub fn trim_tape(md: &mut MarketData) {
    const MOST: usize = 500_000;
    if md.trades.len() > MOST {
        md.trades.drain(..100_000);
        if let (Some(from), Some(first)) = (md.tape_from, md.trades.first()) {
            md.tape_from = Some(from.max(first.t + 1));
        }
    }
}

#[derive(Clone)]
pub struct FutCache {
    pub bars: Vec<Bar>,
    pub fine: Vec<Bar>,
    pub symbol: String,
    pub note: String,
    pub volume_real: bool,
}

#[derive(Clone)]
pub struct LayerCfg {
    pub id: &'static str,
    pub params: Vec<f64>,
    pub color: Color32,
    pub visible: bool,
    /// Price source (index into `indicators::SOURCES`).
    pub source: u8,
    /// Per-plot overrides, in the order the indicator outputs its lines.
    pub styles: Vec<LineStyle>,
}

impl LayerCfg {
    pub fn new(id: &'static str, color: Color32) -> LayerCfg {
        LayerCfg { id, params: ind::def(id).params.iter().map(|p| p.1).collect(), color, visible: true, source: 0, styles: Vec::new() }
    }
}

/// What the person changed about one plot of an indicator.
#[derive(Clone, Default, PartialEq)]
pub struct LineStyle {
    pub color: Option<Color32>,
    pub width: Option<f32>,
    pub hidden: bool,
}

/// What a chart keeps for itself besides its indicators.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct ChartOpts {
    /// The trading sessions are on this chart; `sess_hidden`: in its list, but not drawn.
    pub sessions: bool,
    pub sess_hidden: bool,
    /// Link group, 0 = none: the charts of one group change symbol together.
    pub link: u8,
}

impl ChartOpts {
    fn to_json(self) -> serde_json::Value {
        serde_json::json!({"sessions": self.sessions, "sessions_hidden": self.sess_hidden, "link": self.link})
    }
    fn from_json(v: &serde_json::Value) -> ChartOpts {
        ChartOpts { sessions: v["sessions"].as_bool().unwrap_or(false), sess_hidden: v["sessions_hidden"].as_bool().unwrap_or(false), link: v["link"].as_u64().unwrap_or(0).min(3) as u8 }
    }
}

/// One workspace tab: its own instrument, timeframe, chart type and layers.
#[derive(Clone)]
pub struct Tab {
    pub kind: TabKind,
    pub sym: usize,
    pub tf: Timeframe,
    pub chart_type: ChartType,
    pub layers: Vec<LayerCfg>,
    pub bar_w: f32,
    /// The other charts of the tab's window, in their order (the tab's own chart left out).
    pub split: Vec<Tab>,
    /// Index into `LAYOUTS`.
    pub layout: usize,
    pub split_ab: (f32, f32),
    /// Place of the tab's own (active) chart among the charts of its window.
    pub focus_at: usize,
    pub bar_mode: crate::data::BarMode,
    pub opts: ChartOpts,
}

impl Tab {
    /// One chart with nothing beside it.
    pub fn one(kind: TabKind, sym: usize, tf: Timeframe, chart_type: ChartType, layers: Vec<LayerCfg>, bar_w: f32) -> Tab {
        Tab { kind, sym, tf, chart_type, layers, bar_w, split: Vec::new(), layout: 0, split_ab: (0.5, 0.5), focus_at: 0, bar_mode: crate::data::BarMode::Time, opts: ChartOpts::default() }
    }

    /// Reads a tab of the workspace file, with the other charts of its window.
    fn from_json(insts: &[Instrument], t: &serde_json::Value, nested: bool) -> Tab {
        let mut tab = Tab::one(
            TabKind::from_key(t["kind"].as_str().unwrap_or("chart")),
            t["symbol"].as_str().and_then(|s| insts.iter().position(|i| i.cfd == s)).unwrap_or(0),
            t["tf"].as_str().and_then(Timeframe::from_label).unwrap_or(Timeframe::H1),
            t["chart"].as_str().and_then(|s| ChartType::ALL.into_iter().find(|c| c.label() == s)).unwrap_or(ChartType::Candles),
            layers_from_json(&t["layers"]).unwrap_or_else(default_layers),
            t["bar_w"].as_f64().unwrap_or(9.0) as f32,
        );
        tab.opts = ChartOpts::from_json(&t["opts"]);
        tab.bar_mode = crate::data::BarMode::make(t["bars"]["kind"].as_u64().unwrap_or(0) as usize, t["bars"]["size"].as_f64().unwrap_or(0.0));
        if !nested {
            if let Some(list) = t["split"].as_array() {
                tab.split = list.iter().take(MAX_PANES - 1).map(|c| Tab::from_json(insts, c, true)).collect();
            }
            tab.layout = t["layout"].as_str().and_then(|k| LAYOUTS.iter().position(|l| l.0 == k)).unwrap_or(0);
            tab.split_ab = (t["split_ab"][0].as_f64().unwrap_or(0.5) as f32, t["split_ab"][1].as_f64().unwrap_or(0.5) as f32);
            tab.focus_at = t["focus"].as_u64().unwrap_or(0) as usize;
        }
        tab
    }
}

/// The choice in the "new tab" dialog.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NewKind {
    Candles,
    Footprint,
    Tape,
    Dom,
}

pub struct Active {
    pub id: &'static str,
    pub params: Vec<f64>,
    pub color: Color32,
    pub visible: bool,
    pub source: u8,
    pub styles: Vec<LineStyle>,
    /// Names of the plots of the last computation (for the settings window).
    pub plot_names: Vec<String>,
    pub out: ind::Output,
}

impl Active {
    pub fn from_cfg(l: LayerCfg) -> Active {
        Active { id: l.id, params: l.params, color: l.color, visible: l.visible, source: l.source, styles: l.styles, plot_names: Vec::new(), out: Default::default() }
    }
    pub fn cfg(&self) -> LayerCfg {
        LayerCfg { id: self.id, params: self.params.clone(), color: self.color, visible: self.visible, source: self.source, styles: self.styles.clone() }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Link {
    Off,
    Connecting(String),
    On(String),
    Failed(String),
}

impl Link {
    pub fn text(&self) -> String {
        match self {
            Link::Off => "Not connected".into(),
            Link::Connecting(s) | Link::On(s) => s.clone(),
            Link::Failed(s) => format!("Failed: {}", s),
        }
    }
    pub fn is_on(&self) -> bool {
        matches!(self, Link::On(_))
    }
}

pub struct RithmicUi {
    pub url: String,
    pub system: String,
    pub systems: Vec<String>,
    pub user: String,
    pub password: String,
    pub link: Link,
    pub client: Option<RithmicClient>,
    pub plants: u8,
    /// Front-month contract per futures root, as the server reports it.
    pub front: HashMap<String, String>,
    /// Request waiting for a front-month answer: (root, generation).
    pub waiting_front: Option<(String, u64)>,
    pub systems_rx: Option<std::sync::mpsc::Receiver<Result<Vec<String>, String>>>,
    /// Contracts with a live subscription (symbol, exchange); they stay subscribed across tabs.
    pub subscribed: Vec<(String, String)>,
}

pub struct OandaUi {
    pub token: String,
    /// Live account hosts instead of the practice ones.
    pub live: bool,
    pub link: Link,
    pub stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

pub struct AllTickUi {
    pub token: String,
    pub link: Link,
    pub stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub subs: Option<std::sync::mpsc::Sender<Vec<(&'static str, String)>>>,
    /// Symbols the stream was last asked for.
    pub wanted: Vec<&'static str>,
}

pub struct ExnessUi {
    pub key_id: String,
    pub private_key: String,
    pub account: String,
    pub gateway: String,
    pub link: Link,
    pub stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub creds: Option<crate::exness::Creds>,
    pub access_point: Option<String>,
    /// Our CFD → the account's own instrument name.
    pub symbols: Vec<(&'static str, String)>,
    /// The account as the broker last reported it.
    pub snap: Option<crate::exness::Snapshot>,
    pub snap_err: Option<String>,
    pub snap_busy: bool,
    /// The account read in flight started before the last change finished: its answer is dropped.
    pub snap_skip: bool,
    pub snap_at: Option<std::time::Instant>,
    /// An order or a close is on its way.
    pub order_busy: bool,
    /// What the broker said about the last order: (text, is an error).
    pub last_result: Option<(String, bool)>,
    /// Positions whose stop the terminal moves at the broker (breakeven, trailing).
    pub auto: crate::exness::AutoStops,
    /// The change on its way is such a move, not something the person did.
    pub auto_sent: bool,
    /// No automatic move before this moment.
    pub auto_pause: Option<Instant>,
}

/// Which logins the person asked to keep on this computer.
#[derive(Clone, Copy, Default)]
pub struct Remember {
    pub rithmic: bool,
    pub alltick: bool,
    pub oanda: bool,
    pub exness: bool,
}

/// What a key can be bound to, in the order of `App::hotkeys`.
pub const HOTKEY_ACTIONS: [&str; 4] = ["Buy at market", "Sell at market", "Close the symbol's positions", "Cancel the symbol's orders"];

/// A key with its modifiers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hotkey {
    pub key: egui::Key,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Hotkey {
    pub fn label(&self) -> String {
        format!("{}{}{}{}", if self.ctrl { "Ctrl+" } else { "" }, if self.shift { "Shift+" } else { "" }, if self.alt { "Alt+" } else { "" }, self.key.name())
    }
    pub fn parse(s: &str) -> Option<Hotkey> {
        let mut h = Hotkey { key: egui::Key::A, ctrl: false, shift: false, alt: false };
        let mut parts: Vec<&str> = s.split('+').collect();
        // the key itself may be "+"
        let name = if s.ends_with('+') { "+" } else { parts.pop()? };
        for m in parts.iter().filter(|m| !m.is_empty()) {
            match *m {
                "Ctrl" => h.ctrl = true,
                "Shift" => h.shift = true,
                "Alt" => h.alt = true,
                _ => return None,
            }
        }
        h.key = egui::Key::from_name(name)?;
        Some(h)
    }
}

/// Which open position a chart line belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PosKey {
    Paper(u64),
    Exness(String),
}

/// A trade level on the chart that can be dragged.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TradeLine {
    Sl(PosKey),
    Tp(PosKey),
    /// A waiting limit / stop order.
    Order(PosKey),
    /// The price, stop and target typed into the ticket for the next order.
    TicketPx,
    TicketSl,
    TicketTp,
}

/// "Close this broker position?" asked on the chart (only while order confirmations are on).
#[derive(Clone, Debug)]
pub struct TradeAsk {
    pub key: PosKey,
    pub text: String,
    /// Where on the chart the question is shown.
    pub price: f64,
}

/// A price typed into the ticket: empty means "none".
pub fn parse_px(s: &str) -> Result<Option<f64>, ()> {
    let s = s.trim().replace(',', "").replace(' ', "");
    if s.is_empty() {
        Ok(None)
    } else {
        s.parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0).map(Some).ok_or(())
    }
}

/// An order the person asked for and has not confirmed yet.
#[derive(Clone, Debug)]
pub struct PendingOrder {
    pub side: Side,
    pub symbol: String,
    pub lots: f64,
    /// `None` is a market order; a price makes it a limit or a stop.
    pub price: Option<f64>,
    pub stop: bool,
    pub sl: Option<f64>,
    pub tp: Option<f64>,
    /// Breakeven and trailing from the exit template (paper account).
    pub rule: Option<crate::trade::ExitRule>,
}

pub struct Ticket {
    pub lots: f64,
    pub sl: String,
    pub tp: String,
    /// Trade on the connected Exness account instead of the paper one. Never saved: every
    /// start begins on paper.
    pub live: bool,
    pub confirm: Option<PendingOrder>,
    /// The broker position waiting for a "close it" confirmation.
    pub close_confirm: Option<PosKey>,
    /// Price of a limit / stop order; empty means "at market".
    pub price: String,
    /// How the stop and target fields are typed.
    pub unit: crate::trade::LevelUnit,
    /// Ask before a new order or a close goes to the broker. Moving a stop, a target or a
    /// waiting order on the chart never asks.
    pub confirm_orders: bool,
    /// A partial close being typed: which position and how many lots.
    pub part: Option<(PosKey, f64)>,
    /// The exit template new orders take their stop, target and stop rules from.
    pub tpl: Option<usize>,
    pub tpl_edit: bool,
}

pub struct App {
    pub tabs: Vec<Tab>,
    pub tab: usize,
    pub tab_kind: TabKind,
    pub new_tab_open: bool,
    pub new_kind: NewKind,
    pub new_q: String,
    pub new_focus: bool,
    pub insts: Vec<Instrument>,
    pub sel: usize,
    pub tf: Timeframe,
    pub chart_type: ChartType,
    pub cfd_src: CfdSource,
    pub fut_src: FutSource,
    pub opt_src: OptSource,
    pub md: MarketData,
    pub aligned: Vec<Option<Bar>>,
    pub basis: Vec<f64>,
    pub clusters: Vec<Option<Cluster>>,
    pub gen: u64,
    pub key: String,
    pub cfd_loading: bool,
    pub fut_loading: bool,
    pub cfd_err: Option<String>,
    pub fut_err: Option<String>,
    pub last_refresh: Instant,
    pub hub: Hub,
    pub chain_fetcher: ChainFetcher,
    pub chain: Option<Chain>,
    pub expo: Option<Exposure>,
    pub gex_days: f64,
    /// CFD price per unit of the options product's price, fixed for the loaded chain:
    /// (options root, CFD symbol, ratio). Gamma levels are strikes times this ratio.
    pub gex_ratio: Option<(String, &'static str, f64)>,
    pub chain_status: String,
    pub chain_loading: bool,
    pub actives: Vec<Active>,
    pub dirty: bool,
    /// Older history asked for by scrolling back.
    pub older: Older,
    // view
    pub right_edge: f64,
    pub bar_w: f32,
    pub auto_y: bool,
    pub y_lo: f64,
    pub y_hi: f64,
    // drawings
    pub tool: Tool,
    pub drawings: Vec<Drawing>,
    pub sel_draw: Option<usize>,
    pub drag_from: Option<(f64, f64)>,
    pub magnet: bool,
    /// The indicator list in the chart corner is folded away.
    pub legend_hidden: bool,
    pub lock_draw: bool,
    pub hide_draw: bool,
    pub text_edit: Option<usize>,
    pub drag_mode: DragMode,
    /// Drawing whose settings window is open.
    pub draw_edit: Option<usize>,
    pub hover_draw: Option<usize>,
    pub chart_rect: egui::Rect,
    // panels and dialogs
    pub dock: Option<Dock>,
    pub ind_dialog: bool,
    pub ind_search: String,
    pub ind_cat: Option<Category>,
    pub edit_ind: Option<usize>,
    pub search_open: bool,
    pub search_q: String,
    pub search_focus: bool,
    pub about: bool,
    pub fullscreen: bool,
    // connections and trading
    pub rith: RithmicUi,
    /// Candles at the end of the chart made from the live future (the CFD source lags).
    pub cfd_tail: usize,
    pub oanda: OandaUi,
    pub alltick: AllTickUi,
    pub exness: ExnessUi,
    pub remember: Remember,
    /// Live futures data per contract symbol.
    pub fut_live: HashMap<String, LiveFut>,
    /// Futures history of the current chart as the feed returned it (live bars are merged on top).
    pub fut_hist: Vec<Bar>,
    pub tick_hist: Vec<Trade>,
    /// Binance: the moment the bars in `fut_hist` were read; live prints after it are added on top.
    pub live_from: i64,
    /// Binance: bars that begin after this moment have every print in `tick_hist`.
    pub hist_from: Option<i64>,
    /// Binance: how many live prints this chart has taken in (see `LiveFut::dropped`).
    pub live_pos: usize,
    /// Series already loaded this session, so going back to a tab shows them at once.
    pub cfd_cache: HashMap<(usize, Timeframe, CfdSource), (Vec<Bar>, String)>,
    pub fut_cache: HashMap<(usize, Timeframe), FutCache>,
    /// What `md` currently holds.
    pub md_for: Option<(usize, Timeframe, CfdSource, FutSource)>,
    /// Live bid / ask per CFD from the broker stream.
    pub live: HashMap<&'static str, LiveQuote>,
    pub paper: PaperAccount,
    pub ticket: Ticket,
    pub exit_tpls: Vec<crate::trade::ExitTemplate>,
    /// Limits on the person's own trading, and each account's day under them.
    pub risk: crate::trade::RiskLimits,
    pub risk_days: HashMap<String, crate::trade::RiskDay>,
    /// A trade level being dragged on the chart: which one and where it is now.
    pub trade_drag: Option<(TradeLine, f64)>,
    pub trade_ask: Option<TradeAsk>,
    /// Where the "+" order button of the chart was last shown.
    pub plus_y: Option<f32>,
    pub quotes: HashMap<&'static str, (f64, f64)>,
    /// Price alerts waiting to be reached, and the ones reached but not yet clicked away.
    pub alerts: Vec<Alert>,
    /// Alerts on indicator lines: (symbol, indicator, the bar it last fired on).
    pub ind_alerts: Vec<(String, String, i64)>,
    /// Keys the person bound to trading actions (see `HOTKEY_ACTIONS`); none by default.
    pub hotkeys: [Option<Hotkey>; 4],
    /// The action waiting for its key to be pressed.
    pub hotkey_capture: Option<usize>,
    chart_alert_at: Instant,
    /// The Fibonacci settings a new retracement starts with.
    pub fib_default: FibCfg,
    /// How the footprint chart is drawn.
    pub fp: FpCfg,
    pub fp_open: bool,
    pub journal_open: bool,
    /// The waiting order being dragged along the DOM ladder.
    pub dom_drag: Option<PosKey>,
    pub tg: crate::telegram::Telegram,
    /// Places of the layout shown in windows of their own (for other monitors). Not saved.
    pub detached: Vec<usize>,
    /// For checking pictures: where to save what a window of its own shows.
    pub detach_shot: Option<String>,
    /// The look new drawings of each tool start with: colour, thickness, dashed.
    pub draw_styles: HashMap<String, (Option<Color32>, f32, bool)>,
    /// Saved sets of indicators.
    pub templates: Vec<(String, Vec<LayerCfg>)>,
    pub tpl_name: String,
    pub pending_style: Option<(String, (Option<Color32>, f32, bool))>,
    /// The economic calendar of the week.
    pub cal: crate::calendar::Calendar,
    pub news_open: bool,
    /// Events of the instrument marked on the chart.
    pub news_marks: bool,
    /// Lowest impact shown (index into `calendar::IMPACTS`).
    pub news_min: u8,
    /// What closes a bar of the chart in place: time, or range / volume / ticks / Renko.
    pub bar_mode: crate::data::BarMode,
    /// The time bars, kept aside while bars of another kind are shown.
    pub raw_cfd: Option<Vec<Bar>>,
    /// The size the bars were built with (shown when the size is automatic).
    pub bar_size_used: f64,
    /// Boxes of the Tokyo, London and New York sessions on intraday charts.
    /// Sessions and link group of the chart in place.
    pub opts: ChartOpts,
    /// Which of the sessions are drawn: Sydney, Tokyo, London, New York.
    pub sess_on: [bool; 4],
    /// The tape: one row an order (prints of one side in one second joined), and per symbol the
    /// smallest row shown and the size a row counts as large from (0 = chosen by the terminal).
    pub tape_merge: bool,
    /// Timeframes and indicators the person keeps as buttons on the toolbar.
    pub tf_pins: Vec<Timeframe>,
    pub ind_pins: Vec<String>,
    /// The settings window and the section it shows.
    pub settings: Option<usize>,
    /// Where the chart was right-clicked (time, price): what its menu acts on.
    pub ctx_pt: Option<(f64, f64)>,
    /// Build checks only: the list to show open in a screenshot.
    pub shot_open: Option<String>,
    /// For one pass over the charts' alerts: the symbols already looked at, and whether a
    /// drawing is being dragged on any chart.
    alert_syms: Vec<&'static str>,
    alert_drag: bool,
    /// The "go to a date" box of the replay, while it is open: what is typed in it.
    pub replay_goto: Option<String>,
    /// Looks at the order book of the last seconds, for the DOM's "added / pulled" columns:
    /// (when, future, bids, asks).
    pub dom_snaps: std::collections::VecDeque<(Instant, String, std::collections::BTreeMap<i64, f64>, std::collections::BTreeMap<i64, f64>)>,
    pub tape_set: HashMap<String, [f64; 2]>,
    /// Crypto takes its volume from Binance (open around the clock) instead of the CME future.
    pub crypto_binance: bool,
    /// The Binance live stream: its stop switch and what it says about itself.
    pub bin_stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub bin_link: Link,
    /// New Binance prints wait to be put on the charts (a few times a second, not per print).
    bin_dirty: bool,
    bin_at: Instant,
    /// Index into `LAYOUTS`: how the charts of the window are arranged.
    pub layout: usize,
    /// Places of the two dividers of the layout, 0–1.
    pub split_ab: (f32, f32),
    pub sync_symbol: bool,
    pub sync_tf: bool,
    pub sync_cross: bool,
    pub sync_time: bool,
    /// The active chart alone, the others hidden for a while (Alt+Enter).
    pub pane_max: bool,
    /// Crosshair of this frame and of the one before: (time, price, symbol, chart).
    pub xhair: Option<(f64, f64, usize, usize)>,
    pub xhair_prev: Option<(f64, f64, usize, usize)>,
    /// Charts dropped when a layout with fewer charts was chosen; they come back first.
    parked: Vec<Tab>,
    /// Time at the right edge of the active chart when the charts were last lined up.
    pub sync_edge: f64,
    /// The charts of a split window, by place on screen. The one the toolbar and the panels act
    /// on lives in this struct's own fields, so its place holds `None`.
    pub panes: Vec<Option<ChartPane>>,
    pub focus: usize,
    /// Another pane's state is swapped in right now (drawing it, or handling its data).
    pub pane_bg: bool,
    panes_arg: usize,
    /// Charts of the split window saved last time, still to be opened.
    panes_restore: Vec<Tab>,
    /// Where the active chart goes once those are open.
    restore_focus: usize,
    pub alert_fired: Vec<String>,
    /// The next click on the chart sets an alert at that price.
    pub alert_arm: bool,
    alert_ring: bool,
    /// The loaded history played again bar by bar.
    pub replay: Option<Replay>,
    /// Paper ids below this were given before the replay began: they are not filled by it.
    replay_mark: Option<u64>,
    reload_after_replay: bool,
    replay_arg: bool,
    /// `--binlive`: a screenshot run waits for the Binance live stream.
    bin_shot: bool,
    /// Looks at the order book of each future, taken while the terminal runs (the depth heatmap).
    pub book_hist: HashMap<String, Vec<BookSnap>>,
    book_snap_at: i64,
    /// Futures whose kept order book was read from disk already.
    book_loaded: std::collections::HashSet<String>,
    /// Looks at the book not yet written to disk, per future.
    book_unsaved: HashMap<String, Vec<u8>>,
    pub light: bool,
    pub toast: Option<(String, Instant, bool)>,
    pub want_shot: bool,
    // screenshot mode (used by the build checks)
    shot_path: Option<std::path::PathBuf>,
    pub frame: u32,
    shot_requested: bool,
    last_save: Instant,
}

pub const DEFAULT_LAYERS: [&str; 4] = ["vwap", "sessionvp", "gexlevels", "clusterstat"];
pub const RITHMIC_TEST_URL: &str = "wss://rituz00100.rithmic.com:443";

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, shot_path: Option<std::path::PathBuf>) -> Self {
        let args: Vec<String> = std::env::args().collect();
        let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
        let flag = |name: &str| args.iter().any(|a| a == name);
        let ws = if flag("--fresh") { serde_json::Value::Null } else { load_workspace() };
        crate::fmt::set_tz(match &ws["tz"] {
            serde_json::Value::String(s) if s == "local" => crate::fmt::TZ_LOCAL,
            v => v.as_i64().unwrap_or(0) as i32,
        });
        let light = flag("--light") || (!flag("--dark") && ws["light"].as_bool().unwrap_or(false));
        theme::install(&cc.egui_ctx, light);

        let insts = instruments();
        let sel = ws["symbol"].as_str().and_then(|s| insts.iter().position(|i| i.cfd == s)).unwrap_or(0);
        let mut app = App {
            tabs: Vec::new(),
            tab: 0,
            tab_kind: TabKind::Chart,
            new_tab_open: false,
            new_kind: NewKind::Candles,
            new_q: String::new(),
            new_focus: false,
            sel,
            tf: ws["tf"].as_str().and_then(Timeframe::from_label).unwrap_or(Timeframe::H1),
            chart_type: ws["chart"].as_str().and_then(|s| ChartType::ALL.into_iter().find(|c| c.label() == s)).unwrap_or(ChartType::Candles),
            cfd_src: ws["cfd_src"].as_str().and_then(CfdSource::from_key).unwrap_or(CfdSource::Dukascopy),
            fut_src: ws["fut_src"].as_str().and_then(FutSource::from_key).unwrap_or(FutSource::Delayed),
            opt_src: if ws["opt_src"].as_str() == Some("demo") { OptSource::Demo } else { OptSource::Delayed },
            md: MarketData::default(),
            aligned: Vec::new(),
            basis: Vec::new(),
            clusters: Vec::new(),
            gen: 0,
            key: String::new(),
            cfd_loading: false,
            fut_loading: false,
            cfd_err: None,
            fut_err: None,
            last_refresh: Instant::now(),
            hub: Hub::default(),
            chain_fetcher: ChainFetcher::default(),
            chain: None,
            expo: None,
            gex_days: ws["gex_days"].as_f64().unwrap_or(30.0),
            gex_ratio: None,
            chain_status: String::new(),
            chain_loading: false,
            actives: Vec::new(),
            dirty: true,
            older: Older::default(),
            right_edge: 0.0,
            bar_w: 9.0,
            auto_y: true,
            y_lo: 0.0,
            y_hi: 1.0,
            tool: Tool::Cursor,
            drawings: Vec::new(),
            sel_draw: None,
            drag_from: None,
            magnet: ws["magnet"].as_bool().unwrap_or(false),
            legend_hidden: ws["legend_hidden"].as_bool().unwrap_or(false),
            alerts: Vec::new(),
            ind_alerts: ws["ind_alerts"].as_array().map(|a| a.iter().filter_map(|x| Some((x[0].as_str()?.to_string(), x[1].as_str()?.to_string(), if x[2].as_bool() == Some(false) { IND_ALERT_OFF } else { 0 }))).collect()).unwrap_or_default(),
            chart_alert_at: Instant::now(),
            hotkeys: std::array::from_fn(|k| ws["hotkeys"][k].as_str().and_then(Hotkey::parse)),
            hotkey_capture: None,
            fib_default: FibCfg::from_json(&ws["fib_default"]).unwrap_or_default(),
            fp: FpCfg::from_json(&ws["footprint"]),
            fp_open: false,
            journal_open: flag("--journal"),
            dom_drag: None,
            detach_shot: arg("--detachshot").map(|s| s.to_string()),
            tg: crate::telegram::Telegram::new(ws["telegram"]["chat"].as_str().unwrap_or("").to_string(), ws["telegram"]["on"].as_bool().unwrap_or(false), ws["telegram"]["remember"].as_bool().unwrap_or(false)),
            detached: arg("--detach").and_then(|k| k.parse::<usize>().ok()).into_iter().collect(),
            draw_styles: ws["draw_styles"]
                .as_object()
                .map(|m| {
                    m.iter()
                        .map(|(k, v)| {
                            let g = |i: usize| v["color"][i].as_u64().unwrap_or(255) as u8;
                            (k.clone(), (v["color"].is_array().then(|| Color32::from_rgb(g(0), g(1), g(2))), v["width"].as_f64().unwrap_or(1.5) as f32, v["dashed"].as_bool().unwrap_or(false)))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            templates: ws["templates"].as_array().map(|l| l.iter().filter_map(|t| Some((t["name"].as_str()?.to_string(), layers_from_json(&t["layers"])?))).collect()).unwrap_or_default(),
            tpl_name: String::new(),
            pending_style: None,
            cal: Default::default(),
            news_open: flag("--news"),
            news_marks: ws["news"]["marks"].as_bool().unwrap_or(true),
            news_min: ws["news"]["min"].as_u64().unwrap_or(2).min(3) as u8,
            bar_mode: crate::data::BarMode::Time,
            raw_cfd: None,
            bar_size_used: 0.0,
            opts: ChartOpts::default(),
            tape_merge: ws["tape_merge"].as_bool().unwrap_or(true),
            tf_pins: ws["tf_pins"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().and_then(Timeframe::from_label)).collect()).unwrap_or_else(|| vec![Timeframe::M5, Timeframe::H1, Timeframe::D1]),
            ind_pins: ws["ind_pins"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_else(|| vec!["volume".into(), "delta".into(), "sessionvp".into()]),
            settings: None,
            ctx_pt: None,
            shot_open: None,
            alert_syms: Vec::new(),
            alert_drag: false,
            replay_goto: None,
            dom_snaps: Default::default(),
            tape_set: ws["tape_set"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), [v[0].as_f64().unwrap_or(0.0).max(0.0), v[1].as_f64().unwrap_or(0.0).max(0.0)])).collect()).unwrap_or_default(),
            sess_on: {
                let mut on = [false, true, true, true];
                for (k, v) in ws["session_set"].as_array().into_iter().flatten().take(4).enumerate() {
                    on[k] = v.as_bool().unwrap_or(on[k]);
                }
                on
            },
            crypto_binance: ws["crypto_binance"].as_bool().unwrap_or(true),
            bin_stop: None,
            bin_link: Link::Off,
            bin_dirty: false,
            bin_at: Instant::now(),
            layout: ws["layout"].as_str().and_then(|k| LAYOUTS.iter().position(|l| l.0 == k)).unwrap_or(0),
            split_ab: (ws["split_ab"][0].as_f64().unwrap_or(0.5) as f32, ws["split_ab"][1].as_f64().unwrap_or(0.5) as f32),
            sync_symbol: ws["sync"]["symbol"].as_bool().unwrap_or(false),
            sync_tf: ws["sync"]["interval"].as_bool().unwrap_or(false),
            sync_cross: ws["sync"]["crosshair"].as_bool().unwrap_or(true),
            sync_time: ws["sync"]["time"].as_bool().unwrap_or(false),
            pane_max: false,
            xhair: None,
            xhair_prev: None,
            parked: Vec::new(),
            sync_edge: f64::NAN,
            panes: vec![None],
            focus: 0,
            pane_bg: false,
            panes_restore: Vec::new(),
            restore_focus: 0,
            panes_arg: arg("--panes").and_then(|n| n.parse::<usize>().ok()).unwrap_or(1),
            alert_fired: Vec::new(),
            alert_arm: false,
            alert_ring: false,
            replay: None,
            replay_arg: flag("--replay"),
            bin_shot: flag("--binlive"),
            replay_mark: None,
            reload_after_replay: false,
            book_hist: HashMap::new(),
            book_snap_at: 0,
            book_loaded: Default::default(),
            book_unsaved: HashMap::new(),
            lock_draw: ws["lock_draw"].as_bool().unwrap_or(false),
            hide_draw: ws["hide_draw"].as_bool().unwrap_or(false),
            text_edit: None,
            drag_mode: DragMode::None,
            draw_edit: None,
            hover_draw: None,
            chart_rect: egui::Rect::NOTHING,
            dock: Some(Dock::Watch),
            ind_dialog: false,
            ind_search: String::new(),
            ind_cat: None,
            edit_ind: None,
            search_open: false,
            search_q: String::new(),
            search_focus: false,
            about: false,
            fullscreen: false,
            cfd_tail: 0,
            rith: RithmicUi {
                url: ws["rithmic"]["url"].as_str().unwrap_or(RITHMIC_TEST_URL).to_string(),
                system: ws["rithmic"]["system"].as_str().unwrap_or("Rithmic Test").to_string(),
                systems: vec!["Rithmic Test".into()],
                user: ws["rithmic"]["user"].as_str().unwrap_or("").to_string(),
                password: std::env::var("RITHMIC_PASSWORD").unwrap_or_default(),
                link: Link::Off,
                client: None,
                plants: 0,
                front: HashMap::new(),
                waiting_front: None,
                systems_rx: None,
                subscribed: Vec::new(),
            },
            oanda: OandaUi { token: std::env::var("OANDA_TOKEN").unwrap_or_default(), live: ws["oanda_live"].as_bool().unwrap_or(false), link: Link::Off, stop: None },
            alltick: AllTickUi { token: std::env::var("ALLTICK_TOKEN").unwrap_or_default(), link: Link::Off, stop: None, subs: None, wanted: Vec::new() },
            exness: ExnessUi {
                key_id: ws["exness"]["key_id"].as_str().unwrap_or("").to_string(),
                private_key: String::new(),
                account: ws["exness"]["account"].as_str().unwrap_or("").to_string(),
                gateway: ws["exness"]["gateway"].as_str().unwrap_or("").to_string(),
                link: Link::Off,
                stop: None,
                creds: None,
                access_point: None,
                symbols: Vec::new(),
                snap: None,
                snap_err: None,
                snap_busy: false,
                snap_skip: false,
                snap_at: None,
                order_busy: false,
                last_result: None,
                auto: crate::exness::AutoStops::from_json(&ws["exness_auto"]),
                auto_sent: false,
                auto_pause: None,
            },
            remember: Remember { rithmic: ws["remember"]["rithmic"].as_bool().unwrap_or(false), alltick: ws["remember"]["alltick"].as_bool().unwrap_or(false), oanda: ws["remember"]["oanda"].as_bool().unwrap_or(false), exness: ws["remember"]["exness"].as_bool().unwrap_or(false) },
            fut_live: HashMap::new(),
            fut_hist: Vec::new(),
            tick_hist: Vec::new(),
            live_from: 0,
            hist_from: None,
            live_pos: 0,
            cfd_cache: HashMap::new(),
            fut_cache: HashMap::new(),
            md_for: None,
            live: HashMap::new(),
            paper: PaperAccount::default(),
            risk: crate::trade::RiskLimits::from_json(&ws["risk"]),
            risk_days: ws["risk_days"].as_object().map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), crate::trade::RiskDay::from_json(v)?))).collect()).unwrap_or_default(),
            exit_tpls: ws["exit_tpls"].as_array().map(|a| a.iter().filter_map(crate::trade::ExitTemplate::from_json).collect()).unwrap_or_default(),
            ticket: Ticket { lots: ws["lots"].as_f64().unwrap_or(0.10), sl: String::new(), tp: String::new(), live: false, confirm: None, close_confirm: None, price: String::new(), unit: crate::trade::LevelUnit::Price, confirm_orders: ws["confirm_orders"].as_bool().unwrap_or(true), part: None, tpl: ws["exit_tpl"].as_u64().map(|k| k as usize), tpl_edit: false },
            plus_y: None,
            trade_drag: None,
            trade_ask: None,
            quotes: HashMap::new(),
            light,
            toast: None,
            want_shot: false,
            insts,
            shot_path,
            frame: 0,
            shot_requested: false,
            last_save: Instant::now(),
        };
        if let Ok(u) = std::env::var("RITHMIC_USER") {
            app.rith.user = u;
        }
        // the paper account as it was left: balance, open positions, resting orders, closed trades
        match crate::trade::PaperAccount::from_json(&ws["paper"]) {
            Some(acc) => app.paper = acc,
            None => {
                if let Some(b) = ws["paper_balance"].as_f64() {
                    app.paper.balance = b;
                }
            }
        }
        // tabs (an older workspace file has one chart's settings at the top level)
        match ws["tabs"].as_array().filter(|a| !a.is_empty()) {
            Some(list) => {
                for t in list {
                    let tab = Tab::from_json(&app.insts, t, false);
                    app.tabs.push(tab);
                }
                app.tab = (ws["tab"].as_u64().unwrap_or(0) as usize).min(app.tabs.len() - 1);
                // a file written before each tab had its own window: that window belongs to the open tab
                if ws["tabs"][app.tab]["split"].is_null() {
                    if let Some(list) = ws["split"].as_array() {
                        let k = app.tab;
                        app.tabs[k].split = list.iter().take(MAX_PANES - 1).map(|c| Tab::from_json(&app.insts, c, true)).collect();
                        app.tabs[k].layout = app.layout;
                        app.tabs[k].split_ab = app.split_ab;
                    }
                }
                app.restore_tab_state();
            }
            None => {
                for l in layers_from_json(&ws["layers"]).unwrap_or_else(default_layers) {
                    app.actives.push(Active::from_cfg(l));
                }
            }
        }
        if let Some(list) = ws["drawings"].as_array() {
            for d in list {
                let (Some(tool), Some(sym)) = (d["tool"].as_str().and_then(Tool::from_key), d["sym"].as_str()) else { continue };
                let p = |k: &str| (d[k][0].as_f64().unwrap_or(0.0), d[k][1].as_f64().unwrap_or(0.0));
                let mut dr = Drawing::new(sym, tool, p("a"), p("b"));
                dr.text = d["text"].as_str().unwrap_or("").into();
                dr.width = d["width"].as_f64().unwrap_or(1.5) as f32;
                dr.dashed = d["dashed"].as_bool().unwrap_or(false);
                dr.c = d["c"].as_f64().unwrap_or(f64::NAN);
                dr.alert = d["alert"].as_bool().unwrap_or(false);
                dr.alert_paused = d["alert_paused"].as_bool().unwrap_or(false);
                if let Some(f) = FibCfg::from_json(&d["fib"]) {
                    dr.fib = f;
                }
                if let Some(c) = d["color"].as_array() {
                    let g = |k: usize| c.get(k).and_then(|x| x.as_u64()).unwrap_or(255) as u8;
                    dr.color = Some(Color32::from_rgb(g(0), g(1), g(2)));
                }
                app.drawings.push(dr);
            }
        }
        if let Some(list) = ws["alerts"].as_array() {
            for a in list {
                if let (Some(sym), Some(price)) = (a["sym"].as_str(), a["price"].as_f64()) {
                    app.alerts.push(Alert { sym: sym.to_string(), price, above: a["above"].as_bool().unwrap_or(true), on: a["on"].as_bool().unwrap_or(true) });
                }
            }
        }
        // start-up switches (used for checking pictures of each view)
        if flag("--demo") {
            app.cfd_src = CfdSource::Demo;
            app.fut_src = FutSource::Demo;
            app.opt_src = OptSource::Demo;
        }
        if let Some(s) = arg("--symbol") {
            if let Some(k) = app.insts.iter().position(|i| i.cfd == s) {
                app.sel = k;
            }
        }
        if let Some(p) = arg("--alert").and_then(|p| p.parse::<f64>().ok()) {
            let sym = app.insts[app.sel].cfd.to_string();
            app.alerts.push(Alert { sym, price: p, above: true, on: true });
        }
        if let Some(t) = arg("--tf").and_then(|t| Timeframe::from_label(&t)) {
            app.tf = t;
        }
        app.shot_open = arg("--open");
        if flag("--sessions") {
            app.opts.sessions = true;
        }
        if let Some(k) = arg("--settings").and_then(|k| k.parse::<usize>().ok()) {
            app.settings = Some(k.min(3));
        }
        if let Some(t) = arg("--dock") {
            app.dock = match t.as_str() {
                "watch" => Some(Dock::Watch),
                "trade" => Some(Dock::Trade),
                "options" => Some(Dock::Options),
                "connect" => {
                    app.settings = Some(1);
                    None
                }
                _ => None,
            };
        }
        if let Some(c) = arg("--chart") {
            if let Some(ct) = ChartType::ALL.into_iter().find(|x| x.label().to_lowercase().starts_with(&c.to_lowercase())) {
                app.chart_type = ct;
                if ct == ChartType::Footprint {
                    app.bar_w = app.bar_w.max(56.0);
                }
            }
        }
        if let Some(k) = arg("--layout").and_then(|k| LAYOUTS.iter().position(|l| l.0 == k)) {
            // a split window for checking pictures
            app.layout = k;
            app.panes_arg = LAYOUTS[k].1;
            if flag("--sync") {
                app.sync_symbol = true;
                app.sync_time = true;
            }
        }
        if let Some(k) = arg("--bars").and_then(|k| crate::data::BarMode::NAMES.iter().position(|n| n.eq_ignore_ascii_case(&k))) {
            app.bar_mode = crate::data::BarMode::make(k, 0.0);
        }
        if let Some(m) = arg("--fp") {
            // a footprint picture for checking: the mode by its number
            app.chart_type = ChartType::Footprint;
            app.fp.mode = m.parse::<usize>().unwrap_or(0).min(FP_MODES.len() - 1);
            app.bar_w = 120.0;
            app.fp_open = flag("--fpset");
        }
        if let Some(list) = arg("--layers") {
            app.actives.clear();
            for id in list.split(',') {
                if let Some(d) = ind::DEFS.iter().find(|d| d.id == id) {
                    app.add_indicator(d.id);
                }
            }
        }
        if flag("--premium") {
            app.actives.clear();
            app.toggle_premium_set();
            app.toast = None;
        }
        if let Some(w) = arg("--barw").and_then(|w| w.parse::<f32>().ok()) {
            app.bar_w = w;
        }
        match arg("--chart").map(|c| c.to_lowercase()).as_deref() {
            Some("tape") => app.tab_kind = TabKind::Tape,
            Some("dom") => app.tab_kind = TabKind::Dom,
            _ => {}
        }
        app.new_tab_open = flag("--newtab");
        // the active tab reflects whatever the switches above changed
        let snap = app.snapshot_tab();
        if app.tabs.is_empty() {
            app.tabs.push(snap);
        } else {
            let k = app.tab;
            app.tabs[k] = snap;
        }
        app.ind_dialog = flag("--indicators");
        app.edit_ind = arg("--editind").and_then(|k| k.parse::<usize>().ok()).filter(|k| *k < app.actives.len());
        app.about = flag("--about");
        if flag("--full") {
            app.fullscreen = true;
        }
        app.search_open = flag("--search");
        if !flag("--fresh") {
            let saved = crate::secrets::load();
            let fill = |field: &mut String, key: &str, on: bool| {
                if on && field.is_empty() {
                    if let Some(v) = saved.get(key) {
                        *field = v.clone();
                    }
                }
            };
            fill(&mut app.rith.password, "rithmic_password", app.remember.rithmic);
            fill(&mut app.alltick.token, "alltick_token", app.remember.alltick);
            fill(&mut app.oanda.token, "oanda_token", app.remember.oanda);
            fill(&mut app.exness.private_key, "exness_private_key", app.remember.exness);
            fill(&mut app.tg.token, "telegram_token", app.tg.remember);
        }
        if app.cfd_src == CfdSource::Exness && !app.exness.private_key.is_empty() && !flag("--demo") && app.shot_path.is_none() {
            app.exness_connect();
        }
        // a saved Rithmic login reconnects by itself when Rithmic is the chosen volume source
        if app.fut_src == FutSource::Rithmic && app.remember.rithmic && !app.rith.user.trim().is_empty() && !app.rith.password.is_empty() && !flag("--demo") && app.shot_path.is_none() {
            app.rithmic_connect();
        }
        if app.cfd_src == CfdSource::AllTick && !app.alltick.token.trim().is_empty() && !flag("--demo") {
            app.alltick_connect();
        }
        // with a saved OANDA choice and a token in the environment, connect straight away
        if app.cfd_src == CfdSource::Oanda && !app.oanda.token.trim().is_empty() && !flag("--demo") {
            app.oanda_connect();
        }
        app.load_data(true);
        app.load_chain();
        if let Some(steps) = arg("--older").and_then(|n| n.parse::<u32>().ok()) {
            // (for screenshots and checks: as if the chart had been scrolled back that many times)
            for _ in 0..steps {
                app.older.wait = None;
                app.want_older();
            }
        }
        // sample drawings for checking pictures of the drawing editor
        if flag("--tradedemo") && !app.md.cfd.is_empty() {
            // a paper long with a stop and a target, to look at the chart lines
            let (inst, (b, a)) = (app.inst().clone(), app.bid_ask());
            let mut t = crate::trade::ExitTemplate::new("Scalp".into());
            (t.sl, t.tp, t.be_after, t.be_plus, t.trail_after, t.trail_by) = (250.0, 600.0, 150.0, 10.0, 300.0, 200.0);
            if let Ok(id) = app.paper.open(&inst, Side::Buy, 0.10, b, a, Some(b * 0.996), Some(a * 1.005), 0) {
                app.paper.set_rule(id, t.rule(10f64.powi(-(inst.digits as i32))));
            }
            app.exit_tpls = vec![t];
            app.risk = crate::trade::RiskLimits { on: true, day_loss: 200.0, max_lots: 1.0, max_open: 5.0, max_losses: 4.0 };
            app.ticket.tpl = Some(0);
            app.ticket.tpl_edit = true;
            let _ = app.paper.open(&inst, Side::Sell, 0.05, b * 0.992, b * 0.992, None, None, 0);
            let _ = app.paper.place(&inst, Side::Buy, 0.10, b * 0.987, Some(b * 0.984), None, b, a);
        }
        if flag("--domdemo") && !app.md.cfd.is_empty() {
            // waiting paper orders on both sides of the price, to look at the DOM ladder
            let (inst, (b, a)) = (app.inst().clone(), app.bid_ask());
            let step = inst.fut_tick.max(inst.spread);
            let _ = app.paper.place(&inst, Side::Buy, 0.10, b - step * 4.0, None, None, b, a);
            let _ = app.paper.place(&inst, Side::Sell, 0.20, a + step * 5.0, None, None, b, a);
            let _ = app.paper.place(&inst, Side::Buy, 0.05, a + step * 8.0, None, None, b, a);
        }
        if flag("--journal") && app.shot_path.is_some() {
            // closed trades to look at the journal with (a picture only: nothing is saved)
            let mut x = 7u64;
            for k in 0..40i64 {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let pnl = ((x >> 33) % 200) as f64 - 85.0;
                let sym = ["XAUUSD", "EURUSD", "BTCUSD"][(k % 3) as usize];
                app.paper.history.push(crate::trade::Closed { symbol: sym.into(), side: if k % 2 == 0 { Side::Buy } else { Side::Sell }, lots: 0.1, entry: 100.0, exit: 101.0, pnl, closed: 1_794_000_000 + k * 9_000, reason: if pnl > 40.0 { "target" } else if pnl < -40.0 { "stop" } else { "manual" } });
            }
        }
        if flag("--drawdemo") && app.md.cfd.len() > 80 {
            let b = &app.md.cfd;
            let n = b.len();
            let sym = app.inst().cfd;
            let t = |k: usize| b[n - k].t as f64;
            let (lo, hi) = b[n - 70..].iter().fold((f64::MAX, f64::MIN), |a, x| (a.0.min(x.l), a.1.max(x.h)));
            app.drawings.clear();
            app.drawings.push(Drawing::new(sym, Tool::Avwap, (t(64), lo), (t(64), lo)));
            app.drawings.push(Drawing::new(sym, Tool::HLine, (t(30), lo + (hi - lo) * 0.3), (t(30), lo + (hi - lo) * 0.3)));
            app.drawings.push(Drawing::new(sym, Tool::Fib, (t(60), hi), (t(25), lo)));
            app.drawings.push(Drawing::new(sym, Tool::Trend, (t(68), lo + (hi - lo) * 0.2), (t(40), lo + (hi - lo) * 0.75)));
            if flag("--drawmore") {
                app.drawings.truncate(1);
                let mut pos = Drawing::new(sym, Tool::Long, (t(22), lo + (hi - lo) * 0.5), (t(6), lo + (hi - lo) * 0.8));
                pos.init_position();
                app.drawings.push(pos);
                app.drawings.push(Drawing::new(sym, Tool::VolRange, (t(60), hi), (t(34), lo)));
            }
            app.drawings[0].color = Some(theme::pal().gold);
            app.drawings[0].dashed = true;
            app.sel_draw = Some(1);
            app.draw_edit = if flag("--drawedit") { Some(1) } else { None };
        }
        app.hub.load_watch(app.insts.clone());
        crate::feeds::clean_cache_at_start();
        app
    }

    // ---------------------------------------------------------------- tabs

    fn snapshot_tab(&self) -> Tab {
        let mut t = Tab::one(self.tab_kind, self.sel, self.tf, self.chart_type, self.actives.iter().map(|a| a.cfg()).collect(), self.bar_w);
        // the other charts of the window belong to the tab (those still waiting to be opened too)
        if !self.panes_restore.is_empty() {
            t.split = self.panes_restore.clone();
            t.focus_at = self.restore_focus;
        } else {
            t.split = self
                .panes
                .iter()
                .flatten()
                .map(|c| {
                    let mut x = Tab::one(c.tab_kind, c.sel, c.tf, c.chart_type, c.actives.iter().map(|a| a.cfg()).collect(), c.bar_w);
                    x.bar_mode = c.bar_mode;
                    x.opts = c.opts;
                    x
                })
                .collect();
            t.focus_at = self.focus;
        }
        t.layout = self.layout;
        t.split_ab = self.split_ab;
        t.bar_mode = self.bar_mode;
        t.opts = self.opts;
        t
    }

    /// Copies the active tab's settings into the live chart state (no loading).
    fn restore_tab_state(&mut self) {
        let t = self.tabs[self.tab].clone();
        self.detached.clear();
        self.tab_kind = t.kind;
        self.sel = t.sym.min(self.insts.len() - 1);
        self.tf = t.tf;
        self.chart_type = t.chart_type;
        self.bar_w = if t.bar_w.is_finite() { t.bar_w.clamp(1.0, 220.0) } else { 9.0 };
        self.actives = t.layers.into_iter().map(Active::from_cfg).collect();
        self.bar_mode = t.bar_mode;
        self.opts = t.opts;
        // the time bars go back in place, so the series is remembered as time bars
        self.unview();
        self.edit_ind = None;
        self.sel_draw = None;
        self.draw_edit = None;
        // the window of the tab: its other charts are opened again on the next frame
        if self.pane_bg {
            self.pane_bg = false;
        }
        self.panes = vec![None];
        self.focus = 0;
        self.parked.clear();
        self.pane_max = false;
        self.layout = t.layout.min(LAYOUTS.len() - 1);
        self.split_ab = (t.split_ab.0.clamp(0.15, 0.85), t.split_ab.1.clamp(0.15, 0.85));
        self.panes_restore = t.split.into_iter().take(MAX_PANES - 1).collect();
        self.restore_focus = t.focus_at;
        self.sync_edge = f64::NAN;
        self.reset_ticket();
        self.dirty = true;
    }

    pub fn switch_tab(&mut self, k: usize) {
        if k == self.tab || k >= self.tabs.len() {
            return;
        }
        let snap = self.snapshot_tab();
        let cur = self.tab;
        self.tabs[cur] = snap;
        self.tab = k;
        self.restore_tab_state();
        self.load_data(true);
        self.load_chain();
    }

    pub fn new_tab(&mut self, kind: NewKind, sym: usize) {
        let snap = self.snapshot_tab();
        let cur = self.tab;
        self.tabs[cur] = snap;
        let (tab_kind, chart_type, tf, bar_w, layers) = match kind {
            NewKind::Candles => (TabKind::Chart, ChartType::Candles, self.tf, 9.0, default_layers()),
            NewKind::Footprint => (TabKind::Chart, ChartType::Footprint, Timeframe::M5, 72.0, vec![LayerCfg::new("clusterstat", ind::ser(0))]),
            NewKind::Tape => (TabKind::Tape, ChartType::Candles, Timeframe::M1, 9.0, Vec::new()),
            NewKind::Dom => (TabKind::Dom, ChartType::Candles, Timeframe::M1, 9.0, Vec::new()),
        };
        self.tabs.push(Tab::one(tab_kind, sym, tf, chart_type, layers, bar_w));
        self.tab = self.tabs.len() - 1;
        self.restore_tab_state();
        self.load_data(true);
        self.load_chain();
    }

    pub fn close_tab(&mut self, k: usize) {
        if self.tabs.len() <= 1 || k >= self.tabs.len() {
            return;
        }
        if k == self.tab {
            self.tabs.remove(k);
            self.tab = k.min(self.tabs.len() - 1);
            self.restore_tab_state();
            self.load_data(true);
            self.load_chain();
        } else {
            self.tabs.remove(k);
            if k < self.tab {
                self.tab -= 1;
            }
        }
    }

    /// Label of tab `k` (the active tab reads the live state).
    pub fn tab_label(&self, k: usize) -> String {
        let (kind, sym, tf, ct) = if k == self.tab { (self.tab_kind, self.sel, self.tf, self.chart_type) } else { (self.tabs[k].kind, self.tabs[k].sym, self.tabs[k].tf, self.tabs[k].chart_type) };
        let name = self.insts[sym.min(self.insts.len() - 1)].cfd;
        match (kind, ct) {
            (TabKind::Tape, _) => format!("{} Tape", name),
            (TabKind::Dom, _) => format!("{} DOM", name),
            (_, ChartType::Footprint) => format!("{} {} FP", name, tf.label()),
            _ => format!("{} {}", name, tf.label()),
        }
    }

    /// Writes the logins the person chose to keep (encrypted for this Windows user) and removes
    /// the ones they did not. Called when a "remember" box changes and on connect.
    pub fn store_logins(&mut self) {
        let mut m: HashMap<String, String> = HashMap::new();
        if self.remember.rithmic && !self.rith.password.is_empty() {
            m.insert("rithmic_password".into(), self.rith.password.clone());
        }
        if self.remember.alltick && !self.alltick.token.trim().is_empty() {
            m.insert("alltick_token".into(), self.alltick.token.trim().to_string());
        }
        if self.remember.oanda && !self.oanda.token.trim().is_empty() {
            m.insert("oanda_token".into(), self.oanda.token.trim().to_string());
        }
        if self.remember.exness && !self.exness.private_key.trim().is_empty() {
            m.insert("exness_private_key".into(), self.exness.private_key.trim().to_string());
        }
        if self.tg.remember && !self.tg.token.trim().is_empty() {
            m.insert("telegram_token".into(), self.tg.token.trim().to_string());
        }
        if !crate::secrets::save(&m) {
            self.toast("Could not save the login on this computer", true);
        }
    }

    pub fn delete_drawing(&mut self, k: usize) {
        if k < self.drawings.len() && !self.lock_draw {
            self.drawings.remove(k);
        }
        self.sel_draw = None;
        self.draw_edit = None;
        self.text_edit = None;
        self.hover_draw = None;
        // the other charts of the window point into the same list
        for p in self.panes.iter_mut().flatten() {
            p.sel_draw = None;
            p.draw_edit = None;
            p.text_edit = None;
            p.hover_draw = None;
        }
    }

    /// Runs `f` for every chart of the window, each with its own state in place.
    pub fn each_chart(&mut self, mut f: impl FnMut(&mut Self)) {
        f(self);
        for s in 0..self.panes.len() {
            if self.panes[s].is_some() {
                self.swap_slot(s);
                f(self);
                self.swap_slot(s);
            }
        }
    }

    pub fn inst(&self) -> &Instrument {
        &self.insts[self.sel]
    }

    pub fn toast(&mut self, msg: impl Into<String>, bad: bool) {
        self.toast = Some((msg.into(), Instant::now(), bad));
    }

    pub fn add_indicator(&mut self, id: &'static str) {
        let color = ind::ser(self.actives.len());
        self.actives.push(Active::from_cfg(LayerCfg::new(id, color)));
        self.dirty = true;
    }

    /// Whether every premium indicator is on this chart.
    pub fn premium_set_on(&self) -> bool {
        ind::PREMIUM_SET.iter().all(|id| self.actives.iter().any(|a| a.id == *id))
    }

    /// Puts the whole premium set on the chart (what is already there stays as it is set up);
    /// with the whole set on, takes it off again.
    pub fn toggle_premium_set(&mut self) {
        let ids = || ind::PREMIUM_SET.iter().cloned();
        if self.premium_set_on() {
            self.actives.retain(|a| !ids().any(|id| id == a.id));
            self.edit_ind = None;
            self.toast("Premium indicators removed", false);
        } else {
            let mut added = 0;
            for id in ids() {
                if !self.actives.iter().any(|a| a.id == id) {
                    self.add_indicator(id);
                    added += 1;
                }
            }
            self.toast(format!("Premium indicators: {} added", added), false);
        }
        self.dirty = true;
    }

    pub fn toggle_indicator(&mut self, id: &'static str) {
        match self.actives.iter().position(|a| a.id == id) {
            Some(k) => {
                self.actives.remove(k);
                self.edit_ind = None;
            }
            None => self.add_indicator(id),
        }
        self.dirty = true;
    }

    pub fn set_symbol(&mut self, k: usize) {
        if k != self.sel && k < self.insts.len() {
            self.sel = k;
            self.sel_draw = None;
            self.draw_edit = None;
            self.reset_ticket();
            self.load_data(true);
            self.load_chain();
        }
    }

    pub fn set_tf(&mut self, tf: Timeframe) {
        if tf != self.tf {
            self.tf = tf;
            self.load_data(true);
        }
    }

    pub fn set_theme(&mut self, ctx: &egui::Context, light: bool) {
        // series colours follow the theme on every chart and tab, except those the person chose
        let old: Vec<Color32> = (0..64).map(ind::ser).collect();
        self.light = light;
        theme::apply(ctx, light);
        let recolour = |k: usize, c: &mut Color32| {
            if old.get(k).map(|o| o == c).unwrap_or(false) {
                *c = ind::ser(k);
            }
        };
        self.each_chart(|a| {
            for (k, x) in a.actives.iter_mut().enumerate() {
                recolour(k, &mut x.color);
            }
            a.dirty = true;
        });
        for t in self.tabs.iter_mut() {
            for (k, l) in t.layers.iter_mut().enumerate() {
                recolour(k, &mut l.color);
            }
        }
    }

    // ---------------------------------------------------------------- data flow

    /// Starts loading both series. `reset` clears the chart (new symbol / timeframe / source);
    /// a refresh keeps what is shown until the new data arrives.
    pub fn load_data(&mut self, reset: bool) {
        // a replay holds the chart: a refresh waits, a new symbol or timeframe ends it
        if self.replay.is_some() {
            if !reset {
                self.last_refresh = Instant::now();
                return;
            }
            self.replay_settle();
            self.replay_goto = None;
            if let Some(r) = self.replay.take() {
                self.raw_cfd = None;
                self.md = r.full;
            }
            if self.panes.iter().flatten().all(|p| p.replay.is_none()) {
                self.replay_mark = None;
            }
        }
        let inst = self.inst().clone();
        self.gen = next_gen();
        self.key = format!("{}|{}|{}", inst.cfd, self.tf.label(), self.gen);
        self.last_refresh = Instant::now();
        let now = chrono::Utc::now().timestamp();
        if reset {
            self.remember_series();
            self.older = Older::default();
            self.raw_cfd = None;
            self.md = MarketData::default();
            self.fut_hist.clear();
            self.tick_hist.clear();
            self.cfd_err = None;
            self.fut_err = None;
            self.auto_y = true;
            self.md_for = Some((self.sel, self.tf, self.cfd_src, self.fut_src));
            // series seen earlier this session come back at once; fresh data replaces them when it arrives
            if let Some((bars, note)) = self.cfd_cache.get(&(self.sel, self.tf, self.cfd_src)) {
                self.raw_cfd = None;
                self.md.cfd = bars.clone();
                self.md.cfd_note = note.clone();
            }
            if self.fut_src == FutSource::Delayed {
                if let Some(c) = self.fut_cache.get(&(self.sel, self.tf)) {
                    self.md.fut = c.bars.clone();
                    self.md.fine = c.fine.clone();
                    self.md.fut_symbol = c.symbol.clone();
                    self.md.fut_note = c.note.clone();
                    self.md.fut_volume_real = c.volume_real;
                }
            }
            self.rebuild(true);
        }
        let depth = self.older.depth;
        let demo = if self.cfd_src == CfdSource::Demo || self.fut_src == FutSource::Demo { Some(demo_data(&inst, self.tf, 700 + 500 * depth as usize, now + self.tf.secs())) } else { None };
        if reset {
            self.alltick_subscribe();
        }
        // with a live quote stream the candles are already current: a refresh only reloads the futures
        let streaming = match self.cfd_src {
            CfdSource::Oanda => self.oanda.link.is_on() && self.source_quote(self.inst().cfd, CfdSource::Oanda).is_some(),
            CfdSource::AllTick => self.alltick.link.is_on() && self.source_quote(self.inst().cfd, CfdSource::AllTick).is_some(),
            CfdSource::Exness => self.exness.link.is_on() && self.source_quote(self.inst().cfd, CfdSource::Exness).is_some(),
            _ => false,
        };
        let keep_cfd = !reset && !self.reload_after_replay && streaming && !self.md.cfd.is_empty() && !self.md.cfd_estimated && !self.cfd_loading && !self.older.pending;
        // CFD side
        match self.cfd_src {
            _ if keep_cfd => {}
            CfdSource::Demo => {
                let d = demo.as_ref().unwrap();
                if self.raw_cfd.is_some() && !reset {
                    self.raw_cfd = Some(d.cfd.clone());
                } else {
                    let front = if reset { 0 } else { crate::feeds::bars_in_front(self.md.cfd.first().map(|b| b.t), &d.cfd) };
                    self.raw_cfd = None;
                    self.md.cfd = d.cfd.clone();
                    self.right_edge += front as f64;
                    self.older_came(front);
                }
                self.md.cfd_note = d.cfd_note.clone();
                self.md.cfd_estimated = false;
                self.cfd_loading = false;
            }
            CfdSource::Dukascopy => {
                self.cfd_loading = true;
                self.hub.load_cfd_dukascopy(self.key.clone(), inst.clone(), self.tf, depth);
            }
            CfdSource::Exness => {
                let symbol = self.exness.symbols.iter().find(|m| m.0 == inst.cfd).map(|m| m.1.clone());
                match (&self.exness.creds, &self.exness.access_point, symbol) {
                    (Some(c), Some(ap), Some(sym)) => {
                        self.cfd_loading = true;
                        self.hub.load_cfd_exness(self.key.clone(), inst.clone(), self.tf, c.clone(), ap.clone(), sym, depth);
                    }
                    (Some(_), Some(_), None) => {
                        // connected, but this account has no such instrument (indices are not in the API)
                        self.cfd_loading = true;
                        self.hub.load_cfd_estimate(self.key.clone(), inst.clone(), self.tf, format!("Exness does not offer {} through its API", inst.cfd));
                    }
                    _ => {
                        self.cfd_loading = false;
                        self.cfd_err = Some(if self.exness.stop.is_some() { "connecting to Exness…".into() } else { "Exness is not connected (Connections panel)".into() });
                    }
                }
            }
            CfdSource::AllTick => {
                if self.alltick.token.trim().is_empty() {
                    self.cfd_loading = false;
                    self.cfd_err = Some("AllTick needs a token (Connections panel)".into());
                } else {
                    self.cfd_loading = true;
                    self.hub.load_cfd_alltick(self.key.clone(), inst.clone(), self.tf, self.alltick.token.trim().to_string());
                }
            }
            CfdSource::Oanda => {
                if self.oanda.token.trim().is_empty() {
                    self.cfd_loading = false;
                    self.cfd_err = Some("OANDA needs an access token (Connections panel)".into());
                } else {
                    self.cfd_loading = true;
                    self.hub.load_cfd_oanda(self.key.clone(), inst.clone(), self.tf, self.oanda.live, self.oanda.token.trim().to_string(), depth);
                }
            }
        }
        // futures side
        match self.fut_src {
            // a crypto chart: Binance trades when the CME future is shut
            _ if self.binance_here() => {
                self.fut_loading = true;
                self.hub.load_fut_binance(self.key.clone(), inst, self.tf);
            }
            FutSource::Demo => {
                self.fut_loading = false;
                if self.cfd_src == CfdSource::Demo {
                    let d = demo.unwrap();
                    self.md.fut = d.fut;
                    self.md.fine = d.fine;
                    self.md.trades = d.trades;
                    self.md.tape_from = None;
                    self.md.fut_symbol = d.fut_symbol;
                    self.md.fut_note = d.fut_note;
                    self.md.fut_volume_real = false;
                    self.md.fut_delta_real = false;
                }
                // with a real CFD series the demo futures are built once the CFD bars are in (see rebuild)
            }
            FutSource::Delayed => {
                self.fut_loading = true;
                self.hub.load_fut_delayed(self.key.clone(), inst, self.tf, depth > 0);
            }
            // a refresh (the CFD side being polled) does not ask Rithmic for the history again:
            // the live stream keeps the futures bars current
            FutSource::Rithmic => {
                if reset || self.md.fut.is_empty() {
                    self.request_rithmic();
                }
            }
        }
        self.rebuild(reset);
    }

    /// Demo futures come with a simulated order book, so the depth layer and the DOM tab can be
    /// tried without a live connection. Sizes cluster on round prices, as real books do.
    fn demo_book(&mut self) {
        if self.fut_src != FutSource::Demo || self.md.fut.is_empty() || self.md.fut_symbol.is_empty() {
            return;
        }
        let inst = self.inst().clone();
        let last = self.md.fut[self.md.fut.len() - 1].c;
        let l = self.fut_live.entry(self.md.fut_symbol.clone()).or_default();
        if !l.bids.is_empty() && (l.last - last).abs() < inst.fut_tick * 400.0 {
            return;
        }
        l.bids.clear();
        l.asks.clear();
        l.tick = inst.fut_tick;
        l.last = last;
        l.book_seen = true;
        let mid = (last / inst.fut_tick).round() as i64;
        let mut rng = Rng::new(seed_of(inst.cfd) ^ 0xD0);
        for d in 1..=400i64 {
            for bid in [true, false] {
                let k = if bid { mid - d } else { mid + d };
                let round = if k % 100 == 0 { 9.0 } else if k % 50 == 0 { 4.0 } else if k % 10 == 0 { 2.0 } else { 1.0 };
                let size = ((2.0 + 30.0 * rng.f() * rng.f()) * round * (1.0 + d as f64 / 120.0)).round();
                if bid {
                    l.bids.insert(k, size);
                } else {
                    l.asks.insert(k, size);
                }
            }
        }
        // a simulated past of the book too, so the heatmap can be tried without a connection
        let snaps = demo_book_history(&self.md.fut, inst.fut_tick, seed_of(inst.cfd));
        self.book_hist.insert(self.md.fut_symbol.clone(), snaps);
        self.dirty = true;
    }

    /// Keeps the series on screen for the next time this symbol and timeframe are opened.
    fn remember_series(&mut self) {
        let Some((sel, tf, cfd_src, fut_src)) = self.md_for else { return };
        if !self.md.cfd.is_empty() && !self.md.cfd_estimated && cfd_src != CfdSource::Demo {
            self.cfd_cache.insert((sel, tf, cfd_src), (self.raw_cfd.clone().unwrap_or_else(|| self.md.cfd.clone()), self.md.cfd_note.clone()));
        }
        if fut_src == FutSource::Delayed && !self.md.fut.is_empty() {
            self.fut_cache.insert((sel, tf), FutCache { bars: self.md.fut.clone(), fine: self.md.fine.clone(), symbol: self.md.fut_symbol.clone(), note: self.md.fut_note.clone(), volume_real: self.md.fut_volume_real });
        }
    }

    /// The chart was scrolled back to its first bars: asks the source for an older stretch, one
    /// step at a time, for as long as it has one. The bars that come go in front; what is on
    /// screen stays where it is.
    pub fn want_older(&mut self) {
        let o = &self.older;
        if o.pending || o.done || self.loading() || self.replay.is_some() || self.raw_cfd.is_some() || self.md.cfd.is_empty() || self.md.cfd_estimated {
            return;
        }
        if o.wait.map(|t| Instant::now() < t).unwrap_or(false) {
            return;
        }
        if o.depth >= crate::feeds::older_steps(self.cfd_src, self.tf) {
            self.older.done = true;
            self.toast("This is all the history the source gives for this timeframe", false);
            return;
        }
        self.older.depth += 1;
        self.older.pending = true;
        self.load_data(false);
        if self.cfd_loading {
            self.toast("Loading older history…", false);
        } else {
            // (the source is not connected: nothing was asked)
            self.older_failed();
        }
    }

    /// The answer to a step of older history: `front` bars came in front of the chart.
    fn older_came(&mut self, front: usize) {
        if !std::mem::take(&mut self.older.pending) {
            return;
        }
        self.older.wait = Some(Instant::now() + Duration::from_millis(1500));
        if front == 0 {
            self.older.done = true;
            self.toast("No older history from this source", false);
        } else {
            self.toast(format!("{} older bars loaded", front), false);
        }
    }

    /// A step of older history failed: it is tried again later, not at once.
    fn older_failed(&mut self) {
        if std::mem::take(&mut self.older.pending) {
            self.older.depth = self.older.depth.saturating_sub(1);
            self.older.wait = Some(Instant::now() + Duration::from_secs(60));
            self.toast("Older history did not load; it will be tried again in a minute", true);
        }
    }

    /// Recomputes everything derived from the two series.
    pub fn rebuild(&mut self, reset_view: bool) {
        let inst = self.inst().clone();
        // bars of another kind are made from the time bars again at the end
        let (view_had, view_edge) = (self.md.cfd.len(), self.right_edge);
        let viewed = self.raw_cfd.is_some();
        self.unview();
        // candles added from the live future last time are made again further down
        let had = self.md.cfd.len();
        let at_edge = self.right_edge >= had as f64;
        crate::data::strip_live_tail(&mut self.md.cfd);
        // no CFD source answered: derive the candles from the future so the chart is not empty
        if self.md.cfd.is_empty() && !self.cfd_loading && self.cfd_err.is_some() && !self.md.fut.is_empty() {
            let map = PriceMap::detect(inst.inverse, self.md.fut.last().map(|b| b.c).unwrap_or(1.0), inst.base_price);
            self.md.cfd = self
                .md
                .fut
                .iter()
                .map(|f| {
                    let (o, c) = (map.conv(f.o) - inst.typical_basis, map.conv(f.c) - inst.typical_basis);
                    let (x, y) = (map.conv(f.h) - inst.typical_basis, map.conv(f.l) - inst.typical_basis);
                    Bar { t: self.tf.bucket(f.t), o, c, h: x.max(y), l: x.min(y), v: 0.0, delta: 0.0, delta_is_real: false }
                })
                .collect();
            self.md.cfd_estimated = true;
            self.md.cfd_note = format!("{} − typical basis (no CFD source answered)", self.md.fut_symbol);
        }
        // demo futures under a real CFD series
        if self.fut_src == FutSource::Demo && self.cfd_src != CfdSource::Demo && !self.md.cfd.is_empty() && self.md.fut.len() != self.md.cfd.len() {
            let mut rng = Rng::new(seed_of(inst.cfd));
            self.md.fut = self
                .md
                .cfd
                .iter()
                .map(|b| {
                    let conv = |p: f64| if inst.inverse { 1.0 / (p + inst.typical_basis) } else { p + inst.typical_basis };
                    let v = (800.0 + 40_000.0 * (b.h - b.l) / b.c.max(1e-9) * (0.6 + rng.f())).round();
                    let loc = if b.h > b.l { (b.c - b.l) / (b.h - b.l) } else { 0.5 };
                    let d = ((2.0 * loc - 1.0) * v * 0.5).round();
                    let (x, y) = (conv(b.h), conv(b.l));
                    Bar { t: b.t, o: conv(b.o), c: conv(b.c), h: x.max(y), l: x.min(y), v, delta: if inst.inverse { -d } else { d }, delta_is_real: false }
                })
                .collect();
            self.md.fine.clear();
            self.md.trades.clear();
            self.md.fut_symbol = front_month(inst.fut_root, inst.months, chrono::Utc::now().timestamp());
            self.md.fut_note = "Demo volume (simulated)".into();
            self.md.fut_volume_real = false;
            self.md.fut_delta_real = false;
        }
        // the CFD source has no live quote for this symbol (history-only, delayed estimate, or
        // a broker without it): the live future carries the candles up to now
        self.cfd_tail = 0;
        let quoted = matches!(self.cfd_src, CfdSource::Oanda | CfdSource::AllTick | CfdSource::Exness) && self.source_quote(inst.cfd, self.cfd_src).is_some();
        if (self.rithmic_here() && self.rith.link.is_on() || self.binance_here()) && !quoted && self.replay.is_none() && !self.md.cfd.is_empty() && !self.md.fut.is_empty() {
            let map = PriceMap::detect(inst.inverse, self.md.fut[self.md.fut.len() - 1].c, self.md.cfd[self.md.cfd.len() - 1].c);
            self.cfd_tail = crate::data::live_tail(&mut self.md.cfd, &self.md.fut, self.tf, map, inst.typical_basis);
        }
        if !reset_view && at_edge && had > 0 && self.md.cfd.len() != had {
            self.right_edge += self.md.cfd.len() as f64 - had as f64;
        }
        let (fc, cc) = (self.md.fut.last().map(|b| b.c), self.md.cfd.last().map(|b| b.c));
        self.md.map = match (fc, cc) {
            (Some(f), Some(c)) => PriceMap::detect(inst.inverse, f, c),
            _ => PriceMap { inverse: inst.inverse, scale: 1.0 },
        };
        self.aligned = align_futures(&self.md.cfd, &self.md.fut, self.tf, self.md.map);
        self.basis = basis_series(&self.md.cfd, &self.aligned, 30);
        let tick_cfd = {
            // one futures tick expressed on the CFD scale
            let f = fc.unwrap_or(1.0);
            (self.md.map.conv(f) - self.md.map.conv(f + inst.fut_tick)).abs()
        };
        let fp = self.chart_type == ChartType::Footprint;
        let step = if fp && self.fp.ticks > 0 && tick_cfd > 0.0 { tick_cfd * self.fp.ticks as f64 } else { cluster_step(&self.md.cfd, tick_cfd, if fp { self.fp.rows as f64 } else { 16.0 }) };
        self.clusters = build_clusters(&self.md, &self.aligned, &self.basis, self.tf, step);
        self.apply_view();
        if self.raw_cfd.is_some() && viewed && !reset_view {
            // the place in the chart is counted in the bars that are shown
            let now = self.md.cfd.len();
            self.right_edge = view_edge + if view_edge >= view_had as f64 { now as f64 - view_had as f64 } else { 0.0 };
        } else if self.raw_cfd.is_some() != viewed && !reset_view {
            self.right_edge = self.md.cfd.len() as f64 + 6.0;
        }
        if reset_view {
            self.right_edge = self.md.cfd.len() as f64 + 6.0;
        }
        self.demo_book();
        self.dirty = true;
    }

    pub fn loading(&self) -> bool {
        self.cfd_loading || self.fut_loading
    }

    /// Bid and ask of the charted CFD: live from the broker stream when it runs, otherwise the
    /// last close ± half the typical spread.
    pub fn bid_ask(&self) -> (f64, f64) {
        // in a replay the price is the replayed candle, not the market
        if let Some(q) = self.live_quote(self.inst().cfd).filter(|_| self.replay.is_none()) {
            return q;
        }
        let c = self.md.cfd.last().map(|b| b.c).unwrap_or(0.0);
        let s = self.inst().spread;
        (c - s / 2.0, c + s / 2.0)
    }

    /// The live bid / ask of `cfd`, unless the last tick is too old to trust.
    pub fn live_quote(&self, cfd: &str) -> Option<(f64, f64)> {
        self.live.get(cfd).filter(|q| q.at.elapsed() < QUOTE_FRESH).map(|q| (q.bid, q.ask))
    }

    /// The price of a symbol the chart in place cannot give: a live quote, or the last close of
    /// another chart of the window that shows the symbol live (not a replay, not an estimate).
    pub fn other_quote(&self, cfd: &str) -> Option<(f64, f64)> {
        self.live_quote(cfd).or_else(|| {
            self.panes.iter().flatten().find_map(|p| {
                let inst = self.insts.get(p.sel)?;
                let last = p.md.cfd.last()?;
                (inst.cfd == cfd && p.replay.is_none() && !p.cfd_loading && !p.md.cfd_estimated).then(|| (last.c - inst.spread / 2.0, last.c + inst.spread / 2.0))
            })
        })
    }

    /// The same, only when the quote came from `src` (a broker order is priced by that broker's quote alone).
    pub fn source_quote(&self, cfd: &str, src: CfdSource) -> Option<(f64, f64)> {
        self.live.get(cfd).filter(|q| q.src == src && q.at.elapsed() < QUOTE_FRESH).map(|q| (q.bid, q.ask))
    }

    /// Forgets the quotes of a stream that stopped; other providers' quotes stay.
    fn drop_live(&mut self, src: CfdSource) {
        self.live.retain(|_, q| q.src != src);
    }

    /// A new symbol or tab: what was typed for the previous chart must not reach the next order.
    fn reset_ticket(&mut self) {
        self.ticket.confirm = None;
        self.ticket.close_confirm = None;
        self.ticket.part = None;
        self.ticket.price.clear();
        self.ticket.sl.clear();
        self.ticket.tp.clear();
        self.trade_ask = None;
        self.trade_drag = None;
    }

    pub fn last_change(&self) -> (f64, f64, f64) {
        let b = &self.md.cfd;
        let Some(last) = b.last() else { return (0.0, 0.0, 0.0) };
        let prev = b.iter().rev().find(|x| x.t <= last.t - 86400).map(|x| x.c).unwrap_or(b[0].o);
        let chg = last.c - prev;
        (last.c, chg, 100.0 * chg / prev.max(1e-12))
    }

    /// (futures close on the CFD scale, basis now, smoothed basis in use).
    pub fn basis_now(&self) -> Option<(f64, f64, f64)> {
        let n = self.md.cfd.len();
        let k = (0..n).rev().find(|i| self.aligned[*i].is_some())?;
        let f = self.aligned[k]?;
        Some((f.c, f.c - self.md.cfd[k].c, self.basis.get(k).cloned().unwrap_or(f64::NAN)))
    }

    // time ↔ bar index, so drawings stay put across reloads
    pub fn time_at(&self, idx: f64) -> f64 {
        let b = &self.md.cfd;
        let step = self.tf.secs() as f64;
        if b.is_empty() {
            return 0.0;
        }
        let n = b.len();
        if idx <= 0.0 {
            return b[0].t as f64 + idx * step;
        }
        if idx >= (n - 1) as f64 {
            return b[n - 1].t as f64 + (idx - (n - 1) as f64) * step;
        }
        let i = idx.floor() as usize;
        b[i].t as f64 + (idx - i as f64) * (b[i + 1].t - b[i].t) as f64
    }

    pub fn idx_of(&self, t: f64) -> f64 {
        let b = &self.md.cfd;
        let step = self.tf.secs() as f64;
        if b.is_empty() {
            return 0.0;
        }
        let n = b.len();
        if t <= b[0].t as f64 {
            return (t - b[0].t as f64) / step;
        }
        if t >= b[n - 1].t as f64 {
            return (n - 1) as f64 + (t - b[n - 1].t as f64) / step;
        }
        let i = b.partition_point(|x| (x.t as f64) <= t) - 1;
        i as f64 + (t - b[i].t as f64) / ((b[i + 1].t - b[i].t) as f64).max(1.0)
    }

    // ---------------------------------------------------------------- options

    /// The moment the chain's spot price belongs to: 15 minutes ago while US cash trading is
    /// open (the free chains are that late), otherwise the last cash close.
    fn chain_ref_time(now: i64) -> i64 {
        use chrono::Datelike;
        let d = chrono::DateTime::from_timestamp(now, 0).unwrap_or_default();
        // US daylight time runs from the second Sunday of March to the first Sunday of November
        let nth_sunday = |month: u32, n: u32| -> u32 {
            let first = chrono::NaiveDate::from_ymd_opt(d.year(), month, 1).map(|x| x.weekday().num_days_from_sunday()).unwrap_or(0);
            1 + (7 - first) % 7 + 7 * (n - 1)
        };
        let md = (d.month(), d.day());
        let dst = md >= (3, nth_sunday(3, 2)) && md < (11, nth_sunday(11, 1));
        let (open, close) = if dst { (13 * 3600 + 1800, 20 * 3600) } else { (14 * 3600 + 1800, 21 * 3600) };
        let mut day = now - now.rem_euclid(86400);
        let tod = now - day;
        let weekday = |t: i64| (t.div_euclid(86400) + 4).rem_euclid(7); // 0 = Sunday
        if (1..=5).contains(&weekday(day)) && tod >= open + 900 && tod < close {
            return now - 900;
        }
        // the latest close at or before now, on a weekday
        if tod < close || !(1..=5).contains(&weekday(day)) {
            day -= 86400;
        }
        while !(1..=5).contains(&weekday(day)) {
            day -= 86400;
        }
        day + close
    }

    /// Fixes the options → CFD price ratio for the loaded chain, once. It uses the CFD price at
    /// the moment the chain's spot belongs to, so the levels stay put while the CFD price moves.
    fn ensure_gex_ratio(&mut self) {
        let Some(c) = &self.chain else {
            self.gex_ratio = None;
            return;
        };
        let cfd = self.inst().cfd;
        if c.root != self.inst().options_root || c.spot <= 0.0 {
            return;
        }
        if self.gex_ratio.as_ref().map(|r| r.0 == c.root && r.1 == cfd).unwrap_or(false) {
            return;
        }
        if self.md.cfd.is_empty() || self.md.cfd_estimated && self.cfd_loading || self.replay.is_some() {
            return;
        }
        let bars = &self.md.cfd;
        let t_ref = Self::chain_ref_time(chrono::Utc::now().timestamp());
        // the bar that contains the reference moment; if the loaded history starts later, the oldest bar
        let k = bars.partition_point(|b| b.t <= t_ref);
        let price = if self.opt_src == OptSource::Demo { bars[bars.len() - 1].c } else if k == 0 { bars[0].o } else { bars[k - 1].c };
        if price > 0.0 {
            self.gex_ratio = Some((c.root.clone(), cfd, price / c.spot));
        }
    }

    /// Ratio in use for the loaded chain (None until both the chain and the chart are in).
    pub fn gex_ratio_now(&self) -> Option<f64> {
        let c = self.chain.as_ref()?;
        self.gex_ratio.as_ref().filter(|r| r.0 == c.root && r.1 == self.inst().cfd).map(|r| r.2)
    }

    pub fn load_chain(&mut self) {
        self.gex_ratio = None;
        let root = self.inst().options_root.to_string();
        if root.is_empty() {
            self.chain = None;
            self.expo = None;
            self.chain_status = format!("No listed options product for {}", self.inst().cfd);
            self.dirty = true;
            return;
        }
        match self.opt_src {
            OptSource::Demo => {
                let spot = match root.as_str() {
                    "GLD" => 362.0,
                    "SLV" => 43.5,
                    "SPY" => 681.0,
                    "QQQ" => 615.0,
                    "DIA" => 471.0,
                    "IWM" => 245.0,
                    _ => 100.0,
                };
                self.chain = Some(options::practice_chain(&root, spot));
                self.chain_status = "Demo chain (simulated)".into();
                self.chain_loading = false;
                self.update_expo();
            }
            OptSource::Delayed => {
                self.chain_loading = true;
                self.chain_status = format!("Loading {} chain…", root);
                self.chain_fetcher.fetch_cboe(root);
            }
        }
    }

    pub fn update_expo(&mut self) {
        self.expo = self.chain.as_ref().map(|c| options::exposure(c, self.gex_days));
        self.dirty = true;
    }

    /// Gamma levels moved onto the CFD price scale by the price ratio (ETF → CFD).
    pub fn gamma_levels(&self) -> Vec<(f64, String, Color32)> {
        let (Some(c), Some(e)) = (&self.chain, &self.expo) else { return vec![] };
        if c.root != self.inst().options_root {
            return vec![];
        }
        let Some(r) = self.gex_ratio_now() else { return vec![] };
        if c.spot <= 0.0 {
            return vec![];
        }
        let p = theme::pal();
        let mut v = vec![(e.call_wall * r, format!("Call wall {}", c.root), p.sell), (e.put_wall * r, format!("Put wall {}", c.root), p.buy)];
        match e.zero_gamma {
            Some(z) => v.push((z * r, "Zero gamma".into(), p.gold)),
            None => v.push((e.max_pain * r, "Max pain".into(), p.gold)),
        }
        let mut top: Vec<&options::StrikeExposure> = e.strikes.iter().collect();
        top.sort_by(|a, b| b.net_gex.abs().total_cmp(&a.net_gex.abs()));
        for s in top.iter().take(8) {
            if (s.strike - e.call_wall).abs() < 1e-9 || (s.strike - e.put_wall).abs() < 1e-9 {
                continue;
            }
            v.push((s.strike * r, format!("GEX {}", crate::fmt::compact(s.net_gex)), p.muted));
        }
        v
    }

    pub fn recompute(&mut self) {
        if !self.dirty {
            return;
        }
        // the options chain belongs to the focused chart's symbol; another chart of the same
        // symbol shows its levels too, with the price ratio the focused one has fixed
        let gl = if self.pane_bg {
            self.gamma_levels()
        } else {
            self.ensure_gex_ratio();
            self.gamma_levels()
        };
        let outs: Vec<ind::Output> = self
            .actives
            .iter()
            .map(|a| {
                ind::set_weekend_days(self.inst().class == crate::data::Class::Crypto);
                let ctx = ind::Ctx { bars: &self.md.cfd, fut: &self.aligned, basis: &self.basis, clusters: &self.clusters, trades: &self.md.trades, map: self.md.map, step_secs: self.tf.secs(), fine: &self.md.fine, gamma_levels: &gl, source: a.source };
                ind::compute(a.id, &a.params, a.color, &ctx)
            })
            .collect();
        // the depth layer is drawn from the live order book, not from bars: say when there is none
        let bin = self.binance_here();
        let has_book = self.fut_live.get(&self.md.fut_symbol).map(|l| !l.bids.is_empty() || !l.asks.is_empty()).unwrap_or(false);
        for (a, mut o) in self.actives.iter_mut().zip(outs) {
            // the person's own colour, thickness and visibility for each plot
            a.plot_names = o.lines.iter().map(|l| l.name.clone()).collect();
            a.styles.resize(o.lines.len(), LineStyle::default());
            for (l, st) in o.lines.iter_mut().zip(a.styles.iter()) {
                if let Some(c) = st.color {
                    l.color = c;
                    l.colors = None;
                }
                if let Some(w) = st.width {
                    l.width = w;
                }
                if st.hidden {
                    for v in l.values.iter_mut() {
                        *v = f64::NAN;
                    }
                }
            }
            if a.id == "heatmap" && self.book_hist.get(&self.md.fut_symbol).map(|h| h.is_empty()).unwrap_or(true) {
                o.note = Some(if bin { "collects the order book while the terminal runs, and keeps the last days".into() } else { "collects the order book while the terminal runs: needs the Rithmic order book".into() });
            }
            if a.id == "dom" && !has_book {
                o.note = Some(if bin || self.fut_src == FutSource::Rithmic && self.rith.link.is_on() { "waiting for the order book".into() } else { "needs the Rithmic order book".into() });
            }
            a.out = o;
        }
        self.dirty = false;
    }

    // ---------------------------------------------------------------- Exness

    pub fn exness_connect(&mut self) {
        self.exness_disconnect();
        match crate::exness::Creds::new(&self.exness.key_id, &self.exness.private_key, &self.exness.account, &self.exness.gateway) {
            Ok(c) => {
                let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                self.exness.stop = Some(stop.clone());
                self.exness.creds = Some(c.clone());
                self.exness.link = Link::Connecting("Connecting…".into());
                self.hub.exness_connect(c, self.insts.clone(), stop);
            }
            Err(e) => self.exness.link = Link::Failed(e),
        }
    }

    pub fn exness_disconnect(&mut self) {
        if let Some(s) = self.exness.stop.take() {
            s.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.exness.creds = None;
        self.exness.access_point = None;
        self.exness.symbols.clear();
        self.exness.link = Link::Off;
        self.drop_live(CfdSource::Exness);
        self.exness.snap = None;
        self.exness.snap_err = None;
        self.exness.snap_busy = false;
        self.exness.snap_skip = false;
        self.exness.snap_at = None;
        self.exness.order_busy = false;
        self.ticket.confirm = None;
        self.ticket.close_confirm = None;
        self.trade_ask = None;
    }

    /// While the trade panel is on the Exness account: asks for the account state every few seconds.
    fn exness_account_tick(&mut self) {
        if !self.ticket.live {
            self.trade_ask = None;
            // stops that move by themselves need the account read even with the panel on paper
            if self.exness.auto.is_idle() {
                return;
            }
        }
        if self.exness.snap_busy {
            return;
        }
        let due = self.exness.snap_at.map(|t| t.elapsed() >= std::time::Duration::from_secs(3)).unwrap_or(true);
        if let (true, Some(c), Some(ap)) = (due, &self.exness.creds, &self.exness.access_point) {
            self.exness.snap_busy = true;
            self.exness.snap_at = Some(std::time::Instant::now());
            self.hub.exness_snapshot(c.clone(), ap.clone());
        }
    }

    /// Breakeven and trailing on the broker account: when the live Exness price has moved far
    /// enough, the stop of a position with a rule is moved at the broker, one request at a time.
    fn exness_auto_tick(&mut self) {
        if self.exness.order_busy || self.exness.auto.pos.is_empty() || self.exness.auto_pause.map(|t| Instant::now() < t).unwrap_or(false) {
            return;
        }
        let Some((c, ap)) = self.exness_link() else { return };
        let mut found = None;
        for pos in self.exness.snap.iter().flat_map(|s| s.positions.iter()) {
            let Some(rule) = self.exness.auto.pos.get(&pos.id) else { continue };
            let Some(inst) = self.exness.symbols.iter().find(|m| m.1 == pos.instrument).and_then(|m| self.insts.iter().find(|i| i.cfd == m.0)) else { continue };
            // only the broker's own fresh price moves a real stop
            let Some((bid, ask)) = self.source_quote(inst.cfd, CfdSource::Exness) else { continue };
            if let Some(sl) = crate::exness::auto_stop(pos, rule, bid, ask, inst.digits) {
                found = Some((pos.clone(), sl));
                break;
            }
        }
        let Some((before, sl)) = found else { return };
        if let Some(p) = self.exness.snap.as_mut().and_then(|s| s.positions.iter_mut().find(|p| p.id == before.id)) {
            p.sl = Some(sl);
        }
        self.exness.order_busy = true;
        self.exness.last_result = None;
        self.exness.auto_sent = true;
        let tp = before.tp;
        self.hub.exness_protect(c, ap, before, Some(sl), tp);
    }

    /// Switches a position's self-moving stop on (from the chosen exit template) or off.
    pub fn toggle_auto(&mut self, key: PosKey) {
        let has = match &key {
            PosKey::Paper(id) => self.paper.positions.iter().any(|p| p.id == *id && p.rule.is_some()),
            PosKey::Exness(id) => self.exness.auto.pos.contains_key(id),
        };
        if has {
            match &key {
                PosKey::Paper(id) => self.paper.set_rule(*id, None),
                PosKey::Exness(id) => {
                    self.exness.auto.pos.remove(id);
                }
            }
            return self.toast("The stop of this position no longer moves by itself", false);
        }
        let cfd = match &key {
            PosKey::Paper(id) => self.paper.positions.iter().find(|p| p.id == *id).map(|p| p.symbol.clone()),
            PosKey::Exness(id) => self.exness.snap.iter().flat_map(|s| s.positions.iter()).find(|p| p.id == *id).and_then(|p| self.exness.symbols.iter().find(|m| m.1 == p.instrument)).map(|m| m.0.to_string()),
        };
        let Some(digits) = cfd.and_then(|c| self.insts.iter().find(|i| i.cfd == c)).map(|i| i.digits) else { return };
        let Some(rule) = self.ticket.tpl.and_then(|k| self.exit_tpls.get(k)).and_then(|t| t.rule(10f64.powi(-(digits as i32)))) else {
            return self.toast("Choose an exit template with a breakeven or a following stop first", true);
        };
        match key {
            PosKey::Paper(id) => self.paper.set_rule(id, Some(rule)),
            PosKey::Exness(id) => {
                self.exness.auto.pos.insert(id, rule);
            }
        }
        self.toast("The stop of this position now moves by itself", false);
    }

    /// The account the trade panel is on, as the risk limits name it.
    pub fn risk_key(&self) -> String {
        match (&self.exness.creds, self.ticket.live) {
            (Some(c), true) => format!("exness:{}", c.account),
            _ => "paper".to_string(),
        }
    }

    /// Follows each account's day against the risk limits; hitting one blocks new orders.
    fn risk_tick(&mut self) {
        if !self.risk.on {
            return;
        }
        let now = chrono::Utc::now().timestamp();
        let day_of = |t: i64| (t + crate::fmt::tz_offset(t)).div_euclid(86_400);
        let day = day_of(now);
        let mut open = 0.0;
        for p in &self.paper.positions {
            if let (Some(i), Some(q)) = (self.insts.iter().find(|i| i.cfd == p.symbol), self.quote_for(&p.symbol)) {
                open += crate::trade::pnl_usd(i, p.side, p.lots, p.entry, if p.side == Side::Buy { q.0 } else { q.1 });
            }
        }
        let today = self.paper.history.iter().filter(|c| day_of(c.closed) == day);
        let realized: f64 = today.clone().map(|c| c.pnl).sum();
        let losses = today.filter(|c| c.pnl < 0.0).count();
        let (balance, mut hit) = (self.paper.balance, None);
        if self.risk_days.entry("paper".into()).or_default().update(&self.risk, day, balance - realized, balance + open, Some(losses)) {
            hit = Some("paper");
        }
        if let (Some(sn), Some(c)) = (&self.exness.snap, &self.exness.creds) {
            if self.risk_days.entry(format!("exness:{}", c.account)).or_default().update(&self.risk, day, sn.equity, sn.equity, None) {
                hit = Some("Exness");
            }
        }
        if let Some(name) = hit {
            self.toast(format!("Risk limit hit on the {} account: new orders are blocked until tomorrow", name), true);
        }
    }

    /// Positions drawn on the chart of `cfd`: the broker's while trading on Exness, otherwise paper.
    pub fn chart_positions(&self, cfd: &str) -> Vec<(PosKey, crate::trade::Position)> {
        if !self.ticket.live {
            return self.paper.positions.iter().filter(|x| x.symbol == cfd).map(|x| (PosKey::Paper(x.id), x.clone())).collect();
        }
        let Some(sym) = self.exness.symbols.iter().find(|m| m.0 == cfd).map(|m| m.1.as_str()) else { return Vec::new() };
        let Some(snap) = &self.exness.snap else { return Vec::new() };
        snap.positions
            .iter()
            .filter(|x| x.instrument == sym)
            .map(|x| (PosKey::Exness(x.id.clone()), crate::trade::Position { id: 0, symbol: cfd.to_string(), side: if x.buy { Side::Buy } else { Side::Sell }, lots: x.volume, entry: x.open_price, sl: x.sl, tp: x.tp, opened: 0, rule: self.exness.auto.pos.get(&x.id).copied() }))
            .collect()
    }

    /// Waiting orders drawn on the chart of `cfd`.
    pub fn chart_orders(&self, cfd: &str) -> Vec<(PosKey, crate::trade::Pending)> {
        if !self.ticket.live {
            return self.paper.orders.iter().filter(|x| x.symbol == cfd).map(|x| (PosKey::Paper(x.id), x.clone())).collect();
        }
        let Some(sym) = self.exness.symbols.iter().find(|m| m.0 == cfd).map(|m| m.1.as_str()) else { return Vec::new() };
        let Some(snap) = &self.exness.snap else { return Vec::new() };
        snap.orders
            .iter()
            .filter(|x| x.instrument == sym)
            .map(|x| (PosKey::Exness(x.id.clone()), crate::trade::Pending { id: 0, symbol: cfd.to_string(), side: if x.buy { Side::Buy } else { Side::Sell }, stop: x.stop, lots: x.volume, price: x.price, sl: x.sl, tp: x.tp, rule: self.exness.auto.ord.get(&x.id).map(|r| r.2) }))
            .collect()
    }

    /// Bid and ask of any instrument of the list, as well as they are known.
    pub fn quote_for(&self, cfd: &str) -> Option<(f64, f64)> {
        if cfd == self.inst().cfd && !self.md.cfd.is_empty() {
            return Some(self.bid_ask());
        }
        if let Some(q) = self.live_quote(cfd) {
            return Some(q);
        }
        let spread = self.insts.iter().find(|i| i.cfd == cfd).map(|i| i.spread).unwrap_or(0.0);
        self.quotes.get(cfd).map(|q| (q.0 - spread / 2.0, q.0 + spread / 2.0))
    }

    /// The broker's own live price of the charted symbol; none during a replay or while the
    /// chart is priced by another source.
    pub fn broker_quote(&self) -> Option<(f64, f64)> {
        if self.replay.is_some() || self.cfd_src != CfdSource::Exness {
            return None;
        }
        self.source_quote(self.inst().cfd, CfdSource::Exness)
    }

    /// This chart's volume comes from Binance: a crypto instrument, unless switched off or on demo.
    pub fn binance_here(&self) -> bool {
        self.crypto_binance && self.fut_src != FutSource::Demo && crate::binance::symbol_for(self.inst()).is_some()
    }

    /// Starts the Binance live stream when a chart needs it and it is not running.
    fn binance_start(&mut self) {
        if self.bin_stop.is_some() || self.shot_path.is_some() && !self.bin_shot {
            return;
        }
        let Some(symbol) = crate::binance::symbol_for(self.inst()) else { return };
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.hub.binance_stream(symbol, stop.clone());
        self.bin_stop = Some(stop);
        self.bin_link = Link::Connecting("connecting to the Binance live stream…".into());
    }

    /// Puts the live prints on the charts a few times a second, and ends the stream once no
    /// chart of the window shows a Binance instrument.
    fn binance_tick(&mut self) {
        if self.bin_stop.is_none() {
            return;
        }
        let wanted = self.crypto_binance && self.fut_src != FutSource::Demo && (crate::binance::symbol_for(self.inst()).is_some() || self.panes.iter().flatten().any(|p| crate::binance::symbol_for(&self.insts[p.sel.min(self.insts.len() - 1)]).is_some()));
        if !wanted {
            if let Some(stop) = self.bin_stop.take() {
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            self.bin_link = Link::Off;
            return;
        }
        if self.bin_dirty && self.bin_at.elapsed() > std::time::Duration::from_millis(300) {
            self.bin_dirty = false;
            self.bin_at = Instant::now();
            self.each_chart(|a| {
                if a.binance_here() && a.replay.is_none() && !a.fut_hist.is_empty() && a.merge_binance(false) {
                    a.rebuild(false);
                }
            });
        }
    }

    /// Puts the Binance prints on this chart. `full` builds the chart's bars and tape from the
    /// read history and every live print (once per load); otherwise only the prints that came
    /// since the last call are added, so a long tape costs nothing between loads. True when
    /// something changed.
    fn merge_binance(&mut self, full: bool) -> bool {
        if self.replay.is_some() || self.fut_hist.is_empty() {
            return false;
        }
        let tf = self.tf;
        let live_from = self.live_from;
        let add = |bars: &mut Vec<Bar>, tr: &Trade| {
            let t = tf.bucket(tr.t);
            let d = if tr.buy { tr.size } else { -tr.size };
            match bars.last_mut() {
                Some(b) if b.t == t => {
                    b.h = b.h.max(tr.price);
                    b.l = b.l.min(tr.price);
                    b.c = tr.price;
                    b.v += tr.size;
                    b.delta += d;
                }
                Some(b) if b.t > t => {}
                _ => bars.push(Bar { t, o: tr.price, h: tr.price, l: tr.price, c: tr.price, v: tr.size, delta: d, delta_is_real: true }),
            }
        };
        let Some(l) = self.fut_live.get(&self.md.fut_symbol) else {
            if full {
                self.md.trades = self.tick_hist.clone();
                self.md.tape_from = self.hist_from;
                self.live_pos = 0;
            }
            return full;
        };
        let end = l.dropped + l.trades.len();
        if !full && self.live_pos >= l.dropped && self.live_pos <= end {
            // only what is new
            let fresh = &l.trades[self.live_pos - l.dropped..];
            if fresh.is_empty() {
                return false;
            }
            for tr in fresh.iter().filter(|t| t.t > live_from) {
                add(&mut self.md.fut, tr);
            }
            self.md.trades.extend_from_slice(fresh);
            self.live_pos = end;
            trim_tape(&mut self.md);
            return true;
        }
        // the tape: the read history up to the first live print, then every live print
        let first = l.trades.first().map(|t| t.t).unwrap_or(i64::MAX);
        let mut all: Vec<Trade> = self.tick_hist.iter().filter(|t| t.t < first).cloned().collect();
        all.extend_from_slice(&l.trades);
        // the read history counts as complete only where it runs up to the live prints
        let joined = self.tick_hist.last().map(|t| t.t >= first - 30).unwrap_or(false);
        self.md.tape_from = if l.trades.is_empty() || joined && self.hist_from.is_some() { self.hist_from } else { l.trades.first().map(|t| t.t + 1) };
        // The bars: the candles as read, and the forming one counted from the prints themselves
        // where every print of it is known. (Candles are read a few seconds before the prints, so
        // adding "the prints since" to the read candle would miss or repeat those seconds.)
        let mut bars = self.fut_hist.clone();
        let forming = bars.last().map(|b| b.t).unwrap_or(i64::MAX);
        if self.md.tape_from.map(|f| f <= forming).unwrap_or(false) && all.last().map(|t| t.t >= forming).unwrap_or(false) {
            bars.pop();
            self.live_from = i64::MIN;
            for tr in &all[all.partition_point(|t| t.t < forming)..] {
                add(&mut bars, tr);
            }
        } else {
            for tr in l.trades.iter().filter(|t| t.t > live_from) {
                add(&mut bars, tr);
            }
        }
        self.md.fut = bars;
        self.md.trades = all;
        self.live_pos = end;
        trim_tape(&mut self.md);
        true
    }

    /// This chart's volume comes from Rithmic.
    pub fn rithmic_here(&self) -> bool {
        self.fut_src == FutSource::Rithmic && !self.binance_here()
    }

    fn exness_link(&self) -> Option<(crate::exness::Creds, String)> {
        match (&self.exness.creds, &self.exness.access_point) {
            (Some(c), Some(ap)) => Some((c.clone(), ap.clone())),
            _ => None,
        }
    }

    /// The ticket as an order of `side`: market when the price field is empty, otherwise a limit
    /// or a stop. Stop and target are turned into prices and checked against the entry.
    pub fn ticket_order(&self, side: Side, bid: f64, ask: f64) -> Result<PendingOrder, String> {
        use crate::trade::{is_stop_order, level_price};
        let inst = self.inst();
        let k = 10f64.powi(inst.digits as i32);
        let price = parse_px(&self.ticket.price).map_err(|_| "Order price is not a number".to_string())?.map(|x| (x * k).round() / k);
        let entry = price.unwrap_or(if side == Side::Buy { ask } else { bid });
        if !(entry > 0.0) {
            return Err("No price yet".into());
        }
        if let Some(p) = price {
            if p >= bid && p <= ask {
                return Err("The order price is at the market: clear it to trade at market".into());
            }
        }
        let level = |text: &str, is_sl: bool| -> Result<Option<f64>, String> {
            let v = parse_px(text).map_err(|_| format!("{} is not a number", if is_sl { "Stop" } else { "Target" }))?;
            Ok(v.map(|v| (level_price(inst, side, self.ticket.lots, entry, v, self.ticket.unit, is_sl) * k).round() / k))
        };
        let (sl, tp) = (level(&self.ticket.sl, true)?, level(&self.ticket.tp, false)?);
        // the exit template fills in what the ticket leaves empty
        let tpl = self.ticket.tpl.and_then(|n| self.exit_tpls.get(n));
        let away = |points: f64, is_sl: bool| (points > 0.0).then(|| ((entry + side.sign() * if is_sl { -1.0 } else { 1.0 } * points / k) * k).round() / k);
        let sl = sl.or(tpl.and_then(|t| away(t.sl, true)));
        let tp = tp.or(tpl.and_then(|t| away(t.tp, false)));
        let rule = tpl.and_then(|t| t.rule(1.0 / k));
        let word = |below: bool| if below { "below" } else { "above" };
        if sl.map(|s| (s - entry) * side.sign() >= 0.0 || s <= 0.0).unwrap_or(false) {
            return Err(format!("Stop of a {} must be {} the entry", side.label(), word(side == Side::Buy)));
        }
        if tp.map(|t| (t - entry) * side.sign() <= 0.0 || t <= 0.0).unwrap_or(false) {
            return Err(format!("Target of a {} must be {} the entry", side.label(), word(side == Side::Sell)));
        }
        Ok(PendingOrder { side, symbol: inst.cfd.to_string(), lots: self.ticket.lots, price, stop: price.map(|p| is_stop_order(side, p, bid, ask)).unwrap_or(false), sl, tp, rule })
    }

    /// Sends an order: to the paper account, or to the broker while the panel is on Exness.
    pub fn submit_order(&mut self, o: PendingOrder, bid: f64, ask: f64) {
        // the order was prepared for one symbol and is sent with the bid / ask of the chart
        let want = if self.ticket.live { self.exness.symbols.iter().find(|m| m.0 == self.inst().cfd).map(|m| m.1.clone()) } else { Some(self.inst().cfd.to_string()) };
        if want.as_deref() != Some(o.symbol.as_str()) {
            return self.toast("The chart changed since this order was prepared: set it up again", true);
        }
        // a closed market takes no market order; a waiting order is kept for the open
        // (a replay and the demo feed have prices of their own)
        if self.replay.is_none() && self.cfd_src != CfdSource::Demo {
            if let Some(opens) = crate::data::closed_note(self.inst(), chrono::Utc::now().timestamp()) {
                if o.price.is_none() {
                    return self.toast(format!("The market is closed: {} opens {}", self.inst().cfd, opens), true);
                }
                self.toast(format!("The market is closed: the order waits for the open, {}", opens), false);
            }
        }
        let buy = o.side == Side::Buy;
        if self.risk.on {
            let open = if self.ticket.live { self.exness.snap.as_ref().map(|s| s.positions.len() + s.orders.len()).unwrap_or(0) } else { self.paper.positions.len() + self.paper.orders.len() };
            let day = self.risk_days.get(&self.risk_key()).cloned().unwrap_or_default();
            if let Err(e) = crate::trade::risk_check(&self.risk, &day, o.lots, open) {
                return self.toast(e, true);
            }
        }
        if self.ticket.live {
            let Some((c, ap)) = self.exness_link() else { return };
            if let Some(r) = o.rule {
                self.exness.auto.expect(o.symbol.clone(), buy, r, o.price.is_some(), Instant::now());
            }
            self.exness.order_busy = true;
            self.exness.last_result = None;
            match o.price {
                None => self.hub.exness_open(c, ap, o.symbol.clone(), buy, o.lots, o.sl, o.tp, bid, ask),
                Some(p) => self.hub.exness_place(c, ap, o.symbol.clone(), buy, o.stop, o.lots, p, o.sl, o.tp),
            }
        } else {
            let inst = self.inst().clone();
            let now = chrono::Utc::now().timestamp();
            let id = self.paper.next_id();
            let res = match o.price {
                None => self.paper.open(&inst, o.side, o.lots, bid, ask, o.sl, o.tp, now).map(|_| format!("{} {} {:.2} at {}", o.side.label(), inst.cfd, o.lots, crate::fmt::price(if buy { ask } else { bid }, inst.digits))),
                Some(p) => self.paper.place(&inst, o.side, o.lots, p, o.sl, o.tp, bid, ask).map(|_| format!("{} {} {:.2} at {}", crate::trade::order_label(o.side, o.stop), inst.cfd, o.lots, crate::fmt::price(p, inst.digits))),
            };
            match res {
                Ok(text) => {
                    self.paper.set_rule(id, o.rule);
                    self.toast(text, false)
                }
                Err(e) => return self.toast(e, true),
            }
        }
        // a waiting order's price is used once
        if o.price.is_some() {
            self.ticket.price.clear();
        }
    }

    /// A market order of the ticket's size, with the ticket's stop, target and exit template:
    /// what a trading hotkey sends. On the broker account with confirmations on it only fills
    /// in the confirmation card.
    pub fn market_order(&mut self, side: Side) {
        let inst = self.inst().clone();
        let live = self.ticket.live;
        // one request to the broker at a time
        if live && self.exness.order_busy {
            return self.toast("Wait: the previous request to Exness is still being answered", true);
        }
        if live && self.exness_link().is_none() {
            return self.toast("Exness is not connected", true);
        }
        let quote = if live {
            if self.cfd_src == CfdSource::Exness { self.source_quote(inst.cfd, CfdSource::Exness) } else { None }
        } else if self.md.cfd.is_empty() {
            None
        } else {
            Some(self.bid_ask())
        };
        let Some((bid, ask)) = quote else { return self.toast(if live { "No live Exness price yet" } else { "No price yet" }, true) };
        let symbol = if live { self.exness.symbols.iter().find(|m| m.0 == inst.cfd).map(|m| m.1.clone()) } else { Some(inst.cfd.to_string()) };
        let Some(symbol) = symbol else { return self.toast("This symbol is not offered through the Exness API", true) };
        let typed = std::mem::take(&mut self.ticket.price);
        let res = self.ticket_order(side, bid, ask);
        self.ticket.price = typed;
        match res {
            Err(e) => self.toast(e, true),
            Ok(mut o) => {
                o.symbol = symbol;
                if live && self.ticket.confirm_orders {
                    self.ticket.confirm = Some(o);
                    self.dock = Some(Dock::Trade);
                    self.fullscreen = false;
                } else {
                    self.submit_order(o, bid, ask);
                }
            }
        }
    }

    /// A bound key was pressed.
    pub fn hotkey_action(&mut self, slot: usize) {
        let cfd = self.inst().cfd;
        if self.ticket.live && self.exness.order_busy {
            return self.toast("Wait: the previous request to Exness is still being answered", true);
        }
        match slot {
            0 => self.market_order(Side::Buy),
            1 => self.market_order(Side::Sell),
            2 => {
                if self.ticket.live && self.ticket.confirm_orders {
                    return self.toast("Closing by a key is off while \"Ask before a new order or a close\" is ticked", true);
                }
                let keys: Vec<PosKey> = self.chart_positions(cfd).into_iter().map(|x| x.0).collect();
                if keys.is_empty() {
                    return self.toast(format!("No open position on {}", cfd), false);
                }
                for k in keys {
                    self.close_now(&k, None);
                }
            }
            _ => {
                let keys: Vec<PosKey> = self.chart_orders(cfd).into_iter().map(|x| x.0).collect();
                if keys.is_empty() {
                    return self.toast(format!("No waiting order on {}", cfd), false);
                }
                for k in keys {
                    self.trade_cancel(k);
                }
            }
        }
    }

    /// A click on a price of the DOM ladder: a waiting order of the ticket's size (with the
    /// ticket's stop and target) at that price. On the broker account it is never sent from
    /// here: it goes to the confirmation card of the Trade panel.
    pub fn dom_order(&mut self, side: Side, px: f64) {
        let inst = self.inst().clone();
        let live = self.ticket.live;
        if live && self.exness_link().is_none() {
            return self.toast("Exness is not connected", true);
        }
        let quote = if live {
            if self.cfd_src == CfdSource::Exness { self.source_quote(inst.cfd, CfdSource::Exness) } else { None }
        } else if self.md.cfd.is_empty() {
            None
        } else {
            Some(self.bid_ask())
        };
        let Some((bid, ask)) = quote else { return self.toast(if live { "No live Exness price yet" } else { "No price yet" }, true) };
        let symbol = if live { self.exness.symbols.iter().find(|m| m.0 == inst.cfd).map(|m| m.1.clone()) } else { Some(inst.cfd.to_string()) };
        let Some(symbol) = symbol else { return self.toast("This symbol is not offered through the Exness API", true) };
        let typed = std::mem::replace(&mut self.ticket.price, format!("{:.*}", inst.digits as usize, px));
        let res = self.ticket_order(side, bid, ask);
        self.ticket.price = typed.clone();
        match res {
            Err(e) => self.toast(e, true),
            Ok(mut o) => {
                o.symbol = symbol;
                if live {
                    self.ticket.confirm = Some(o);
                    self.dock = Some(Dock::Trade);
                    self.fullscreen = false;
                } else {
                    self.submit_order(o, bid, ask);
                    self.ticket.price = typed;
                }
            }
        }
    }

    /// A trade level was set on the chart (`Some`) or removed (`None`). It is applied at once,
    /// on the paper account and at the broker alike.
    pub fn trade_level(&mut self, line: TradeLine, px: Option<f64>, bid: f64, ask: f64) {
        let inst = self.inst().clone();
        let k = 10f64.powi(inst.digits as i32);
        let px = px.map(|x| (x * k).round() / k);
        let show = |x: f64| format!("{:.*}", inst.digits, x);
        let (key, is_sl) = match line {
            TradeLine::TicketPx => {
                self.ticket.price = px.map(show).unwrap_or_default();
                return;
            }
            TradeLine::TicketSl => {
                self.ticket.sl = px.map(show).unwrap_or_default();
                return;
            }
            TradeLine::TicketTp => {
                self.ticket.tp = px.map(show).unwrap_or_default();
                return;
            }
            TradeLine::Order(key) => {
                if let Some(x) = px {
                    self.trade_move_order(key, x, bid, ask);
                }
                return;
            }
            TradeLine::Sl(k) => (k, true),
            TradeLine::Tp(k) => (k, false),
        };
        let Some((_, pos)) = self.chart_positions(inst.cfd).into_iter().find(|x| x.0 == key) else { return };
        let (bid, ask) = if matches!(key, PosKey::Exness(_)) {
            match self.broker_quote() {
                Some(q) => q,
                None => return self.toast("No live Exness price: the level was not changed", true),
            }
        } else {
            (bid, ask)
        };
        let (old, sl, tp) = if is_sl { (pos.sl, px, pos.tp) } else { (pos.tp, pos.sl, px) };
        if old.map(show) == px.map(show) {
            return;
        }
        if let Err(e) = crate::trade::check_levels(pos.side, bid, ask, if is_sl { px } else { None }, if is_sl { None } else { px }) {
            self.toast(e, true);
            return;
        }
        match key {
            PosKey::Paper(id) => self.paper.set_levels(id, sl, tp),
            PosKey::Exness(id) => {
                let Some((c, ap)) = self.exness_link() else { return };
                let Some(ep) = self.exness.snap.as_mut().and_then(|s| s.positions.iter_mut().find(|p| p.id == id)) else { return };
                let before = ep.clone();
                // shown at once; the next account read is the truth
                ep.sl = sl;
                ep.tp = tp;
                self.exness.order_busy = true;
                self.exness.last_result = None;
                self.hub.exness_protect(c, ap, before, sl, tp);
            }
        }
    }

    /// A waiting order was dragged to another price.
    pub fn trade_move_order(&mut self, key: PosKey, price: f64, bid: f64, ask: f64) {
        let (bid, ask) = if matches!(key, PosKey::Exness(_)) {
            match self.broker_quote() {
                Some(q) => q,
                None => return self.toast("No live Exness price: the order was not moved", true),
            }
        } else {
            (bid, ask)
        };
        if price >= bid && price <= ask {
            return self.toast("The order price is at the market", true);
        }
        match key {
            PosKey::Paper(id) => {
                if let Err(e) = self.paper.move_order(id, price, bid, ask) {
                    self.toast(e, true);
                }
            }
            PosKey::Exness(id) => {
                let Some((c, ap)) = self.exness_link() else { return };
                let Some(o) = self.exness.snap.as_mut().and_then(|s| s.orders.iter_mut().find(|o| o.id == id)) else { return };
                // a limit stays a limit at the broker: it may not cross the market
                let side = if o.buy { Side::Buy } else { Side::Sell };
                let was_stop = o.stop;
                if crate::trade::is_stop_order(side, price, bid, ask) != was_stop {
                    return self.toast(format!("A {} order cannot be moved across the price: cancel it and place a new one", if was_stop { "stop" } else { "limit" }), true);
                }
                o.price = price;
                let instrument = o.instrument.clone();
                self.exness.order_busy = true;
                self.exness.last_result = None;
                self.hub.exness_move_order(c, ap, instrument, id, price);
            }
        }
    }

    /// Cancels a waiting order.
    pub fn trade_cancel(&mut self, key: PosKey) {
        match key {
            PosKey::Paper(id) => self.paper.cancel(id),
            PosKey::Exness(id) => {
                let Some((c, ap)) = self.exness_link() else { return };
                if let Some(s) = self.exness.snap.as_mut() {
                    s.orders.retain(|o| o.id != id);
                }
                self.exness.order_busy = true;
                self.exness.last_result = None;
                self.hub.exness_cancel(c, ap, id);
            }
        }
    }

    /// Closes a position at market now: all of it, or `lots` of it.
    pub fn close_now(&mut self, key: &PosKey, lots: Option<f64>) {
        match key {
            PosKey::Paper(id) => {
                let Some(pos) = self.paper.positions.iter().find(|p| p.id == *id).cloned() else { return };
                let Some(pi) = self.insts.iter().find(|i| i.cfd == pos.symbol).cloned() else { return };
                let Some((b, a)) = self.quote_for(pi.cfd) else {
                    return self.toast(format!("No price for {} right now: open its chart to close the position", pi.cfd), true);
                };
                let now = chrono::Utc::now().timestamp();
                match lots {
                    Some(l) => self.paper.close_part(*id, l, &pi, b, a, now),
                    None => self.paper.close(*id, &pi, b, a, now, "manual"),
                }
            }
            PosKey::Exness(id) => {
                let Some((c, ap)) = self.exness_link() else { return };
                let Some(instrument) = self.exness.snap.as_ref().and_then(|s| s.positions.iter().find(|p| p.id == *id)).map(|p| p.instrument.clone()) else {
                    return self.toast("That position is no longer open", true);
                };
                self.exness.order_busy = true;
                self.exness.last_result = None;
                self.hub.exness_close(c, ap, id.clone(), lots.map(|l| (instrument, l)));
            }
        }
    }

    /// The close button of a position on the chart.
    pub fn trade_close(&mut self, key: PosKey) {
        if self.ticket.live && self.ticket.confirm_orders {
            let cfd = self.inst().cfd;
            let Some((_, pos)) = self.chart_positions(cfd).into_iter().find(|x| x.0 == key) else { return };
            self.trade_ask = Some(TradeAsk { key, text: format!("Close {} {:.2} {} at market?", pos.side.label(), pos.lots, cfd), price: pos.entry });
        } else {
            self.close_now(&key, None);
        }
    }

    /// The person answered yes to the question on the chart.
    pub fn trade_confirm(&mut self) {
        if let Some(a) = self.trade_ask.take() {
            self.close_now(&a.key, None);
        }
    }

    // ---------------------------------------------------------------- AllTick

    pub fn alltick_connect(&mut self) {
        self.alltick_disconnect();
        if self.alltick.token.trim().is_empty() {
            self.alltick.link = Link::Failed("enter the token".into());
            return;
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        self.alltick.stop = Some(stop.clone());
        self.alltick.subs = Some(tx);
        self.alltick.wanted.clear();
        self.alltick.link = Link::Connecting("Connecting…".into());
        self.hub.alltick_connect(self.alltick.token.trim().to_string(), rx, stop);
        self.alltick_subscribe();
    }

    pub fn alltick_disconnect(&mut self) {
        if let Some(s) = self.alltick.stop.take() {
            s.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.alltick.subs = None;
        self.alltick.wanted.clear();
        self.alltick.link = Link::Off;
        self.drop_live(CfdSource::AllTick);
    }

    /// The free plan streams five symbols: the charted one first, then the other tabs', then
    /// the watchlist in order. Called whenever the charted symbol changes.
    pub fn alltick_subscribe(&mut self) {
        let Some(tx) = &self.alltick.subs else { return };
        let mut want: Vec<usize> = vec![self.sel];
        want.extend(self.panes.iter().flatten().map(|p| p.sel.min(self.insts.len() - 1)));
        for (k, t) in self.tabs.iter().enumerate() {
            if k != self.tab {
                want.push(t.sym.min(self.insts.len() - 1));
            }
        }
        want.extend(0..self.insts.len());
        let mut list: Vec<&'static str> = Vec::new();
        for k in want {
            let c = self.insts[k].cfd;
            if !list.contains(&c) && list.len() < crate::alltick::FREE_SYMBOLS {
                list.push(c);
            }
        }
        if list != self.alltick.wanted {
            let msg: Vec<(&'static str, String)> = list.iter().map(|c| (*c, crate::alltick::code(self.insts.iter().find(|i| i.cfd == *c).unwrap()).to_string())).collect();
            if tx.send(msg).is_ok() {
                self.alltick.wanted = list;
            }
        }
    }

    // ---------------------------------------------------------------- OANDA

    pub fn oanda_connect(&mut self) {
        self.oanda_disconnect();
        if self.oanda.token.trim().is_empty() {
            self.oanda.link = Link::Failed("enter the access token".into());
            return;
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.oanda.stop = Some(stop.clone());
        self.oanda.link = Link::Connecting("Connecting…".into());
        self.hub.oanda_connect(self.oanda.live, self.oanda.token.trim().to_string(), self.insts.clone(), stop);
    }

    pub fn oanda_disconnect(&mut self) {
        if let Some(s) = self.oanda.stop.take() {
            s.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.oanda.link = Link::Off;
        self.drop_live(CfdSource::Oanda);
    }

    /// A live tick: moves the watchlist, the trade ticket and — on an OANDA chart — the last candle.
    fn on_tick(&mut self, src: CfdSource, cfd: &'static str, bid: f64, ask: f64, t: i64) {
        let running = match src {
            CfdSource::Oanda => self.oanda.stop.is_some(),
            CfdSource::AllTick => self.alltick.stop.is_some(),
            CfdSource::Exness => self.exness.stop.is_some(),
            _ => false,
        };
        if !running {
            return;
        }
        // a second provider's stream does not overwrite the quote of the chart's own source
        let own = src != self.cfd_src && self.source_quote(cfd, self.cfd_src).is_some();
        if !own {
            self.live.insert(cfd, LiveQuote { bid, ask, src, at: Instant::now() });
        }
        let mid = (bid + ask) / 2.0;
        if let Some(q) = self.quotes.get_mut(cfd) {
            q.0 = mid;
        }
        if cfd != self.inst().cfd || self.cfd_src != src || self.md.cfd_estimated || self.cfd_loading || self.replay.is_some() {
            return;
        }
        let bucket = self.tf.bucket(t);
        // candles carried by the live future while the source was silent give way to its ticks:
        // a real bar pushed after them would leave them in the series for good
        let had_tail = self.cfd_tail > 0;
        if had_tail {
            crate::data::strip_live_tail(self.raw_cfd.as_mut().unwrap_or(&mut self.md.cfd));
            self.cfd_tail = 0;
        }
        if let Some(raw) = self.raw_cfd.as_mut() {
            // bars of another kind are shown: the tick goes into the time bar underneath, and the
            // bar on screen follows the price until the next time bar builds them again
            match raw.last_mut() {
                Some(b) if b.t == bucket => {
                    b.h = b.h.max(mid);
                    b.l = b.l.min(mid);
                    b.c = mid;
                    b.v += 1.0;
                    if let Some(v) = self.md.cfd.last_mut() {
                        v.h = v.h.max(mid);
                        v.l = v.l.min(mid);
                        v.c = mid;
                    }
                    self.dirty = true;
                    if had_tail {
                        self.rebuild(false);
                    }
                }
                Some(b) if bucket > b.t => {
                    raw.push(Bar { t: bucket, o: mid, h: mid, l: mid, c: mid, v: 1.0, delta: 0.0, delta_is_real: false });
                    self.rebuild(false);
                }
                _ => {}
            }
            return;
        }
        match self.md.cfd.last_mut() {
            Some(b) if b.t == bucket => {
                b.h = b.h.max(mid);
                b.l = b.l.min(mid);
                b.c = mid;
                b.v += 1.0;
                self.dirty = true;
                if had_tail {
                    self.rebuild(false);
                }
            }
            Some(b) if bucket > b.t => {
                let at_edge = self.right_edge >= self.md.cfd.len() as f64;
                self.md.cfd.push(Bar { t: bucket, o: mid, h: mid, l: mid, c: mid, v: 1.0, delta: 0.0, delta_is_real: false });
                self.rebuild(false);
                if at_edge {
                    self.right_edge += 1.0;
                }
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------------- Rithmic

    pub fn rithmic_fetch_systems(&mut self) {
        let url = self.rith.url.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.rith.systems_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(RithmicClient::list_systems(&url));
        });
    }

    pub fn rithmic_connect(&mut self) {
        if self.rith.user.trim().is_empty() || self.rith.password.is_empty() {
            self.rith.link = Link::Failed("enter the Rithmic user and password".into());
            return;
        }
        self.rithmic_disconnect();
        self.rith.plants = 0;
        self.rith.link = Link::Connecting("Connecting…".into());
        self.rith.client = Some(RithmicClient::connect(RithmicConfig {
            url: self.rith.url.trim().to_string(),
            system: self.rith.system.clone(),
            user: self.rith.user.trim().to_string(),
            password: self.rith.password.clone(),
            app_name: "rdrflow terminal".into(),
            app_version: env!("CARGO_PKG_VERSION").into(),
        }));
    }

    pub fn rithmic_disconnect(&mut self) {
        if let Some(c) = self.rith.client.take() {
            c.disconnect();
        }
        self.rith.link = Link::Off;
        self.rith.subscribed.clear();
        self.rith.waiting_front = None;
        self.fut_live.retain(|k, _| crate::binance::is_symbol(k));
    }

    fn request_rithmic(&mut self) {
        let inst = self.inst().clone();
        if !self.rith.link.is_on() || self.rith.client.is_none() {
            self.fut_loading = false;
            self.fut_err = Some("Rithmic is not connected (Connections panel)".into());
            return;
        }
        self.fut_loading = true;
        let Some(symbol) = self.rith.front.get(inst.fut_root).cloned() else {
            self.rith.waiting_front = Some((inst.fut_root.to_string(), self.gen));
            if let Some(c) = &self.rith.client {
                c.front_month(inst.fut_root, inst.exchange);
            }
            return;
        };
        // what the connection already collected for this contract shows at once
        self.md.fut_symbol = symbol.clone();
        self.md.fut_volume_real = true;
        self.md.fut_delta_real = true;
        self.md.fut_note = format!("Rithmic · {}", self.rith.system);
        self.merge_live(true);
        let c = self.rith.client.as_ref().unwrap();
        let now = chrono::Utc::now().timestamp();
        // daily bars also feed the weekly chart; everything else is asked at its own period
        let period = if self.tf == Timeframe::W1 { 86400 } else { self.tf.secs() };
        let from = now - (period * 1500).min(3 * 365 * 86400);
        c.time_bars(self.gen * 4, &symbol, inst.exchange, period, from, now + 60);
        if self.tf.secs() > 60 && self.tf.secs() <= 3600 {
            c.time_bars(self.gen * 4 + 1, &symbol, inst.exchange, 60, now - (self.tf.secs() * 300).min(5 * 86400), now + 60);
        }
        if self.tf.secs() <= 3600 {
            c.ticks(self.gen * 4 + 2, &symbol, inst.exchange, now - (self.tf.secs() * 40).min(6 * 3600), now + 60);
        }
        let key = (symbol.clone(), inst.exchange.to_string());
        if !self.rith.subscribed.contains(&key) {
            c.subscribe(&symbol, inst.exchange);
            self.rith.subscribed.push(key);
        }
        if !self.md.fut.is_empty() {
            self.rebuild(false);
        }
    }

    fn rbar(b: &RBar) -> Bar {
        let real = b.bid_volume + b.ask_volume > 0.0;
        Bar { t: b.t, o: b.o, h: b.h, l: b.l, c: b.c, v: b.volume, delta: b.ask_volume - b.bid_volume, delta_is_real: real }
    }

    /// Puts the live data of the charted contract on top of its history: bars per bucket (the
    /// fuller of history and live wins where they overlap) and, with `tape`, the trade list.
    fn merge_live(&mut self, tape: bool) {
        if !self.rithmic_here() || self.replay.is_some() {
            return;
        }
        let Some(l) = self.fut_live.get(&self.md.fut_symbol) else {
            if tape {
                self.md.fut = self.fut_hist.clone();
                self.md.trades = self.tick_hist.clone();
                self.md.tape_from = self.md.trades.first().map(|t| t.t);
            }
            return;
        };
        let tf = self.tf;
        let mut by: std::collections::BTreeMap<i64, Bar> = self.fut_hist.iter().map(|b| (tf.bucket(b.t), Bar { t: tf.bucket(b.t), ..*b })).collect();
        for b in resample(&l.m1, tf) {
            match by.get(&b.t) {
                Some(h) if h.v > b.v => {}
                _ => {
                    by.insert(b.t, b);
                }
            }
        }
        self.md.fut = by.into_values().collect();
        if tape {
            let first_live = l.trades.first().map(|t| t.t).unwrap_or(i64::MAX);
            let mut all: Vec<Trade> = self.tick_hist.iter().filter(|t| t.t < first_live).cloned().collect();
            all.extend(l.trades.iter().cloned());
            self.md.tape_from = all.first().map(|t| t.t);
            self.md.trades = all;
        }
        if !self.md.fut.is_empty() {
            self.fut_loading = false;
            self.fut_err = None;
        }
    }

    /// Futures tick size of a contract symbol (by the root it was resolved from).
    fn tick_of(&self, symbol: &str) -> f64 {
        self.insts.iter().find(|i| self.rith.front.get(i.fut_root).map(|s| s == symbol).unwrap_or(false)).map(|i| i.fut_tick).unwrap_or(0.0)
    }

    fn poll_rithmic(&mut self) {
        if let Some(rx) = &self.rith.systems_rx {
            if let Ok(r) = rx.try_recv() {
                self.rith.systems_rx = None;
                match r {
                    Ok(list) if !list.is_empty() => {
                        if !list.contains(&self.rith.system) {
                            self.rith.system = list[0].clone();
                        }
                        self.toast(format!("Rithmic gateway answers: {}", list.join(", ")), false);
                        self.rith.systems = list;
                    }
                    Ok(_) => self.toast("Rithmic gateway returned no systems", true),
                    Err(e) => self.toast(format!("Rithmic gateway: {}", e), true),
                }
            }
        }
        let mut events = Vec::new();
        if let Some(c) = &self.rith.client {
            while let Ok(e) = c.rx.try_recv() {
                events.push(e);
                if events.len() > 20000 {
                    break;
                }
            }
        }
        let mut live_dirty = false;
        let mut away: Option<usize> = None;
        for e in events {
            if let Some(s) = away.take() {
                self.swap_slot(s);
            }
            let other = match &e {
                RithmicEvent::TimeBars { req, .. } | RithmicEvent::Ticks { req, .. } if *req / 4 != self.gen => self.slot_of_gen(*req / 4),
                _ => None,
            };
            if let Some(s) = other {
                self.swap_slot(s);
                away = Some(s);
            }
            match e {
                RithmicEvent::Status(s) => {
                    if !self.rith.link.is_on() && !matches!(self.rith.link, Link::Failed(_)) {
                        self.rith.link = Link::Connecting(s);
                    }
                }
                RithmicEvent::Systems(_) => {}
                RithmicEvent::LoggedIn { .. } => {
                    self.rith.plants += 1;
                    if self.rith.plants >= 2 {
                        self.rith.link = Link::On(format!("Connected · {}", self.rith.system));
                        // (a plain refresh keeps the bars it has and would not subscribe again)
                        self.each_chart(|a| {
                            if a.rithmic_here() {
                                a.load_data(false);
                                if !a.fut_loading && a.replay.is_none() {
                                    a.fut_loading = true;
                                    a.request_rithmic();
                                }
                            }
                        });
                    }
                }
                RithmicEvent::Symbols { .. } => {} // only the probe searches symbols
                RithmicEvent::FrontMonth { root, symbol, .. } => {
                    self.rith.front.insert(root.clone(), symbol);
                    if self.rith.waiting_front.as_ref().map(|w| w.0 == root).unwrap_or(false) {
                        self.rith.waiting_front = None;
                    }
                    // every chart of the window that waits for this contract
                    self.each_chart(|a| {
                        if a.rithmic_here() && a.fut_loading && a.md.fut.is_empty() && a.inst().fut_root == root {
                            a.request_rithmic();
                        }
                    });
                }
                RithmicEvent::TimeBars { req, symbol, bars, .. } => {
                    if req / 4 != self.gen {
                        continue;
                    }
                    let mut v: Vec<Bar> = bars.iter().map(Self::rbar).collect();
                    if req % 4 == 0 {
                        if self.tf == Timeframe::W1 {
                            v = resample(&v, Timeframe::W1);
                        }
                        self.fut_loading = false;
                        self.fut_err = None;
                        self.md.fut_symbol = symbol;
                        self.md.fut_volume_real = true;
                        if v.is_empty() {
                            // the system keeps no history for this contract (Rithmic Test): bars
                            // are built from the live tape as trades arrive
                            self.md.fut_delta_real = true;
                            self.md.fut_note = format!("Rithmic · {} · no history on this system, bars are built from live trades since connecting", self.rith.system);
                        } else {
                            self.md.fut_delta_real = v.iter().any(|b| b.delta_is_real);
                            if !self.md.fut_delta_real {
                                estimate_delta(&mut v);
                            }
                            self.md.fut_note = format!("Rithmic · {}{}", self.rith.system, if self.md.fut_delta_real { " · real bid/ask volume" } else { " · delta estimated" });
                        }
                        if v.is_empty() && self.tf.secs() > 60 && !self.md.fine.is_empty() {
                            v = resample(&self.md.fine, self.tf);
                            self.md.fut_note = format!("Rithmic · {} · built from 1-minute history", self.rith.system);
                        }
                        self.fut_hist = v;
                        self.merge_live(false);
                    } else {
                        if self.fut_hist.is_empty() && self.tf.secs() > 60 && !v.is_empty() {
                            self.fut_hist = resample(&v, self.tf);
                            self.md.fut_note = format!("Rithmic · {} · built from 1-minute history", self.rith.system);
                            self.merge_live(false);
                        }
                        self.md.fine = v;
                    }
                    self.rebuild(false);
                }
                RithmicEvent::Ticks { req, trades, .. } => {
                    if req / 4 != self.gen || trades.is_empty() {
                        continue;
                    }
                    self.tick_hist = trades.iter().filter_map(|t| t.buy_aggressor.map(|buy| Trade { t: t.t_ns / 1_000_000_000, price: t.price, size: t.size, buy })).collect();
                    self.merge_live(true);
                    self.rebuild(false);
                }
                RithmicEvent::Trade { symbol, trade, .. } => {
                    // every print of every subscribed contract is kept, whatever is on screen
                    let tick = self.tick_of(&symbol);
                    let price = if tick > 0.0 { (trade.price / tick).round() * tick } else { trade.price };
                    let t = trade.t_ns / 1_000_000_000;
                    let d = match trade.buy_aggressor {
                        Some(true) => trade.size,
                        Some(false) => -trade.size,
                        None => 0.0,
                    };
                    let l = self.fut_live.entry(symbol.clone()).or_default();
                    l.tick = tick;
                    l.last = price;
                    let minute = t - t.rem_euclid(60);
                    match l.m1.last_mut() {
                        Some(b) if b.t == minute => {
                            b.h = b.h.max(price);
                            b.l = b.l.min(price);
                            b.c = price;
                            b.v += trade.size;
                            b.delta += d;
                        }
                        _ => l.m1.push(Bar { t: minute, o: price, h: price, l: price, c: price, v: trade.size, delta: d, delta_is_real: true }),
                    }
                    if l.m1.len() > 20_000 {
                        l.m1.drain(..5_000);
                    }
                    let known = trade.buy_aggressor.map(|buy| Trade { t, price, size: trade.size, buy });
                    match known {
                        Some(tr) => {
                            l.trades.push(tr);
                            if l.trades.len() > 300_000 {
                                l.trades.drain(..60_000);
                            }
                            if tick > 0.0 {
                                let e = l.vap.entry((price / tick).round() as i64).or_insert((0.0, 0.0));
                                if tr.buy {
                                    e.1 += tr.size;
                                } else {
                                    e.0 += tr.size;
                                }
                            }
                        }
                        None => l.unknown_side += 1,
                    }
                    if self.rithmic_here() && symbol == self.md.fut_symbol && self.replay.is_none() {
                        if let Some(tr) = known {
                            self.md.trades.push(tr);
                            if self.md.tape_from.is_none() {
                                self.md.tape_from = Some(tr.t);
                            }
                            trim_tape(&mut self.md);
                        }
                        live_dirty = true;
                    }
                    // the other charts of the window on this contract get the print too
                    for p in self.panes.iter_mut().flatten() {
                        if self.fut_src == FutSource::Rithmic && p.md.fut_symbol == symbol && p.replay.is_none() {
                            if let Some(tr) = known {
                                p.md.trades.push(tr);
                                if p.md.tape_from.is_none() {
                                    p.md.tape_from = Some(tr.t);
                                }
                                trim_tape(&mut p.md);
                            }
                            live_dirty = true;
                        }
                    }
                }
                RithmicEvent::Bbo { symbol, bid, ask, .. } => {
                    let tick = self.tick_of(&symbol);
                    if tick > 0.0 {
                        // the best quotes also clear book levels the market has traded through
                        let l = self.fut_live.entry(symbol).or_default();
                        l.tick = tick;
                        if bid.is_finite() {
                            let k = (bid / tick).round() as i64;
                            l.bids.retain(|p, _| *p <= k);
                            l.asks.retain(|p, _| *p > k);
                        }
                        if ask.is_finite() {
                            let k = (ask / tick).round() as i64;
                            l.asks.retain(|p, _| *p >= k);
                            l.bids.retain(|p, _| *p < k);
                        }
                    }
                }
                RithmicEvent::Book { symbol, update_type, bids, asks, .. } => {
                    let tick = self.tick_of(&symbol);
                    if tick <= 0.0 {
                        continue;
                    }
                    if symbol == self.md.fut_symbol && !self.fut_live.get(&symbol).map(|l| l.book_seen).unwrap_or(false) {
                        self.dirty = true;
                    }
                    let l = self.fut_live.entry(symbol).or_default();
                    l.tick = tick;
                    l.book_seen = true;
                    if update_type == 1 || update_type == 2 {
                        l.bids.clear();
                        l.asks.clear();
                    }
                    for (p, sz) in bids {
                        let k = (p / tick).round() as i64;
                        if sz > 0.0 {
                            l.bids.insert(k, sz);
                        } else {
                            l.bids.remove(&k);
                        }
                    }
                    for (p, sz) in asks {
                        let k = (p / tick).round() as i64;
                        if sz > 0.0 {
                            l.asks.insert(k, sz);
                        } else {
                            l.asks.remove(&k);
                        }
                    }
                }
                RithmicEvent::LiveBar { .. } => {}
                RithmicEvent::Error(m) => {
                    // the server has no front-month answer for this root (seen on Rithmic Test):
                    // fall back to the contract the calendar gives
                    if m.starts_with("front month lookup") {
                        self.rith.waiting_front = None;
                        self.each_chart(|a| {
                            let i = a.inst().clone();
                            if a.rithmic_here() && a.fut_loading && !a.rith.front.contains_key(i.fut_root) {
                                let sym = front_month(i.fut_root, i.months, chrono::Utc::now().timestamp());
                                a.rith.front.insert(i.fut_root.to_string(), sym);
                                a.request_rithmic();
                            }
                        });
                        continue;
                    }
                    // once logged in, an error is about one request, not about the connection
                    if self.rith.link.is_on() {
                        if self.rithmic_here() && self.md.fut.is_empty() {
                            self.fut_loading = false;
                            self.fut_err = Some(m.clone());
                        }
                        self.toast(format!("Rithmic: {}", m), true);
                        continue;
                    }
                    self.rith.link = Link::Failed(m.clone());
                    self.each_chart(|a| {
                        if a.rithmic_here() {
                            a.fut_loading = false;
                            a.fut_err = Some(m.clone());
                        }
                    });
                }
                RithmicEvent::Closed => {
                    self.rith.client = None;
                    self.rith.subscribed.clear();
                    if self.rith.link.is_on() {
                        self.rith.link = Link::Failed("connection closed".into());
                    }
                    // a request in flight will not be answered any more
                    self.each_chart(|a| {
                        if a.rithmic_here() && a.fut_loading {
                            a.fut_loading = false;
                            a.fut_err = Some("Rithmic connection closed".into());
                        }
                    });
                }
            }
        }
        if let Some(s) = away.take() {
            self.swap_slot(s);
        }
        if live_dirty {
            self.merge_live(false);
            self.rebuild(false);
            for s in 0..self.panes.len() {
                if self.panes[s].is_some() {
                    self.swap_slot(s);
                    if self.rithmic_here() {
                        self.merge_live(false);
                        self.rebuild(false);
                    }
                    self.swap_slot(s);
                }
            }
        }
    }

    // ---------------------------------------------------------------- polling

    fn poll(&mut self) {
        self.exness_account_tick();
        self.exness_auto_tick();
        self.risk_tick();
        self.replay_tick();
        self.record_book();
        self.check_alerts();
        if (self.drawings.iter().any(|d| d.alert && !d.alert_paused) || !self.ind_alerts.is_empty()) && self.chart_alert_at.elapsed() > Duration::from_millis(500) {
            self.chart_alert_at = Instant::now();
            // a line is looked at by one chart only: two charts of a symbol would give it two prices
            self.alert_syms.clear();
            self.alert_drag = self.drag_from.is_some() || self.panes.iter().flatten().any(|p| p.drag_from.is_some());
            self.each_chart(|a| a.check_chart_alerts());
        }
        if self.cal.tick(self.news_open || self.news_marks) {
            self.dirty = true;
        }
        for note in self.tg.poll() {
            match note {
                crate::telegram::Note::Sent => {}
                crate::telegram::Note::TestSent => self.toast("Telegram: the test message was sent", false),
                crate::telegram::Note::Failed(e) => self.toast(format!("Telegram: {}", e), true),
                crate::telegram::Note::Chat(id) => {
                    self.tg.chat = id;
                    self.toast("Telegram: chat id found", false);
                }
            }
        }
        // the split window of last time comes back: each chart with its own symbol and indicators
        if !self.panes_restore.is_empty() {
            for t in std::mem::take(&mut self.panes_restore) {
                if self.add_pane_quiet() {
                    self.tab_kind = t.kind;
                    self.bar_mode = t.bar_mode;
                    self.opts = t.opts;
                    self.sel = t.sym.min(self.insts.len() - 1);
                    self.tf = t.tf;
                    self.chart_type = t.chart_type;
                    self.bar_w = if t.bar_w.is_finite() { t.bar_w.clamp(1.0, 220.0) } else { 9.0 };
                    self.actives = t.layers.into_iter().map(Active::from_cfg).collect();
                    self.load_data(true);
                }
            }
            self.focus_pane(0);
            // the active chart goes back to its own place among them
            let f = self.restore_focus.min(self.panes.len() - 1);
            if f > 0 {
                let own = self.panes.remove(0);
                self.panes.insert(f, own);
                self.focus = f;
            }
        }
        if self.panes_arg > self.panes.len() && !self.md.cfd.is_empty() && !self.loading() {
            self.add_pane();
            self.set_tf(if self.panes.len() == 2 { Timeframe::M5 } else { Timeframe::D1 });
        }
        let mut rebuilt = false;
        let mut away: Option<usize> = None;
        while let Ok(m) = self.hub.rx.try_recv() {
            if let Some(s) = away.take() {
                self.swap_slot(s);
            }
            // an answer for another chart of a split window is handled with that chart's state in place
            let other = match &m {
                FeedMsg::Cfd { key, .. } | FeedMsg::CfdErr { key, .. } | FeedMsg::Fut { key, .. } | FeedMsg::FutErr { key, .. } if *key != self.key => self.slot_of_key(key),
                _ => None,
            };
            if let Some(s) = other {
                self.swap_slot(s);
                away = Some(s);
            }
            match m {
                FeedMsg::Cfd { key, bars, note, estimated } if key == self.key => {
                    // range / volume / tick / Renko bars are on screen: the time bars are kept aside
                    let viewed = self.raw_cfd.is_some();
                    let was_at_edge = !viewed && self.right_edge >= self.md.cfd.len() as f64;
                    let grew = bars.len() as f64 - self.md.cfd.len() as f64;
                    let first = self.md.cfd.is_empty() || self.md.cfd_estimated;
                    let bars_new = bars;
                    // the view is reset for a first load, or when real bars replace the estimate
                    let reset = self.md.cfd.is_empty() || (self.md.cfd_estimated && !estimated);
                    // a refresh that only got the estimate does not replace real CFD bars already shown
                    if estimated && !first {
                        self.cfd_loading = false;
                        self.older_failed();
                        continue;
                    }
                    self.md.cfd_note = note;
                    // older bars in front (the chart was scrolled back): the view keeps its place
                    let front = if viewed || reset { 0 } else { crate::feeds::bars_in_front(self.md.cfd.first().map(|b| b.t), &bars_new) };
                    let grew = grew - front as f64;
                    if viewed && !reset {
                        self.raw_cfd = Some(bars_new);
                    } else {
                        self.raw_cfd = None;
                        self.md.cfd = bars_new;
                        self.right_edge += front as f64;
                    }
                    self.older_came(front);
                    self.md.cfd_estimated = estimated;
                    self.cfd_loading = false;
                    self.cfd_err = None;
                    self.rebuild(reset);
                    if !reset && was_at_edge {
                        self.right_edge += grew;
                    }
                    rebuilt = true;
                }
                FeedMsg::CfdErr { key, msg } if key == self.key => {
                    self.cfd_loading = false;
                    self.older_failed();
                    self.cfd_err = Some(msg);
                    self.rebuild(self.md.cfd.is_empty());
                    rebuilt = true;
                }
                FeedMsg::Fut { key, pack } if key == self.key => {
                    let FutPack { bars, fine, trades, tape_from, symbol, note, volume_real, delta_real } = pack;
                    self.md.fut = bars;
                    self.md.fine = fine;
                    self.md.trades = trades;
                    self.md.tape_from = tape_from;
                    self.md.fut_symbol = symbol;
                    self.md.fut_note = note;
                    self.md.fut_volume_real = volume_real;
                    self.md.fut_delta_real = delta_real;
                    self.fut_loading = false;
                    self.fut_err = None;
                    if self.binance_here() {
                        // these bars are the base; what the live stream brings after this moment goes on top
                        self.fut_hist = self.md.fut.clone();
                        self.tick_hist = std::mem::take(&mut self.md.trades);
                        self.hist_from = self.md.tape_from;
                        // the moment the read history ends, by Binance's own clock
                        self.live_from = self.tick_hist.last().map(|t| t.t).unwrap_or_else(|| chrono::Utc::now().timestamp());
                        self.binance_start();
                        self.merge_binance(true);
                    }
                    self.rebuild(self.md.cfd.is_empty());
                    rebuilt = true;
                }
                FeedMsg::FutErr { key, msg } if key == self.key => {
                    self.fut_loading = false;
                    self.fut_err = Some(msg);
                    rebuilt = true;
                }
                FeedMsg::Quote { cfd, last, prev } => {
                    // a live quote already shown is newer than this delayed one: keep it, take the reference close
                    let last = self.live_quote(cfd).map(|q| (q.0 + q.1) / 2.0).unwrap_or(last);
                    self.quotes.insert(cfd, (last, prev));
                }
                FeedMsg::Tick { bid, ask, .. } if !(bid.is_finite() && ask.is_finite() && bid > 0.0 && ask > 0.0) => {}
                FeedMsg::Tick { src, cfd, bid, ask, t } => {
                    self.on_tick(src, cfd, bid, ask, t);
                    for s in 0..self.panes.len() {
                        if self.panes[s].is_some() {
                            self.swap_slot(s);
                            self.on_tick(src, cfd, bid, ask, t);
                            self.swap_slot(s);
                        }
                    }
                }
                FeedMsg::ExnessSnapshot { account, res } => {
                    self.exness.snap_busy = false;
                    let skip = std::mem::take(&mut self.exness.snap_skip);
                    if self.exness.creds.as_ref().map(|c| c.account == account).unwrap_or(false) {
                        match res {
                            // while a change is on its way the chart shows what was asked for
                            Ok(_) if self.exness.order_busy => {}
                            Ok(_) if skip => self.exness.snap_at = None,
                            Ok(sn) => {
                                self.exness.auto.on_snapshot(&account, &sn, Instant::now());
                                self.exness.snap = Some(sn);
                                self.exness.snap_err = None;
                            }
                            Err(e) => self.exness.snap_err = Some(e),
                        }
                    }
                }
                FeedMsg::ExnessOrder(res) => {
                    self.exness.order_busy = false;
                    self.exness.snap_skip = self.exness.snap_busy;
                    // look at the account right away
                    self.exness.snap_at = None;
                    // a stop the terminal moved by itself: no message for every step, and after a
                    // refusal no new try for a minute
                    let auto = std::mem::take(&mut self.exness.auto_sent);
                    match res {
                        Ok(text) => {
                            if auto {
                                self.exness.auto_pause = Some(Instant::now() + std::time::Duration::from_secs(2));
                            } else {
                                self.toast(text.clone(), false);
                            }
                            self.exness.last_result = Some((if auto { format!("Stop moved by its rule. {}", text) } else { text }, false));
                        }
                        Err(e) => {
                            if auto {
                                self.exness.auto_pause = Some(Instant::now() + std::time::Duration::from_secs(60));
                            } else {
                                self.exness.auto.forget_expected();
                            }
                            self.toast(format!("Exness{}: {}", if auto { ", moving a stop by its rule" } else { "" }, e), true);
                            self.exness.last_result = Some((e, true));
                        }
                    }
                }
                FeedMsg::ExnessInfo { account, access_point, symbols } => {
                    // an answer for an account that was left in the meantime is dropped
                    if self.exness.stop.is_some() && self.exness.creds.as_ref().map(|c| c.account == account).unwrap_or(false) {
                        self.exness.access_point = Some(access_point);
                        self.exness.symbols = symbols;
                        self.each_chart(|a| {
                            if a.cfd_src == CfdSource::Exness {
                                a.load_data(true);
                            }
                        });
                    }
                }
                FeedMsg::Exness(state) => {
                    if self.exness.stop.is_none() {
                        continue;
                    }
                    match state {
                        Ok(text) => self.exness.link = Link::On(text),
                        Err(m) if m.contains("reconnecting") => {
                            // history keeps working while the stream reconnects
                            if !self.exness.link.is_on() {
                                self.exness.link = Link::Connecting(m);
                            }
                        }
                        Err(m) => {
                            self.exness.stop = None;
                            self.exness.creds = None;
                            self.exness.access_point = None;
                            self.drop_live(CfdSource::Exness);
                            self.exness.link = Link::Failed(m.clone());
                            if self.cfd_src == CfdSource::Exness && self.md.cfd.is_empty() {
                                self.cfd_loading = false;
                                self.cfd_err = Some(format!("Exness: {}", m));
                            }
                        }
                    }
                }
                FeedMsg::Binance(live) => {
                    if self.bin_stop.is_none() {
                        continue;
                    }
                    match live {
                        crate::binance::Live::State(Ok(text)) => {
                            // back after a drop: the prints of the outage are missing from the live
                            // list, so it starts again and the charts read the history anew
                            let dropped = matches!(self.bin_link, Link::Connecting(_)) && self.fut_live.values().any(|l| !l.trades.is_empty());
                            self.bin_link = Link::On(text);
                            if dropped {
                                for (_, l) in self.fut_live.iter_mut().filter(|(k, _)| crate::binance::is_symbol(k)) {
                                    l.dropped += l.trades.len();
                                    l.trades.clear();
                                }
                                self.each_chart(|a| {
                                    if a.binance_here() {
                                        a.load_data(false);
                                    }
                                });
                            }
                        }
                        crate::binance::Live::State(Err(text)) => self.bin_link = Link::Connecting(text),
                        crate::binance::Live::Trades(symbol, trades) => {
                            let tick = crate::binance::TICK;
                            let l = self.fut_live.entry(symbol.to_string()).or_default();
                            l.tick = tick;
                            for tr in trades {
                                let price = (tr.price / tick).round() * tick;
                                let tr = Trade { price, ..tr };
                                l.last = price;
                                l.trades.push(tr);
                                let e = l.vap.entry((price / tick).round() as i64).or_insert((0.0, 0.0));
                                if tr.buy {
                                    e.1 += tr.size;
                                } else {
                                    e.0 += tr.size;
                                }
                            }
                            if l.trades.len() > 300_000 {
                                l.trades.drain(..60_000);
                                l.dropped += 60_000;
                            }
                            self.bin_dirty = true;
                        }
                        crate::binance::Live::Book(symbol, bids, asks) => {
                            let tick = crate::binance::TICK;
                            let l = self.fut_live.entry(symbol.to_string()).or_default();
                            l.tick = tick;
                            if !l.book_seen {
                                self.dirty = true;
                            }
                            l.book_seen = true;
                            // each message is the whole top of the book
                            l.bids = bids.into_iter().map(|(p, s)| ((p / tick).round() as i64, s)).collect();
                            l.asks = asks.into_iter().map(|(p, s)| ((p / tick).round() as i64, s)).collect();
                        }
                    }
                }
                FeedMsg::AllTick(state) => {
                    if self.alltick.stop.is_none() {
                        continue;
                    }
                    match state {
                        Ok(text) => {
                            let first = !self.alltick.link.is_on();
                            self.alltick.link = Link::On(text);
                            if first {
                                self.each_chart(|a| {
                                    if a.cfd_src == CfdSource::AllTick && (a.md.cfd.is_empty() || a.md.cfd_estimated) && !a.cfd_loading {
                                        a.load_data(true);
                                    }
                                });
                            }
                        }
                        Err(m) if m.contains("reconnecting") => self.alltick.link = Link::Connecting(m),
                        Err(m) => {
                            if let Some(stop) = self.alltick.stop.take() {
                                stop.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                            self.alltick.subs = None;
                            self.drop_live(CfdSource::AllTick);
                            self.alltick.link = Link::Failed(m);
                        }
                    }
                }
                FeedMsg::Oanda(state) => {
                    if self.oanda.stop.is_none() {
                        continue;
                    }
                    match state {
                        Ok(text) => {
                            let first = !self.oanda.link.is_on();
                            self.oanda.link = Link::On(text);
                            if first {
                                self.each_chart(|a| {
                                    if a.cfd_src == CfdSource::Oanda {
                                        a.load_data(a.md.cfd.is_empty() || a.md.cfd_estimated);
                                    }
                                });
                            }
                        }
                        Err(m) if m.contains("reconnecting") => self.oanda.link = Link::Connecting(m),
                        Err(m) => {
                            self.oanda.stop = None;
                            self.drop_live(CfdSource::Oanda);
                            self.oanda.link = Link::Failed(m);
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(s) = away.take() {
            self.swap_slot(s);
        }
        while let Ok(m) = self.chain_fetcher.rx.try_recv() {
            match m {
                // an answer for a symbol the chart has left changes nothing here
                ChainMsg::Ok(c) => {
                    if c.root == self.inst().options_root {
                        self.chain_loading = false;
                        self.gex_ratio = None;
                        self.chain_status = c.source.clone();
                        self.chain = Some(c);
                        self.update_expo();
                    }
                }
                ChainMsg::Err(e) => {
                    self.chain_loading = false;
                    self.chain = None;
                    self.expo = None;
                    self.dirty = true;
                    self.chain_status = format!("Free delayed chain unavailable here ({})", e);
                }
            }
        }
        self.poll_rithmic();
        self.binance_tick();
        // the charted symbol's watchlist row follows the chart
        if (rebuilt || self.cfd_src == CfdSource::Demo) && self.replay.is_none() && !self.cfd_loading && !self.md.cfd.is_empty() && !self.md.cfd_estimated {
            let (last, chg, _) = self.last_change();
            self.quotes.insert(self.inst().cfd, (last, last - chg));
        }
        self.refresh_tick();
        // the other charts of a split window keep themselves current too
        for s in 0..self.panes.len() {
            if self.panes[s].is_some() {
                self.swap_slot(s);
                self.replay_tick();
                self.refresh_tick();
                self.swap_slot(s);
            }
        }
        self.replay_leftovers();
        // paper stops / targets
        if !self.paper.positions.is_empty() || !self.paper.orders.is_empty() {
            let mut syms: Vec<String> = self.paper.positions.iter().map(|p| p.symbol.clone()).chain(self.paper.orders.iter().map(|o| o.symbol.clone())).collect();
            syms.sort();
            syms.dedup();
            let now = chrono::Utc::now().timestamp();
            for s in syms {
                let Some(inst) = self.insts.iter().find(|i| i.cfd == s).cloned() else { continue };
                // the charted symbol is priced from the chart, any other only from a live quote
                let charted = s == self.inst().cfd;
                // what was opened in a replay is priced by that replay alone, never by the market
                let mark = self.replay_mark.unwrap_or(u64::MAX);
                let in_replay = self.paper.positions.iter().any(|p| p.symbol == s && p.id >= mark) || self.paper.orders.iter().any(|o| o.symbol == s && o.id >= mark);
                let before_it = self.paper.positions.iter().any(|p| p.symbol == s && p.id < mark) || self.paper.orders.iter().any(|o| o.symbol == s && o.id < mark);
                let quote = if in_replay {
                    // (with older trades of the symbol still open, both wait: they cannot share a price)
                    (charted && self.replay.is_some() && !before_it).then(|| self.bid_ask())
                } else if !charted || self.replay.is_some() {
                    self.other_quote(&s)
                } else {
                    (!self.md.cfd.is_empty() && !self.cfd_loading && !self.md.cfd_estimated).then(|| self.bid_ask())
                };
                let Some((bid, ask)) = quote else { continue };
                let (before, open) = (self.paper.history.len(), self.paper.positions.len());
                self.paper.on_price(&inst, bid, ask, now);
                if self.paper.history.len() > before {
                    let c = self.paper.history.last().unwrap();
                    let msg = format!("{} {} closed at {}: {} USD", c.symbol, c.reason, crate::fmt::price(c.exit, inst.digits), crate::fmt::signed(c.pnl, 2));
                    self.toast(msg, false);
                } else if self.paper.positions.len() > open {
                    let p = self.paper.positions.last().unwrap();
                    let msg = format!("{} order filled: {} {:.2} at {}", p.symbol, p.side.label(), p.lots, crate::fmt::price(p.entry, inst.digits));
                    self.toast(msg, false);
                }
            }
        }
    }

    // ---------------------------------------------------------------- workspace file

    fn save_workspace(&self) {
        let layer_json = |l: &LayerCfg| serde_json::json!({"id": l.id, "params": l.params, "visible": l.visible, "color": [l.color.r(), l.color.g(), l.color.b()], "source": l.source,
            "styles": l.styles.iter().map(|st| serde_json::json!({"color": st.color.map(|c| vec![c.r(), c.g(), c.b()]), "width": st.width, "hidden": st.hidden})).collect::<Vec<_>>()});
        let mut all_tabs = self.tabs.clone();
        if self.tab < all_tabs.len() {
            all_tabs[self.tab] = self.snapshot_tab();
        }
        let tabs: Vec<serde_json::Value> = all_tabs
            .iter()
            .map(|t| {
                let one = |t: &Tab| serde_json::json!({"opts": t.opts.to_json(), "bars": {"kind": t.bar_mode.kind(), "size": t.bar_mode.size()}, "kind": t.kind.key(), "symbol": self.insts[t.sym.min(self.insts.len() - 1)].cfd, "tf": t.tf.label(), "chart": t.chart_type.label(), "bar_w": t.bar_w, "layers": t.layers.iter().map(layer_json).collect::<Vec<_>>()});
                let mut v = one(t);
                v["split"] = t.split.iter().map(one).collect();
                v["layout"] = LAYOUTS[t.layout.min(LAYOUTS.len() - 1)].0.into();
                v["split_ab"] = serde_json::json!([t.split_ab.0, t.split_ab.1]);
                v["focus"] = t.focus_at.into();
                v
            })
            .collect();
        let split: Vec<serde_json::Value> = self
            .panes
            .iter()
            .flatten()
            .map(|c| serde_json::json!({"symbol": self.insts[c.sel.min(self.insts.len() - 1)].cfd, "tf": c.tf.label(), "chart": c.chart_type.label(), "bar_w": c.bar_w, "layers": c.actives.iter().map(|a| layer_json(&a.cfg())).collect::<Vec<_>>()}))
            .collect();
        let templates: Vec<serde_json::Value> = self.templates.iter().map(|(n, l)| serde_json::json!({"name": n, "layers": l.iter().map(layer_json).collect::<Vec<_>>()})).collect();
        let draw_styles: serde_json::Map<String, serde_json::Value> = self.draw_styles.iter().map(|(k, (c, w, d))| (k.clone(), serde_json::json!({"color": c.map(|c| vec![c.r(), c.g(), c.b()]), "width": w, "dashed": d}))).collect();
        let alerts: Vec<serde_json::Value> = self.alerts.iter().map(|a| serde_json::json!({"sym": a.sym, "price": a.price, "above": a.above, "on": a.on})).collect();
        let drawings: Vec<serde_json::Value> = self.drawings.iter().map(|d| serde_json::json!({"alert_paused": d.alert_paused, "sym": d.sym, "tool": d.tool.key(), "a": [d.a.0, d.a.1], "b": [d.b.0, d.b.1], "text": d.text, "width": d.width, "dashed": d.dashed, "color": d.color.map(|c| vec![c.r(), c.g(), c.b()]), "fib": if d.tool == Tool::Fib { d.fib.to_json() } else { serde_json::Value::Null }, "c": if d.c.is_finite() { serde_json::json!(d.c) } else { serde_json::Value::Null }, "alert": d.alert})).collect();
        // passwords and tokens are not part of this file; saved ones live encrypted in logins.json (see secrets.rs)
        let v = serde_json::json!({
            "symbol": self.inst().cfd, "tf": self.tf.label(), "chart": self.chart_type.label(), "light": self.light,
            "cfd_src": self.cfd_src.key(), "fut_src": self.fut_src.key(), "crypto_binance": self.crypto_binance, "opt_src": if self.opt_src == OptSource::Demo { "demo" } else { "delayed" },
            "oanda_live": self.oanda.live, "gex_days": self.gex_days,
            "remember": {"rithmic": self.remember.rithmic, "alltick": self.remember.alltick, "oanda": self.remember.oanda, "exness": self.remember.exness},
            "exness": {"key_id": self.exness.key_id, "account": self.exness.account, "gateway": self.exness.gateway}, "magnet": self.magnet, "legend_hidden": self.legend_hidden,"lots": self.ticket.lots, "exit_tpls": self.exit_tpls.iter().map(|t| t.to_json()).collect::<Vec<_>>(), "exit_tpl": self.ticket.tpl, "hotkeys": self.hotkeys.iter().map(|h| h.map(|h| h.label())).collect::<Vec<_>>(), "ind_alerts": self.ind_alerts.iter().map(|x| serde_json::json!([x.0, x.1, x.2 != IND_ALERT_OFF])).collect::<Vec<_>>(), "risk": self.risk.to_json(), "risk_days": self.risk_days.iter().map(|(k, d)| (k.clone(), d.to_json())).collect::<serde_json::Map<String, serde_json::Value>>(), "exness_auto": self.exness.auto.to_json(), "confirm_orders": self.ticket.confirm_orders, "paper_balance": self.paper.balance, "paper": self.paper.to_json(), "telegram": {"chat": self.tg.chat.trim(), "on": self.tg.on, "remember": self.tg.remember},
            "rithmic": {"url": self.rith.url, "system": self.rith.system, "user": self.rith.user},
            "tabs": tabs, "tab": self.tab, "drawings": drawings, "alerts": alerts, "fib_default": self.fib_default.to_json(), "footprint": self.fp.to_json(), "templates": templates, "draw_styles": draw_styles, "news": {"marks": self.news_marks, "min": self.news_min}, "lock_draw": self.lock_draw, "hide_draw": self.hide_draw, "session_set": self.sess_on, "tape_merge": self.tape_merge, "tf_pins": self.tf_pins.iter().map(|t| t.label()).collect::<Vec<_>>(), "ind_pins": self.ind_pins, "tape_set": self.tape_set, "tz": if crate::fmt::tz() == crate::fmt::TZ_LOCAL { serde_json::json!("local") } else { serde_json::json!(crate::fmt::tz()) }, "layout": LAYOUTS[self.layout.min(LAYOUTS.len() - 1)].0, "split_ab": [self.split_ab.0, self.split_ab.1], "sync": {"symbol": self.sync_symbol, "interval": self.sync_tf, "crosshair": self.sync_cross, "time": self.sync_time}, "split": split,
        });
        let dir = crate::feeds::app_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(text) = serde_json::to_string_pretty(&v) {
            let _ = crate::feeds::write_atomic(&dir.join("workspace.json"), text.as_bytes());
        }
    }
}

fn default_layers() -> Vec<LayerCfg> {
    DEFAULT_LAYERS.iter().enumerate().map(|(k, id)| LayerCfg::new(id, ind::ser(k))).collect()
}

/// Reads a saved layer list; None when the key is absent (a present but empty list is kept empty).
fn layers_from_json(v: &serde_json::Value) -> Option<Vec<LayerCfg>> {
    let list = v.as_array()?;
    let mut out = Vec::new();
    for l in list {
        let Some(d) = l["id"].as_str().and_then(|id| ind::DEFS.iter().find(|d| d.id == id)) else { continue };
        let mut params: Vec<f64> = d.params.iter().map(|p| p.1).collect();
        // these were remade after the original's own rules, with other settings: what an older
        // version saved for them (told by how many settings it saved) means something else now
        const REMADE: [(&str, usize); 5] = [("atrbands", 2), ("pinbars", 1), ("srlevels", 2), ("vollevels", 1), ("globalext", 1)];
        let stale = l["params"].as_array().map(|ps| REMADE.iter().any(|(id, n)| *id == d.id && ps.len() == *n)).unwrap_or(false);
        if let Some(ps) = l["params"].as_array().filter(|_| !stale) {
            for (k, p) in ps.iter().enumerate().take(params.len()) {
                params[k] = p.as_f64().unwrap_or(params[k]);
            }
        }
        let color = match l["color"].as_array() {
            Some(c) => {
                let g = |k: usize| c.get(k).and_then(|x| x.as_u64()).unwrap_or(255) as u8;
                Color32::from_rgb(g(0), g(1), g(2))
            }
            None => ind::ser(out.len()),
        };
        let styles: Vec<LineStyle> = l["styles"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|st| LineStyle {
                        color: st["color"].as_array().map(|c| {
                            let g = |k: usize| c.get(k).and_then(|x| x.as_u64()).unwrap_or(255) as u8;
                            Color32::from_rgb(g(0), g(1), g(2))
                        }),
                        width: st["width"].as_f64().map(|w| w as f32),
                        hidden: st["hidden"].as_bool().unwrap_or(false),
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(LayerCfg { id: d.id, params, color, visible: l["visible"].as_bool().unwrap_or(true), source: l["source"].as_u64().unwrap_or(0).min(6) as u8, styles });
    }
    Some(out)
}

fn load_workspace() -> serde_json::Value {
    std::fs::read_to_string(crate::feeds::app_dir().join("workspace.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(serde_json::Value::Null)
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.poll();
        if std::mem::take(&mut self.alert_ring) {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
        self.recompute();
        self.frame += 1;
        self.ui_frame(ctx);
        self.ui_detached(ctx, frame.gl());

        // the screenshot button and the screenshot mode share one capture path
        let shot = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let Some(img) = shot {
            let path = self.shot_path.clone().unwrap_or_else(|| {
                let dir = crate::feeds::app_dir().join("screenshots");
                dir.join(format!("{}-{}-{}.png", self.inst().cfd, self.tf.label(), chrono::Utc::now().format("%Y%m%d-%H%M%S")))
            });
            let [w, h] = img.size;
            let mut buf = Vec::with_capacity(w * h * 4);
            for p in img.pixels.iter() {
                buf.extend_from_slice(&[p.r(), p.g(), p.b(), 255]);
            }
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let ok = image::RgbaImage::from_raw(w as u32, h as u32, buf).map(|im| im.save(&path).is_ok()).unwrap_or(false);
            if self.shot_path.is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if ok {
                self.toast(format!("Screenshot saved: {}", path.display()), false);
            } else {
                self.toast("Could not save the screenshot", true);
            }
        }
        crate::chart::settle_cursor(ctx);
        if self.want_shot {
            self.want_shot = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        }
        if self.shot_path.is_some() {
            ctx.request_repaint();
            let waiting = self.loading() || self.chain_loading || self.bin_shot && !self.fut_live.values().any(|l| l.book_seen && l.trades.len() >= 300);
            if self.frame >= 90 && !self.shot_requested && (!waiting || self.frame >= 2400) {
                self.shot_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
            }
            if self.frame > 3000 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else {
            if self.last_save.elapsed() > Duration::from_secs(20) {
                self.last_save = Instant::now();
                self.save_workspace();
                self.book_flush();
            }
            ctx.request_repaint_after(Duration::from_millis(if self.loading() || self.bin_stop.is_some() || self.rith.client.is_some() || self.alltick.stop.is_some() || self.oanda.stop.is_some() { 50 } else { 500 }));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.shot_path.is_none() {
            // the trades of a replay do not come back as live ones at the next start
            self.each_chart(|a| a.replay_settle());
            self.save_workspace();
            self.book_flush();
            crate::bookstore::clean(chrono::Utc::now().timestamp());
        }
        self.rithmic_disconnect();
        self.oanda_disconnect();
        self.alltick_disconnect();
        if let Some(stop) = self.bin_stop.take() {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.exness_disconnect();
    }
}

#[cfg(test)]
mod tests {
    use super::App;

    fn ts(y: i32, m: u32, d: u32, h: u32, mi: u32) -> i64 {
        chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, mi, 0).unwrap().and_utc().timestamp()
    }

    #[test]
    fn chain_reference_time() {
        // Thursday 12 Nov 2026 (standard time: cash session 14:30–21:00 UTC)
        assert_eq!(App::chain_ref_time(ts(2026, 11, 12, 16, 0)), ts(2026, 11, 12, 15, 45), "in session: 15 minutes back");
        assert_eq!(App::chain_ref_time(ts(2026, 11, 12, 22, 30)), ts(2026, 11, 12, 21, 0), "after the close: today's close");
        assert_eq!(App::chain_ref_time(ts(2026, 11, 12, 9, 0)), ts(2026, 11, 11, 21, 0), "before the open: yesterday's close");
        // Sunday 15 Nov → Friday's close
        assert_eq!(App::chain_ref_time(ts(2026, 11, 15, 23, 0)), ts(2026, 11, 13, 21, 0));
        // Monday 13 Jul 2026 is daylight time: close at 20:00 UTC
        assert_eq!(App::chain_ref_time(ts(2026, 7, 13, 21, 0)), ts(2026, 7, 13, 20, 0));
    }
}

/// A live bid / ask with its provider and arrival time: an old quote, or one from another
/// provider, must not price an order.
#[derive(Clone, Copy, Debug)]
pub struct LiveQuote {
    pub bid: f64,
    pub ask: f64,
    pub src: CfdSource,
    pub at: Instant,
}

/// A stream that has been silent this long no longer counts as a live price.
pub const QUOTE_FRESH: Duration = Duration::from_secs(45);

// ---------------------------------------------------------------- alerts, replay, book history

/// A price to be told about: fires when the price of `sym` reaches it from the side it was set on.
#[derive(Clone, Debug)]
pub struct Alert {
    pub sym: String,
    pub price: f64,
    /// Set above the price of the moment: fires when the price rises to it.
    pub above: bool,
    /// Switched off alerts are kept, and wait until they are switched on again.
    pub on: bool,
}

/// The loaded history played again: `full` is everything, the chart shows its first `pos` bars.
pub struct Replay {
    pub full: MarketData,
    pub pos: usize,
    pub playing: bool,
    /// Bars per second.
    pub speed: f32,
    pub last: Instant,
}

/// One look at a future's order book: the time, the middle and (price in ticks, size) per level.
pub struct BookSnap {
    pub t: i64,
    pub mid: i64,
    pub levels: Vec<(i64, f32)>,
}

const REPLAY_MIN: usize = 30;

/// Whether a chart takes the symbol of the active one. A link colour on either of the two
/// decides alone: the same colour follows, anything else does not. Only two charts without a
/// colour go by the "same symbol on all charts" switch.
pub fn symbol_follows(sync_all: bool, active_link: u8, other_link: u8) -> bool {
    if active_link != 0 || other_link != 0 {
        active_link == other_link
    } else {
        sync_all
    }
}

#[cfg(test)]
mod link_tests {
    use super::symbol_follows;

    #[test]
    fn link_colours_decide_before_the_switch() {
        // two charts of one colour, with the switch on or off
        assert!(symbol_follows(false, 1, 1));
        assert!(symbol_follows(true, 2, 2));
        // another colour, or no colour on one of them: never, even with the switch on
        assert!(!symbol_follows(true, 2, 1));
        assert!(!symbol_follows(true, 2, 0));
        assert!(!symbol_follows(true, 0, 1));
        assert!(!symbol_follows(false, 1, 0));
        // no colours at all: the switch
        assert!(symbol_follows(true, 0, 0));
        assert!(!symbol_follows(false, 0, 0));
    }
}

/// In the place of the last bar an indicator alert fired on: the alert is switched off.
pub const IND_ALERT_OFF: i64 = i64::MAX;

#[cfg(windows)]
fn beep() {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBeep(kind: u32) -> i32;
    }
    // SAFETY: a plain Win32 call with a constant argument
    unsafe {
        MessageBeep(0x40);
    }
}
#[cfg(not(windows))]
fn beep() {}

/// A believable past for the demo order book: ordinary sizes around each bar's close and a few
/// large resting orders that stay for a while and go when the price reaches them.
fn demo_book_history(fut: &[Bar], tick: f64, seed: u64) -> Vec<BookSnap> {
    if !(tick > 0.0) {
        return Vec::new();
    }
    let mut rng = Rng::new(seed ^ 0xB00C);
    let mut walls: Vec<(i64, f32, usize)> = Vec::new();
    let mut out = Vec::new();
    for b in fut[fut.len().saturating_sub(240)..].iter() {
        let mid = (b.c / tick).round() as i64;
        let (lo, hi) = ((b.l / tick).round() as i64, (b.h / tick).round() as i64);
        walls.retain_mut(|w| {
            w.2 = w.2.saturating_sub(1);
            w.2 > 0 && (w.0 < lo || w.0 > hi)
        });
        while walls.len() < 6 {
            let side = if rng.f() < 0.5 { -1 } else { 1 };
            let d = 8 + (rng.f() * 50.0) as i64;
            walls.push((mid + side * d, (150.0 + 400.0 * rng.f()) as f32, 10 + (rng.f() * 60.0) as usize));
        }
        let mut levels = Vec::with_capacity(130);
        for d in 1..=60i64 {
            for side in [-1i64, 1] {
                let k = mid + side * d;
                let round = if k % 100 == 0 { 6.0 } else if k % 10 == 0 { 2.0 } else { 1.0 };
                let mut size = ((2.0 + 30.0 * rng.f() * rng.f()) * round) as f32;
                if let Some(w) = walls.iter().find(|w| w.0 == k) {
                    size += w.1;
                }
                levels.push((k, size));
            }
        }
        out.push(BookSnap { t: b.t, mid, levels });
    }
    out
}

impl App {
    /// Sets an alert on the charted symbol at `price`.
    pub fn add_alert(&mut self, price: f64) {
        let inst = self.inst().clone();
        let k = 10f64.powi(inst.digits as i32);
        let price = (price * k).round() / k;
        // which side the alert is on is decided by the market, not by a replayed candle
        let (bid, ask) = match &self.replay {
            Some(r) => self.live_quote(inst.cfd).or(r.full.cfd.last().map(|b| (b.c, b.c))).unwrap_or(self.bid_ask()),
            None => self.bid_ask(),
        };
        self.alerts.push(Alert { sym: inst.cfd.to_string(), price, above: price >= (bid + ask) / 2.0, on: true });
        self.toast(format!("Alert on {} at {}", inst.cfd, crate::fmt::price(price, inst.digits)), false);
    }

    /// Fires the alerts whose price has been reached: a sound, the taskbar, and a note that stays
    /// on the chart until it is clicked away.
    fn check_alerts(&mut self) {
        if self.alerts.is_empty() {
            return;
        }
        let charted = self.inst().cfd;
        let mut fired = Vec::new();
        for (k, a) in self.alerts.iter().enumerate().filter(|(_, a)| a.on) {
            // the charted symbol by its chart (never by a replay), any other by a live quote
            let quote = if a.sym == charted && self.replay.is_none() && !self.md.cfd.is_empty() && !self.cfd_loading && !self.md.cfd_estimated {
                Some(self.bid_ask())
            } else {
                self.other_quote(&a.sym)
            };
            let Some((bid, ask)) = quote else { continue };
            let mid = (bid + ask) / 2.0;
            if (a.above && mid >= a.price) || (!a.above && mid <= a.price) {
                fired.push(k);
            }
        }
        for k in fired.into_iter().rev() {
            let a = self.alerts.remove(k);
            let digits = self.insts.iter().find(|i| i.cfd == a.sym).map(|i| i.digits).unwrap_or(2);
            let text = format!("{} reached {}", a.sym, crate::fmt::price(a.price, digits));
            self.fire_alert(text);
        }
    }

    /// An alert went off: a sound, the taskbar, Telegram, and a note that stays on the chart.
    fn fire_alert(&mut self, text: String) {
        self.toast(format!("Alert: {}", text), false);
        if self.shot_path.is_none() {
            self.tg.notify(format!("rdrflow alert: {}", text));
        }
        self.alert_fired.push(text);
        if self.alert_fired.len() > 4 {
            self.alert_fired.remove(0);
        }
        self.alert_ring = true;
        if self.shot_path.is_none() {
            beep();
        }
    }

    /// Alerts on the drawn lines and on the indicator lines of this chart. A drawn line fires
    /// once, when the price comes to its other side; an indicator at most once a bar.
    fn check_chart_alerts(&mut self) {
        let n = self.md.cfd.len();
        if self.replay.is_some() || n < 3 || self.cfd_loading || self.md.cfd_estimated {
            return;
        }
        let inst = self.inst().clone();
        let (bid, ask) = self.bid_ask();
        let mid = (bid + ask) / 2.0;
        let now_idx = (n - 1) as f64;
        // a line being moved by hand (on any chart) is not a crossing
        let moving = self.alert_drag || self.drag_from.is_some();
        let first_here = !self.alert_syms.contains(&inst.cfd);
        if first_here {
            self.alert_syms.push(inst.cfd);
        }
        let mut fired: Vec<String> = Vec::new();
        for k in 0..self.drawings.len() {
            if !first_here {
                break;
            }
            if !self.drawings[k].alert || self.drawings[k].alert_paused || self.drawings[k].sym != inst.cfd {
                continue;
            }
            let d = &self.drawings[k];
            let level = match d.tool {
                Tool::HLine => Some(d.a.1),
                Tool::Trend | Tool::Ray => {
                    let (ia, ib) = (self.idx_of(d.a.0), self.idx_of(d.b.0));
                    // a trend line ends at its two points, a ray goes on past the second
                    let within = if d.tool == Tool::Ray { ib > ia && now_idx >= ia } else { now_idx >= ia.min(ib) && now_idx <= ia.max(ib) };
                    (within && (ib - ia).abs() > 1e-9).then(|| d.a.1 + (d.b.1 - d.a.1) * (now_idx - ia) / (ib - ia))
                }
                _ => None,
            };
            let d = &mut self.drawings[k];
            let Some(level) = level.filter(|_| !moving) else {
                d.alert_side = None;
                continue;
            };
            let side = mid >= level;
            match d.alert_side {
                Some(was) if was != side => {
                    d.alert = false;
                    d.alert_side = None;
                    fired.push(format!("{} crossed the {} at {}", inst.cfd, d.tool_name().to_lowercase(), crate::fmt::price(level, inst.digits)));
                }
                _ => d.alert_side = Some(side),
            }
        }
        let last_t = self.md.cfd[n - 1].t;
        let prev_close = self.md.cfd[n - 2].c;
        for k in 0..self.ind_alerts.len() {
            if self.ind_alerts[k].0 != inst.cfd || self.ind_alerts[k].2 >= last_t {
                continue;
            }
            let Some(a) = self.actives.iter().find(|a| a.id == self.ind_alerts[k].1 && a.visible) else { continue };
            let Some(line) = a.out.lines.first().filter(|l| l.values.len() == n) else { continue };
            let (v0, v1) = (line.values[n - 2], line.values[n - 1]);
            if !v0.is_finite() || !v1.is_finite() {
                continue;
            }
            let text = if ind::def(a.id).pane == ind::Pane::Overlay {
                // the price went from one side of the line to the other
                ((prev_close - v0) * (mid - v1) < 0.0).then(|| format!("{} {}: the price crossed {} at {}", inst.cfd, self.tf.label(), line.name, crate::fmt::price(v1, inst.digits)))
            } else {
                a.out.guides.iter().find(|g| (v0 - **g) * (v1 - **g) < 0.0).map(|g| format!("{} {}: {} crossed {}", inst.cfd, self.tf.label(), line.name, g))
            };
            if let Some(t) = text {
                self.ind_alerts[k].2 = last_t;
                fired.push(t);
            }
        }
        for t in fired {
            self.fire_alert(t);
        }
    }

    /// Starts playing the loaded history again from the bar at the right edge of the view (or,
    /// when the view is at the newest bar, from 120 bars back).
    pub fn replay_start(&mut self) {
        self.replay_start_from(None);
    }

    /// The same, from the bar that holds the moment `from` (unix seconds) when it is given.
    pub fn replay_start_from(&mut self, from: Option<i64>) {
        // nothing is touched until it is certain the replay starts
        let loaded = self.raw_cfd.as_ref().map_or(self.md.cfd.len(), |r| r.len());
        if self.replay.is_some() || loaded < REPLAY_MIN * 2 + self.cfd_tail {
            return self.toast("Not enough history loaded to replay", true);
        }
        // the place in the chart as a time: the bars on screen may be range or Renko bars
        let shown = self.md.cfd.len();
        let at = self.right_edge.floor().max(0.0) as usize;
        let at_time = from.or(if at + 5 < shown { self.md.cfd.get(at).map(|b| b.t) } else { None });
        self.unview();
        crate::data::strip_live_tail(&mut self.md.cfd);
        let n = self.md.cfd.len();
        let pos = match at_time {
            Some(t) => self.md.cfd.partition_point(|b| b.t <= t).clamp(REPLAY_MIN, n),
            None => n.saturating_sub(120).max(REPLAY_MIN),
        };
        let others = self.panes.iter().flatten().any(|p| p.replay.is_some());
        self.replay_mark = Some(self.replay_mark.filter(|_| others).unwrap_or(self.paper.next_id()));
        // answers still on their way belong to the live chart, not to the replay
        self.gen = next_gen();
        self.key = format!("{}|{}|{}", self.inst().cfd, self.tf.label(), self.gen);
        self.cfd_loading = false;
        self.fut_loading = false;
        self.replay = Some(Replay { full: self.md.clone(), pos, playing: false, speed: 2.0, last: Instant::now() });
        self.replay_apply();
        self.right_edge = self.md.cfd.len() as f64 + 10.0;
        self.auto_y = true;
    }

    /// Shows the first `pos` bars of the replayed history and what the future had done by then.
    fn replay_apply(&mut self) {
        let Some(r) = &self.replay else { return };
        let pos = r.pos.min(r.full.cfd.len());
        let end_t = r.full.cfd.get(pos).map(|b| b.t).unwrap_or(i64::MAX);
        let mut md = r.full.clone();
        md.cfd.truncate(pos);
        md.fut.retain(|b| b.t < end_t);
        md.fine.retain(|b| b.t < end_t);
        md.trades.retain(|t| t.t < end_t);
        self.raw_cfd = None;
        self.md = md;
        self.rebuild(false);
    }

    /// Moves the replay by `d` bars.
    pub fn replay_step(&mut self, d: i64) {
        let Some(r) = &mut self.replay else { return };
        let n = r.full.cfd.len();
        let pos = (r.pos as i64 + d).clamp(REPLAY_MIN as i64, n as i64) as usize;
        if pos == n {
            r.playing = false;
        }
        if pos != r.pos {
            r.pos = pos;
            // the view follows the newest bar only when it was there; counted in the bars shown
            let (edge, shown) = (self.right_edge, self.md.cfd.len() as f64);
            let bar = self.replay.as_ref().and_then(|r| r.full.cfd.get(pos - 1).cloned());
            self.replay_apply();
            self.right_edge = if edge >= shown { edge.max(self.md.cfd.len() as f64 + 4.0) } else { edge };
            // one bar forward: its low and high reach the stops and targets too, not only its close
            if let (1, Some(b)) = (d, bar) {
                self.replay_feed(&b);
            }
        }
    }

    /// Runs the paper trades of the replay through the inside of a replayed bar: its open, then
    /// the far end first (the low of a rising bar, the high of a falling one), then the other.
    fn replay_feed(&mut self, b: &Bar) {
        let Some(mark) = self.replay_mark else { return };
        let inst = self.inst().clone();
        let mine = self.paper.positions.iter().any(|p| p.symbol == inst.cfd && p.id >= mark) || self.paper.orders.iter().any(|o| o.symbol == inst.cfd && o.id >= mark);
        let older = self.paper.positions.iter().any(|p| p.symbol == inst.cfd && p.id < mark) || self.paper.orders.iter().any(|o| o.symbol == inst.cfd && o.id < mark);
        if !mine || older {
            return;
        }
        let path = if b.c >= b.o { [b.o, b.l, b.h] } else { [b.o, b.h, b.l] };
        let before = self.paper.history.len();
        for px in path.into_iter().filter(|x| x.is_finite() && *x > 0.0) {
            self.paper.on_price(&inst, px - inst.spread / 2.0, px + inst.spread / 2.0, b.t);
        }
        if self.paper.history.len() > before {
            let c = self.paper.history.last().unwrap();
            let msg = format!("{} {} closed at {}: {} USD", c.symbol, c.reason, crate::fmt::price(c.exit, inst.digits), crate::fmt::signed(c.pnl, 2));
            self.toast(msg, false);
        }
    }

    /// Puts the replay at the moment `t` (unix seconds), as far as the loaded history reaches.
    pub fn replay_goto_time(&mut self, t: i64) {
        let Some(r) = &mut self.replay else { return };
        let n = r.full.cfd.len();
        let pos = r.full.cfd.partition_point(|b| b.t <= t).clamp(REPLAY_MIN.min(n), n);
        r.pos = pos;
        r.playing = false;
        self.replay_apply();
        self.right_edge = self.md.cfd.len() as f64 + 10.0;
        self.auto_y = true;
    }

    /// The replay of the chart in place is about to end: the paper trades opened in it are
    /// closed at the replayed price and its waiting orders are dropped, so the market never
    /// fills them.
    fn replay_settle(&mut self) {
        let (Some(mark), true) = (self.replay_mark, self.replay.is_some()) else { return };
        let inst = self.inst().clone();
        let Some(px) = self.md.cfd.last().map(|b| b.c) else { return };
        let now = self.md.cfd.last().map(|b| b.t).unwrap_or(0);
        let ids: Vec<u64> = self.paper.positions.iter().filter(|p| p.symbol == inst.cfd && p.id >= mark).map(|p| p.id).collect();
        for id in &ids {
            self.paper.close(*id, &inst, px - inst.spread / 2.0, px + inst.spread / 2.0, now, "replay");
        }
        let before = self.paper.orders.len();
        self.paper.orders.retain(|o| !(o.symbol == inst.cfd && o.id >= mark));
        if !ids.is_empty() || self.paper.orders.len() != before {
            self.toast("The replay ended: its open paper trades were closed at the replayed price", false);
        }
    }

    /// No chart replays any more, yet trades of a replay are left (its chart was closed, or its
    /// tab changed): they end where they were opened, with no profit or loss, and never meet
    /// the market.
    fn replay_leftovers(&mut self) {
        let Some(mark) = self.replay_mark else { return };
        if self.replay.is_some() || self.panes.iter().flatten().any(|p| p.replay.is_some()) {
            return;
        }
        self.replay_mark = None;
        let left: Vec<(u64, String, f64)> = self.paper.positions.iter().filter(|p| p.id >= mark).map(|p| (p.id, p.symbol.clone(), p.entry)).collect();
        for (id, sym, entry) in left {
            if let Some(inst) = self.insts.iter().find(|i| i.cfd == sym).cloned() {
                self.paper.close(id, &inst, entry, entry, chrono::Utc::now().timestamp(), "replay");
            }
        }
        self.paper.orders.retain(|o| o.id < mark);
    }

    /// Ends the replay and goes back to the live chart.
    pub fn replay_stop(&mut self) {
        self.replay_goto = None;
        self.replay_settle();
        if let Some(r) = self.replay.take() {
            self.raw_cfd = None;
            self.md = r.full;
            self.rebuild(false);
            self.right_edge = self.md.cfd.len() as f64 + 6.0;
            self.auto_y = true;
            if self.panes.iter().flatten().all(|p| p.replay.is_none()) {
                self.replay_mark = None;
            }
            // the candles missed while replaying are loaded again, also on a streaming source
            self.reload_after_replay = true;
            self.load_data(false);
            self.reload_after_replay = false;
        }
    }

    fn replay_tick(&mut self) {
        if self.replay_arg && self.md.cfd.len() > REPLAY_MIN * 2 && !self.loading() {
            self.replay_arg = false;
            self.replay_start();
        }
        let due = self.replay.as_ref().map(|r| r.playing && r.last.elapsed().as_secs_f32() >= 1.0 / r.speed.max(0.2)).unwrap_or(false);
        if due {
            if let Some(r) = &mut self.replay {
                r.last = Instant::now();
            }
            self.replay_step(1);
        }
    }

    /// Keeps a look at every live order book each few seconds, in memory and (in pieces) on disk,
    /// so the depth heatmap has a past: of today, and of the last days when the terminal starts.
    fn record_book(&mut self) {
        // the demo feed has a made-up book history of its own
        if self.fut_src == FutSource::Demo {
            return;
        }
        let now = chrono::Utc::now().timestamp();
        if now - self.book_snap_at < BOOK_EVERY {
            return;
        }
        self.book_snap_at = now;
        let symbols: Vec<String> = self.fut_live.iter().filter(|(_, l)| !l.bids.is_empty() && !l.asks.is_empty()).map(|(k, _)| k.clone()).collect();
        for sym in symbols {
            if self.book_loaded.insert(sym.clone()) {
                // what was kept comes first; a demo history made up for this name is replaced
                self.book_hist.insert(sym.clone(), crate::bookstore::load(&sym, now));
            }
            let Some(l) = self.fut_live.get(&sym) else { continue };
            let (Some(bb), Some(ba)) = (l.bids.keys().next_back(), l.asks.keys().next()) else { continue };
            let mid = (bb + ba) / 2;
            let half = crate::bookstore::MOST_LEVELS / 2;
            let levels: Vec<(i64, f32)> = l.bids.iter().rev().take(half).chain(l.asks.iter().take(half)).map(|(k, s)| (*k, *s as f32)).collect();
            let snap = BookSnap { t: now, mid, levels };
            if self.shot_path.is_none() {
                crate::bookstore::encode(&snap, self.book_unsaved.entry(sym.clone()).or_default());
            }
            let h = self.book_hist.entry(sym).or_default();
            h.push(snap);
            if h.len() > 90_000 {
                h.drain(..10_000);
            }
        }
    }

    /// Writes the looks at the book gathered since the last call.
    fn book_flush(&mut self) {
        let now = chrono::Utc::now().timestamp();
        for (sym, bytes) in self.book_unsaved.drain() {
            if !bytes.is_empty() {
                let _ = crate::bookstore::append(&sym, now.div_euclid(86_400), &bytes);
            }
        }
    }
}

/// Seconds between two looks at an order book kept for the heatmap.
const BOOK_EVERY: i64 = 5;

// ---------------------------------------------------------------- split window

/// Everything that belongs to one chart of a split window. The focused chart keeps these in
/// `App` itself; the others wait here and are swapped in to be drawn or to take their data.
pub struct ChartPane {
    pub opts: ChartOpts,
    pub bar_mode: crate::data::BarMode,
    pub raw_cfd: Option<Vec<Bar>>,
    pub bar_size_used: f64,
    /// What this place of the window shows: a chart, the tape or the DOM.
    pub tab_kind: TabKind,
    pub sel: usize,
    pub tf: Timeframe,
    pub chart_type: ChartType,
    pub md: MarketData,
    pub aligned: Vec<Option<Bar>>,
    pub basis: Vec<f64>,
    pub clusters: Vec<Option<Cluster>>,
    pub gen: u64,
    pub key: String,
    pub cfd_loading: bool,
    pub fut_loading: bool,
    pub cfd_err: Option<String>,
    pub fut_err: Option<String>,
    pub last_refresh: Instant,
    pub actives: Vec<Active>,
    pub dirty: bool,
    pub older: Older,
    pub right_edge: f64,
    pub bar_w: f32,
    pub auto_y: bool,
    pub y_lo: f64,
    pub y_hi: f64,
    pub sel_draw: Option<usize>,
    pub drag_from: Option<(f64, f64)>,
    pub text_edit: Option<usize>,
    pub drag_mode: DragMode,
    pub draw_edit: Option<usize>,
    pub hover_draw: Option<usize>,
    pub chart_rect: egui::Rect,
    pub edit_ind: Option<usize>,
    pub cfd_tail: usize,
    pub fut_hist: Vec<Bar>,
    pub tick_hist: Vec<Trade>,
    pub live_from: i64,
    pub hist_from: Option<i64>,
    pub live_pos: usize,
    pub md_for: Option<(usize, Timeframe, CfdSource, FutSource)>,
    pub trade_drag: Option<(TradeLine, f64)>,
    pub trade_ask: Option<TradeAsk>,
    pub plus_y: Option<f32>,
    pub replay: Option<Replay>,
}

pub const MAX_PANES: usize = 4;

/// Older history of one chart, asked for step by step as the chart is scrolled back.
#[derive(Clone, Default)]
pub struct Older {
    /// Steps asked so far (what a step adds depends on the source and the timeframe).
    pub depth: u32,
    /// A step is on its way.
    pub pending: bool,
    /// The source has nothing older.
    pub done: bool,
    /// Not asked again before this moment (a step that failed, or just came).
    pub wait: Option<Instant>,
}

/// Bars from the left edge of the view at which older history is asked for.
pub const OLDER_MARGIN: f64 = 40.0;

/// Request numbers are unique across the charts of a split window.
fn next_gen() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl App {
    /// Exchanges the chart state in `App` with `p`.
    fn swap_pane(&mut self, p: &mut ChartPane) {
        macro_rules! sw {
            ($($f:ident),*) => { $( std::mem::swap(&mut self.$f, &mut p.$f); )* };
        }
        sw!(opts, bar_mode, raw_cfd, bar_size_used, tab_kind, sel, tf, chart_type, md, aligned, basis, clusters, gen, key, cfd_loading, fut_loading, cfd_err, fut_err, last_refresh, actives, dirty, older, right_edge, bar_w, auto_y, y_lo, y_hi, sel_draw, drag_from, text_edit, drag_mode, draw_edit, hover_draw, chart_rect, edit_ind, cfd_tail, fut_hist, tick_hist, live_from, hist_from, live_pos, md_for, trade_drag, trade_ask, plus_y, replay);
    }

    /// Puts the chart at place `s` into `App` and the focused one in its place; a second call
    /// puts both back.
    pub fn swap_slot(&mut self, s: usize) {
        if let Some(mut st) = self.panes.get_mut(s).and_then(|p| p.take()) {
            self.swap_pane(&mut st);
            self.panes[s] = Some(st);
            self.pane_bg = !self.pane_bg;
        }
    }

    fn slot_of_key(&self, key: &str) -> Option<usize> {
        self.panes.iter().position(|p| p.as_ref().map(|p| p.key == key).unwrap_or(false))
    }

    fn slot_of_gen(&self, gen: u64) -> Option<usize> {
        self.panes.iter().position(|p| p.as_ref().map(|p| p.gen == gen).unwrap_or(false))
    }

    /// Adds a chart to the window: a copy of the focused one (symbol, timeframe, indicators),
    /// which then gets the focus.
    pub fn add_pane(&mut self) {
        if self.add_pane_quiet() {
            self.load_data(true);
        } else {
            self.toast(format!("A window holds up to {} charts", MAX_PANES), true);
        }
    }

    /// The same without loading anything yet; false when the window is full.
    fn add_pane_quiet(&mut self) -> bool {
        if self.panes.len() >= MAX_PANES {
            return false;
        }
        let mut st = ChartPane {
            opts: self.opts,
            bar_mode: self.bar_mode,
            raw_cfd: None,
            bar_size_used: 0.0,
            tab_kind: TabKind::Chart,
            sel: self.sel,
            tf: self.tf,
            chart_type: self.chart_type,
            md: MarketData::default(),
            aligned: Vec::new(),
            basis: Vec::new(),
            clusters: Vec::new(),
            gen: 0,
            key: String::new(),
            cfd_loading: false,
            fut_loading: false,
            cfd_err: None,
            fut_err: None,
            last_refresh: Instant::now(),
            actives: self.actives.iter().map(|a| Active::from_cfg(a.cfg())).collect(),
            dirty: true,
            older: Older::default(),
            right_edge: 0.0,
            bar_w: self.bar_w,
            auto_y: true,
            y_lo: 0.0,
            y_hi: 1.0,
            sel_draw: None,
            drag_from: None,
            text_edit: None,
            drag_mode: DragMode::None,
            draw_edit: None,
            hover_draw: None,
            chart_rect: self.chart_rect,
            edit_ind: None,
            cfd_tail: 0,
            fut_hist: Vec::new(),
            tick_hist: Vec::new(),
            live_from: 0,
            hist_from: None,
            live_pos: 0,
            md_for: None,
            trade_drag: None,
            trade_ask: None,
            plus_y: None,
            replay: None,
        };
        self.swap_pane(&mut st);
        let f = self.focus;
        self.panes[f] = Some(st);
        self.panes.push(None);
        self.focus = self.panes.len() - 1;
        true
    }

    /// Removes the focused chart from the window; its neighbour takes the focus.
    pub fn close_pane(&mut self) {
        if self.panes.len() <= 1 {
            return;
        }
        self.detached.clear();
        self.panes.remove(self.focus);
        let s = self.focus.min(self.panes.len() - 1);
        if let Some(mut st) = self.panes[s].take() {
            self.swap_pane(&mut st);
        }
        self.focus = s;
        self.after_focus();
    }

    /// Makes the chart at place `s` the one the toolbar and the panels act on.
    pub fn focus_pane(&mut self, s: usize) {
        if s == self.focus || s >= self.panes.len() {
            return;
        }
        let Some(mut st) = self.panes[s].take() else { return };
        self.swap_pane(&mut st);
        let f = self.focus;
        self.panes[f] = Some(st);
        self.focus = s;
        self.after_focus();
    }

    fn after_focus(&mut self) {
        self.reset_ticket();
        self.alltick_subscribe();
        self.load_chain();
        self.dirty = true;
    }

    /// Reloads a polled source once a minute or two.
    fn refresh_tick(&mut self) {
        let every = if self.tf.secs() <= 900 { 60 } else { 120 };
        if !self.loading() && self.last_refresh.elapsed() > Duration::from_secs(every) && self.shot_path.is_none() {
            let streaming = match self.cfd_src {
                CfdSource::Oanda => self.oanda.link.is_on(),
                CfdSource::AllTick => self.alltick.link.is_on(),
                CfdSource::Exness => self.exness.link.is_on() && self.source_quote(self.inst().cfd, CfdSource::Exness).is_some(),
                _ => false,
            };
            let polled = (self.cfd_src != CfdSource::Demo && !streaming) || self.fut_src == FutSource::Delayed || self.binance_here();
            if polled && crate::data::market_open_for(self.inst(), chrono::Utc::now().timestamp()) {
                self.load_data(false);
            } else {
                self.last_refresh = Instant::now();
            }
        }
    }
}

// ---------------------------------------------------------------- Fibonacci settings

#[derive(Clone, Debug, PartialEq)]
pub struct FibLevel {
    pub on: bool,
    pub value: f64,
    pub color: Color32,
}

/// How a Fibonacci retracement is drawn: which levels, and what is shown with them.
#[derive(Clone, Debug, PartialEq)]
pub struct FibCfg {
    pub levels: Vec<FibLevel>,
    /// The dashed line between the two anchor points.
    pub trend_line: bool,
    pub extend_left: bool,
    pub extend_right: bool,
    /// Level 0 at the first point instead of the second.
    pub reverse: bool,
    pub show_prices: bool,
    pub show_levels: bool,
    /// Level names as percent (61.8%) instead of ratios (0.618).
    pub percent: bool,
    pub labels_left: bool,
    pub background: bool,
    /// Opacity of the background bands, 0–1.
    pub opacity: f32,
    /// Every level in the drawing's own colour.
    pub one_color: bool,
}

pub const FIB_MAX_LEVELS: usize = 24;

impl Default for FibCfg {
    fn default() -> Self {
        let p = theme::pal();
        let on = [0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0];
        let off = [1.272, 1.414, 1.618, 2.0, 2.618, 3.618, 4.236];
        let colour = |k: usize, v: f64| if v == 0.0 || v == 1.0 { p.muted } else if v == 0.5 || v == 0.618 { p.gold } else { ind::ser(k) };
        let levels = on.iter().map(|v| (true, *v)).chain(off.iter().map(|v| (false, *v))).enumerate().map(|(k, (on, value))| FibLevel { on, value, color: colour(k, value) }).collect();
        FibCfg { levels, trend_line: true, extend_left: false, extend_right: false, reverse: false, show_prices: true, show_levels: true, percent: false, labels_left: false, background: true, opacity: 0.08, one_color: false }
    }
}

impl FibCfg {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "levels": self.levels.iter().map(|l| serde_json::json!({"on": l.on, "value": l.value, "color": [l.color.r(), l.color.g(), l.color.b()]})).collect::<Vec<_>>(),
            "trend_line": self.trend_line, "extend_left": self.extend_left, "extend_right": self.extend_right, "reverse": self.reverse,
            "show_prices": self.show_prices, "show_levels": self.show_levels, "percent": self.percent, "labels_left": self.labels_left,
            "background": self.background, "opacity": self.opacity, "one_color": self.one_color,
        })
    }

    pub fn from_json(v: &serde_json::Value) -> Option<FibCfg> {
        let list = v["levels"].as_array()?;
        let mut c = FibCfg::default();
        c.levels = list
            .iter()
            .take(FIB_MAX_LEVELS)
            .filter_map(|l| {
                let value = l["value"].as_f64().filter(|x| x.is_finite())?;
                let g = |k: usize| l["color"][k].as_u64().unwrap_or(160) as u8;
                Some(FibLevel { on: l["on"].as_bool().unwrap_or(true), value, color: Color32::from_rgb(g(0), g(1), g(2)) })
            })
            .collect();
        let b = |k: &str, d: bool| v[k].as_bool().unwrap_or(d);
        c.trend_line = b("trend_line", c.trend_line);
        c.extend_left = b("extend_left", false);
        c.extend_right = b("extend_right", false);
        c.reverse = b("reverse", false);
        c.show_prices = b("show_prices", true);
        c.show_levels = b("show_levels", true);
        c.percent = b("percent", false);
        c.labels_left = b("labels_left", false);
        c.background = b("background", true);
        c.opacity = (v["opacity"].as_f64().unwrap_or(0.08) as f32).clamp(0.0, 1.0);
        c.one_color = b("one_color", false);
        Some(c)
    }

    /// Prices of the levels that are shown, lowest ratio first: (ratio, price, own colour).
    pub fn prices(&self, a: f64, b: f64) -> Vec<(f64, f64, Color32)> {
        let (p0, p1) = if self.reverse { (a, b) } else { (b, a) };
        let mut v: Vec<(f64, f64, Color32)> = self.levels.iter().filter(|l| l.on && l.value.is_finite()).map(|l| (l.value, p0 + (p1 - p0) * l.value, l.color)).collect();
        v.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
        v
    }

    pub fn label(&self, ratio: f64, price: String) -> String {
        let name = if self.percent { format!("{:.1}%", ratio * 100.0) } else { format!("{:.3}", ratio) };
        match (self.show_levels, self.show_prices) {
            (true, true) => format!("{} ({})", name, price),
            (true, false) => name,
            (false, true) => price,
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod fib_tests {
    use super::*;

    #[test]
    fn levels_prices_and_saving() {
        let mut c = FibCfg::default();
        // drawn from a high of 110 (first point) to a low of 100: 0 at the low, 1 at the high
        let v = c.prices(110.0, 100.0);
        assert_eq!(v.len(), 7);
        assert_eq!((v[0].0, v[0].1), (0.0, 100.0));
        assert!((v[4].1 - 106.18).abs() < 1e-9 && v[6].1 == 110.0);
        // reversed: 0 at the first point; an extension level goes beyond the second
        c.reverse = true;
        c.levels.iter_mut().find(|l| l.value == 1.618).unwrap().on = true;
        let v = c.prices(110.0, 100.0);
        assert_eq!(v[0].1, 110.0);
        assert!((v.last().unwrap().1 - 93.82).abs() < 1e-9);
        assert_eq!(c.label(0.618, "106.18".into()), "0.618 (106.18)");
        c.percent = true;
        c.show_prices = false;
        assert_eq!(c.label(0.618, "106.18".into()), "61.8%");
        // what is saved comes back the same
        c.extend_right = true;
        c.opacity = 0.25;
        assert_eq!(FibCfg::from_json(&c.to_json()).unwrap(), c);
        assert!(FibCfg::from_json(&serde_json::Value::Null).is_none());
    }
}

// ---------------------------------------------------------------- footprint settings

pub const FP_MODES: [&str; 8] = ["Bid x Ask", "Bid x Ask ladder", "Bid x Ask histogram", "Bid x Ask imbalance", "Volume", "Volume profile", "Delta", "Delta profile"];
pub const FP_COLOURS: [&str; 5] = ["Delta", "Volume", "Bid / ask share", "Solid", "None"];

/// What the cells of the footprint chart show and how they are coloured.
#[derive(Clone, Debug, PartialEq)]
pub struct FpCfg {
    /// Index into `FP_MODES`.
    pub mode: usize,
    /// Index into `FP_COLOURS`.
    pub colour: usize,
    /// Rows a typical bar gets when the row height is automatic.
    pub rows: f32,
    /// Futures ticks per row; 0 = automatic.
    pub ticks: u32,
    pub imbalance: bool,
    /// One side against the other, diagonally, in percent (300 = three times).
    pub ratio: f32,
    pub imb_min: f32,
    /// Rows in a row that make a stacked imbalance; 0 = not marked.
    pub stacked: u32,
    pub poc: bool,
    pub value_area: bool,
    pub va_pct: f32,
    pub candle: bool,
    /// Delta and volume of the bar written under it.
    pub totals: bool,
    /// Numbers of rows with less volume than this are not written.
    pub min_size: f32,
    pub font: f32,
}

impl Default for FpCfg {
    fn default() -> Self {
        FpCfg { mode: 0, colour: 0, rows: 10.0, ticks: 0, imbalance: true, ratio: 300.0, imb_min: 0.0, stacked: 3, poc: true, value_area: false, va_pct: 70.0, candle: true, totals: true, min_size: 0.0, font: 11.0 }
    }
}

impl FpCfg {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "mode": self.mode, "colour": self.colour, "rows": self.rows, "ticks": self.ticks, "imbalance": self.imbalance, "ratio": self.ratio,
            "imb_min": self.imb_min, "stacked": self.stacked, "poc": self.poc, "value_area": self.value_area, "va_pct": self.va_pct,
            "candle": self.candle, "totals": self.totals, "min_size": self.min_size, "font": self.font,
        })
    }

    /// Missing or broken values fall back to the defaults.
    pub fn from_json(v: &serde_json::Value) -> FpCfg {
        let d = FpCfg::default();
        let f = |k: &str, d: f32, lo: f32, hi: f32| v[k].as_f64().map(|x| x as f32).filter(|x| x.is_finite()).unwrap_or(d).clamp(lo, hi);
        let b = |k: &str, d: bool| v[k].as_bool().unwrap_or(d);
        FpCfg {
            mode: (v["mode"].as_u64().unwrap_or(0) as usize).min(FP_MODES.len() - 1),
            colour: (v["colour"].as_u64().unwrap_or(0) as usize).min(FP_COLOURS.len() - 1),
            rows: f("rows", d.rows, 4.0, 60.0),
            ticks: v["ticks"].as_u64().unwrap_or(0).min(1000) as u32,
            imbalance: b("imbalance", d.imbalance),
            ratio: f("ratio", d.ratio, 100.0, 2000.0),
            imb_min: f("imb_min", d.imb_min, 0.0, 1e9),
            stacked: v["stacked"].as_u64().unwrap_or(d.stacked as u64).min(20) as u32,
            poc: b("poc", d.poc),
            value_area: b("value_area", d.value_area),
            va_pct: f("va_pct", d.va_pct, 10.0, 100.0),
            candle: b("candle", d.candle),
            totals: b("totals", d.totals),
            min_size: f("min_size", d.min_size, 0.0, 1e9),
            font: f("font", d.font, 8.0, 16.0),
        }
    }
}

impl App {
    /// Builds the price rows again for every chart of the window (the row height changed).
    pub fn regrid_all(&mut self) {
        for s in 0..self.panes.len() {
            if s != self.focus {
                self.swap_slot(s);
                self.rebuild(false);
                self.swap_slot(s);
            }
        }
        self.rebuild(false);
    }
}

#[cfg(test)]
mod fp_tests {
    use super::*;

    #[test]
    fn footprint_settings_and_cell_maths() {
        let mut c = FpCfg::default();
        c.mode = 5;
        c.ticks = 4;
        c.value_area = true;
        assert_eq!(FpCfg::from_json(&c.to_json()), c);
        assert_eq!(FpCfg::from_json(&serde_json::Value::Null), FpCfg::default());
        assert_eq!(FpCfg::from_json(&serde_json::json!({"mode": 99, "ratio": 5.0})).mode, FP_MODES.len() - 1);
        // rows from the bottom up: sold 10 / 5 / 1, bought 2 / 40 / 30
        let cl = Cluster { lo: 100.0, step: 1.0, bid: vec![10.0, 5.0, 1.0], ask: vec![2.0, 40.0, 30.0], even: false };
        let (buy, sell) = cl.imbalances(3.0, 0.0);
        assert_eq!(buy, vec![false, true, true]);
        assert_eq!(sell, vec![false, false, false]);
        assert_eq!(cl.imbalances(3.0, 35.0).0, vec![false, true, false]);
        assert_eq!((cl.volume(), cl.delta()), (88.0, 56.0));
        assert_eq!(cl.value_area(0.7), Some((1, 2)));
        assert_eq!(cl.value_area(1.0), Some((0, 2)));
    }
}

// ---------------------------------------------------------------- window layouts

/// Arrangements of the charts in one window: key, number of charts, what it looks like.
pub const LAYOUTS: [(&str, usize, &str); 12] = [
    ("1", 1, "One chart"),
    ("2h", 2, "Two charts side by side"),
    ("2v", 2, "Two charts, one above the other"),
    ("3h", 3, "Three columns"),
    ("3v", 3, "Three rows"),
    ("3l", 3, "One large on the left, two on the right"),
    ("3r", 3, "Two on the left, one large on the right"),
    ("3t", 3, "One large on top, two below"),
    ("3b", 3, "Two on top, one large below"),
    ("4g", 4, "Four charts, two by two"),
    ("4h", 4, "Four columns"),
    ("4v", 4, "Four rows"),
];

/// Places of the charts of a layout in a unit square, as [x0, y0, x1, y1]; `a` and `b` are the
/// places of its dividers (0.5 = the middle).
pub fn layout_cells(key: &str, a: f32, b: f32) -> Vec<[f32; 4]> {
    // three in a line: the first divider at a third when a = 0.5, the second halves the rest
    let (t1, t2) = (a * 2.0 / 3.0, a * 2.0 / 3.0 + (1.0 - a * 2.0 / 3.0) * b);
    match key {
        "2h" => vec![[0.0, 0.0, a, 1.0], [a, 0.0, 1.0, 1.0]],
        "2v" => vec![[0.0, 0.0, 1.0, a], [0.0, a, 1.0, 1.0]],
        "3h" => vec![[0.0, 0.0, t1, 1.0], [t1, 0.0, t2, 1.0], [t2, 0.0, 1.0, 1.0]],
        "3v" => vec![[0.0, 0.0, 1.0, t1], [0.0, t1, 1.0, t2], [0.0, t2, 1.0, 1.0]],
        "3l" => vec![[0.0, 0.0, a, 1.0], [a, 0.0, 1.0, b], [a, b, 1.0, 1.0]],
        "3r" => vec![[0.0, 0.0, a, b], [0.0, b, a, 1.0], [a, 0.0, 1.0, 1.0]],
        "3t" => vec![[0.0, 0.0, 1.0, a], [0.0, a, b, 1.0], [b, a, 1.0, 1.0]],
        "3b" => vec![[0.0, 0.0, b, a], [b, 0.0, 1.0, a], [0.0, a, 1.0, 1.0]],
        "4g" => vec![[0.0, 0.0, a, b], [a, 0.0, 1.0, b], [0.0, b, a, 1.0], [a, b, 1.0, 1.0]],
        "4h" => (0..4).map(|k| [k as f32 / 4.0, 0.0, (k + 1) as f32 / 4.0, 1.0]).collect(),
        "4v" => (0..4).map(|k| [0.0, k as f32 / 4.0, 1.0, (k + 1) as f32 / 4.0]).collect(),
        _ => vec![[0.0, 0.0, 1.0, 1.0]],
    }
}

/// The dividers of a layout that can be dragged: (moves `a` rather than `b`, is an upright
/// line, [x0, y0, x1, y1] in the unit square).
pub fn layout_dividers(key: &str, a: f32, b: f32) -> Vec<(bool, bool, [f32; 4])> {
    let (t1, t2) = (a * 2.0 / 3.0, a * 2.0 / 3.0 + (1.0 - a * 2.0 / 3.0) * b);
    match key {
        "2h" => vec![(true, true, [a, 0.0, a, 1.0])],
        "2v" => vec![(true, false, [0.0, a, 1.0, a])],
        "3h" => vec![(true, true, [t1, 0.0, t1, 1.0]), (false, true, [t2, 0.0, t2, 1.0])],
        "3v" => vec![(true, false, [0.0, t1, 1.0, t1]), (false, false, [0.0, t2, 1.0, t2])],
        "3l" => vec![(true, true, [a, 0.0, a, 1.0]), (false, false, [a, b, 1.0, b])],
        "3r" => vec![(true, true, [a, 0.0, a, 1.0]), (false, false, [0.0, b, a, b])],
        "3t" => vec![(true, false, [0.0, a, 1.0, a]), (false, true, [b, a, b, 1.0])],
        "3b" => vec![(true, false, [0.0, a, 1.0, a]), (false, true, [b, 0.0, b, a])],
        "4g" => vec![(true, true, [a, 0.0, a, 1.0]), (false, false, [0.0, b, 1.0, b])],
        _ => Vec::new(),
    }
}

/// The new place of a divider dragged to (`x`, `y`) of the unit square.
pub fn layout_drag(key: &str, moves_a: bool, upright: bool, (a, b): (f32, f32), x: f32, y: f32) -> (f32, f32) {
    let v = if upright { x } else { y };
    let line3 = key == "3h" || key == "3v";
    let lim = |v: f32| v.clamp(0.15, 0.85);
    match (line3, moves_a) {
        (true, true) => (lim(v * 1.5), b),
        (true, false) => {
            let t1 = a * 2.0 / 3.0;
            (a, lim((v - t1) / (1.0 - t1).max(1e-6)))
        }
        (false, true) => (lim(v), b),
        (false, false) => (a, lim(v)),
    }
}

impl App {
    /// Arranges the window by layout `k`: charts are added (those dropped earlier come back
    /// first, otherwise copies of the active one) or the last ones are put away.
    pub fn set_layout(&mut self, k: usize) {
        let k = k.min(LAYOUTS.len() - 1);
        let n = LAYOUTS[k].1.min(MAX_PANES);
        self.detached.clear();
        // the active chart stays
        if self.focus >= n {
            self.panes.swap(0, self.focus);
            self.focus = 0;
        }
        let keep = self.focus;
        while self.panes.len() > n {
            let last = self.panes.len() - 1;
            self.focus_pane(last);
            let mut t = Tab::one(self.tab_kind, self.sel, self.tf, self.chart_type, self.actives.iter().map(|a| a.cfg()).collect(), self.bar_w);
            t.bar_mode = self.bar_mode;
            t.opts = self.opts;
            self.parked.push(t);
            self.close_pane();
        }
        while self.panes.len() < n {
            if !self.add_pane_quiet() {
                break;
            }
            if let Some(t) = self.parked.pop() {
                self.tab_kind = t.kind;
                self.sel = t.sym.min(self.insts.len() - 1);
                self.tf = t.tf;
                self.chart_type = t.chart_type;
                self.bar_w = if t.bar_w.is_finite() { t.bar_w.clamp(1.0, 220.0) } else { 9.0 };
                self.actives = t.layers.into_iter().map(Active::from_cfg).collect();
                self.bar_mode = t.bar_mode;
                self.opts = t.opts;
            }
            self.load_data(true);
        }
        self.focus_pane(keep);
        if self.layout != k {
            self.split_ab = (0.5, 0.5);
        }
        self.layout = k;
        self.sync_edge = f64::NAN;
        if n == 1 {
            self.pane_max = false;
        }
    }

    /// The layout always has as many places as there are charts.
    pub fn fix_layout(&mut self) {
        // the charts of last time are still being opened
        if !self.panes_restore.is_empty() || self.panes_arg > self.panes.len() {
            return;
        }
        let n = self.panes.len().max(1);
        if LAYOUTS[self.layout.min(LAYOUTS.len() - 1)].1 != n {
            self.layout = LAYOUTS.iter().position(|l| l.1 == n).unwrap_or(0);
            self.split_ab = (0.5, 0.5);
        }
        if n == 1 {
            self.pane_max = false;
        }
    }

    /// Carries what is synchronised from the active chart to the others: symbol, interval,
    /// and the time at the right edge.
    pub fn sync_panes(&mut self) {
        if self.panes.len() < 2 {
            return;
        }
        let (sel, tf, link) = (self.sel, self.tf, self.opts.link);
        for s in 0..self.panes.len() {
            let Some(c) = self.panes[s].as_ref() else { continue };
            let together = symbol_follows(self.sync_symbol, link, c.opts.link);
            let (sym, int) = (together && c.sel != sel, self.sync_tf && c.tf != tf);
            if sym || int {
                self.swap_slot(s);
                if sym {
                    self.sel = sel;
                    self.sel_draw = None;
                    self.draw_edit = None;
                }
                if int {
                    self.tf = tf;
                }
                self.load_data(true);
                self.swap_slot(s);
            }
        }
        if self.sync_time && !self.md.cfd.is_empty() {
            let (t, over) = self.edge_time();
            if t + over != self.sync_edge {
                self.sync_edge = t + over;
                self.scroll_others_to(t, over, self.focus);
            }
        }
    }

    /// Where the right edge of the chart in place is: the time there (no later than the end of
    /// the last bar) and how many empty bars lie beyond the last one.
    pub fn edge_time(&self) -> (f64, f64) {
        let n = self.md.cfd.len() as f64;
        (self.time_at(self.right_edge.min(n)), (self.right_edge - n).max(0.0))
    }

    fn set_edge(&mut self, t: f64, over: f64) {
        let n = self.md.cfd.len() as f64;
        self.right_edge = self.idx_of(t).min(n) + if self.idx_of(t) >= n { over } else { 0.0 };
    }

    /// The link colour of the chart at place `s`.
    pub fn link_of(&self, s: usize) -> u8 {
        if s == self.focus {
            self.opts.link
        } else {
            self.panes.get(s).and_then(|c| c.as_ref()).map(|c| c.opts.link).unwrap_or(0)
        }
    }

    /// Scrolls the charts that go with `from` to the same moment at the right edge, with the
    /// same empty space after the last bar: those of its link colour, or, when it has none,
    /// the others without a colour.
    pub fn scroll_others_to(&mut self, t: f64, over: f64, from: usize) {
        let link = self.link_of(from);
        for s in 0..self.panes.len() {
            if s == from || !symbol_follows(true, link, self.link_of(s)) {
                continue;
            }
            if s == self.focus {
                if !self.md.cfd.is_empty() {
                    self.set_edge(t, over);
                    let (t2, o2) = self.edge_time();
                    self.sync_edge = t2 + o2;
                }
            } else if self.panes[s].as_ref().map(|c| !c.md.cfd.is_empty()).unwrap_or(false) {
                self.swap_slot(s);
                self.set_edge(t, over);
                self.swap_slot(s);
            }
        }
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn layouts_fill_the_window_without_overlap() {
        for (key, n, _) in LAYOUTS {
            for (a, b) in [(0.5, 0.5), (0.3, 0.7), (0.85, 0.15)] {
                let cells = layout_cells(key, a, b);
                assert_eq!(cells.len(), n, "{key}");
                let area: f32 = cells.iter().map(|c| (c[2] - c[0]) * (c[3] - c[1])).sum();
                assert!((area - 1.0).abs() < 1e-5, "{key} covers {area}");
                assert!(cells.iter().all(|c| c[2] > c[0] && c[3] > c[1] && c[0] >= 0.0 && c[3] <= 1.0001), "{key}");
            }
        }
        // three columns start as thirds; dragging a divider puts it under the pointer
        let c = layout_cells("3h", 0.5, 0.5);
        assert!((c[0][2] - 1.0 / 3.0).abs() < 1e-6 && (c[1][2] - 2.0 / 3.0).abs() < 1e-6);
        let (a, b) = layout_drag("3h", true, true, (0.5, 0.5), 0.4, 0.0);
        assert!((layout_cells("3h", a, b)[0][2] - 0.4).abs() < 1e-6);
        let (a, b) = layout_drag("3h", false, true, (a, b), 0.8, 0.0);
        assert!((layout_cells("3h", a, b)[1][2] - 0.8).abs() < 1e-6);
        assert_eq!(layout_drag("4g", false, false, (0.5, 0.5), 0.2, 0.99), (0.5, 0.85));
        assert_eq!(layout_dividers("3l", 0.6, 0.4), vec![(true, true, [0.6, 0.0, 0.6, 1.0]), (false, false, [0.6, 0.4, 1.0, 0.4])]);
    }
}

// ---------------------------------------------------------------- bars not made by time

impl App {
    /// Puts the time bars back in place of the bars that are shown.
    pub fn unview(&mut self) {
        if let Some(raw) = self.raw_cfd.take() {
            self.md.cfd = raw;
        }
    }

    /// Joins the time bars, and everything counted per bar, into range / volume / tick / Renko
    /// bars. The time bars are kept aside for the next rebuild.
    fn apply_view(&mut self) {
        use crate::data::{build_bars, join_aligned, join_clusters, BarMode};
        if self.bar_mode == BarMode::Time || self.md.cfd.is_empty() {
            return;
        }
        let vol: Vec<f64> = (0..self.md.cfd.len()).map(|i| self.aligned.get(i).and_then(|b| b.as_ref()).map(|b| b.v).unwrap_or(0.0)).collect();
        let built = build_bars(self.bar_mode, &self.md.cfd, &vol);
        self.bar_size_used = built.size;
        let last_basis = |b: usize| self.basis.get(b).cloned().unwrap_or(f64::NAN);
        let aligned: Vec<Option<Bar>> = built.src.iter().map(|s| s.and_then(|(a, b)| join_aligned(&self.aligned, a, b))).collect();
        let mut basis: Vec<f64> = built.src.iter().map(|s| s.map(|(_, b)| last_basis(b)).unwrap_or(f64::NAN)).collect();
        // a further brick of the same moment has the basis of the one before
        for k in 1..basis.len() {
            if !basis[k].is_finite() {
                basis[k] = basis[k - 1];
            }
        }
        let clusters: Vec<Option<Cluster>> = built.src.iter().map(|s| s.and_then(|(a, b)| join_clusters(&self.clusters, a, b))).collect();
        self.aligned = aligned;
        self.basis = basis;
        self.clusters = clusters;
        self.raw_cfd = Some(std::mem::replace(&mut self.md.cfd, built.bars));
    }

    /// Changes what closes a bar of the chart in place.
    pub fn set_bar_mode(&mut self, mode: crate::data::BarMode) {
        if mode != self.bar_mode {
            self.bar_mode = mode;
            self.rebuild(false);
            self.right_edge = self.md.cfd.len() as f64 + 6.0;
            self.auto_y = true;
        }
    }
}

// ---------------------------------------------------------------- new drawings, templates

impl Drawing {
    /// Sets the target and the stop of a planned trade from the two dragged points: a drag the
    /// way of the trade gives the target (stop at half that distance), a drag against it the
    /// stop (target at twice that distance).
    pub fn init_position(&mut self) {
        let long = self.tool == Tool::Long;
        let entry = self.a.1;
        let mut other = self.b.1;
        if (other - entry).abs() < entry.abs() * 1e-5 {
            other = entry * if long { 1.005 } else { 0.995 };
        }
        let with_trade = if long { other > entry } else { other < entry };
        let (target, stop) = if with_trade { (other, entry - (other - entry) / 2.0) } else { (entry + (entry - other) * 2.0, other) };
        self.b.1 = target;
        self.c = stop;
    }

    /// Reward divided by risk of a planned trade.
    pub fn risk_reward(&self) -> f64 {
        let risk = (self.a.1 - self.c).abs();
        if risk > 0.0 { (self.b.1 - self.a.1).abs() / risk } else { f64::NAN }
    }
}

impl App {
    /// A new drawing with the look saved for its tool.
    pub fn new_drawing(&self, sym: &str, tool: Tool, a: (f64, f64), b: (f64, f64)) -> Drawing {
        let mut dr = Drawing::new(sym, tool, a, b);
        if tool == Tool::Fib {
            dr.fib = self.fib_default.clone();
        }
        if matches!(tool, Tool::Long | Tool::Short) {
            dr.init_position();
        }
        if let Some((c, w, d)) = self.draw_styles.get(tool.key()) {
            dr.color = *c;
            dr.width = *w;
            dr.dashed = *d;
        }
        dr
    }

    pub fn save_template(&mut self) {
        let name = self.tpl_name.trim().to_string();
        if name.is_empty() {
            return self.toast("Give the template a name first", true);
        }
        let layers: Vec<LayerCfg> = self.actives.iter().map(|a| a.cfg()).collect();
        match self.templates.iter_mut().find(|t| t.0 == name) {
            Some(t) => t.1 = layers,
            None => self.templates.push((name, layers)),
        }
        self.tpl_name.clear();
    }

    /// Replaces the indicators of the chart in place with those of template `k`.
    pub fn apply_template(&mut self, k: usize) {
        if let Some((_, layers)) = self.templates.get(k) {
            self.actives = layers.iter().cloned().map(Active::from_cfg).collect();
            self.edit_ind = None;
            self.dirty = true;
        }
    }
}

#[cfg(test)]
mod position_tests {
    use super::*;

    #[test]
    fn planned_trade_gets_target_and_stop_from_the_drag() {
        // long, dragged up: that is the target; the stop is half as far below
        let mut d = Drawing::new("X", Tool::Long, (0.0, 100.0), (10.0, 104.0));
        d.init_position();
        assert_eq!((d.b.1, d.c, d.risk_reward()), (104.0, 98.0, 2.0));
        // long, dragged down: that is the stop; the target is twice as far above
        let mut d = Drawing::new("X", Tool::Long, (0.0, 100.0), (10.0, 99.0));
        d.init_position();
        assert_eq!((d.b.1, d.c), (102.0, 99.0));
        // short, dragged down: target below, stop above
        let mut d = Drawing::new("X", Tool::Short, (0.0, 100.0), (10.0, 96.0));
        d.init_position();
        assert_eq!((d.b.1, d.c, d.risk_reward()), (96.0, 102.0, 2.0));
        assert_eq!(Tool::from_key("volrange"), Some(Tool::VolRange));
        assert_eq!(Tool::from_key("avwap"), Some(Tool::Avwap));
        let h = Hotkey { key: egui::Key::B, ctrl: true, shift: true, alt: false };
        assert_eq!((h.label().as_str(), Hotkey::parse("Ctrl+Shift+B")), ("Ctrl+Shift+B", Some(h)));
        assert_eq!(Hotkey::parse("F9").map(|h| h.label()), Some("F9".to_string()));
        assert_eq!((Hotkey::parse("Hyper+B"), Hotkey::parse("")), (None, None));
    }
}
