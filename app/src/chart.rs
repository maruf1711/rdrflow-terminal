//! The chart: CFD candles (or footprint), futures-derived layers on the CFD price scale,
//! drawings, paper positions, lower panes, legend and crosshair.

use crate::app::*;
use crate::data::*;
use crate::fmt;
use crate::icons::{self, Icon};
use crate::indicators::{self as ind, Pane, RowKind, Style};
use crate::theme::{self, pal};
use crate::trade::Side;
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui};

pub struct Geo {
    pub plot: Rect,
    pub right_edge: f64,
    pub bw: f32,
    pub lo: f64,
    pub hi: f64,
}

impl Geo {
    pub fn x(&self, i: f64) -> f32 {
        self.plot.right() - ((self.right_edge - i) as f32 - 0.5) * self.bw
    }
    pub fn idx(&self, x: f32) -> f64 {
        self.right_edge - ((self.plot.right() - x) / self.bw) as f64 - 0.5
    }
    pub fn y(&self, p: f64) -> f32 {
        self.plot.bottom() - ((p - self.lo) / (self.hi - self.lo)) as f32 * self.plot.height()
    }
    pub fn price(&self, y: f32) -> f64 {
        self.lo + ((self.plot.bottom() - y) / self.plot.height()) as f64 * (self.hi - self.lo)
    }
}

fn nice_ticks(lo: f64, hi: f64, target: usize) -> Vec<f64> {
    let span = (hi - lo).max(1e-12);
    let raw = span / target.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw).unwrap_or(10.0 * mag);
    let mut v = (lo / step).ceil() * step;
    let mut out = Vec::new();
    while v <= hi && out.len() < 200 {
        out.push(v);
        v += step;
    }
    out
}

/// Height of a pin bar's triangle for a number of bars on screen, before the desktop scale: the
/// original's table (11 up to 20 bars, 1 from 1260 on), read between its points.
fn pin_size(bars: f32) -> f32 {
    const T: [(f32, f32); 10] = [(20.0, 11.0), (30.0, 6.0), (50.0, 5.0), (75.0, 5.0), (110.0, 4.0), (180.0, 3.0), (220.0, 2.0), (400.0, 1.7), (700.0, 1.4), (1260.0, 1.0)];
    if bars <= T[0].0 {
        return T[0].1;
    }
    for w in T.windows(2) {
        if bars <= w[1].0 {
            return w[0].1 + (w[1].1 - w[0].1) * (bars - w[0].0) / (w[1].0 - w[0].0);
        }
    }
    T[9].1
}

/// The original's mark of an accumulation day: a battery with a bolt, centred on `x`, standing
/// at the foot of the price pane. Drawn on its 29 x 18 grid; the size follows the bar spacing.
fn battery(p: &egui::Painter, x: f32, pane: Rect, spacing: f32, color: Color32, bolt: Color32) {
    let base = (10.0 * ind::QUBE_SCALE * (pane.width() / 400.0).clamp(1.0, 1.25) * (spacing / 6.0).clamp(0.15, 1.0)).max(1.5 * ind::QUBE_MIN);
    let (w, h) = (2.9 * base, 1.8 * base);
    let (sx, sy) = (w / 29.0, h / 18.0);
    let (left, top) = (x - w / 2.0, pane.top() + pane.height() * 0.985 - h);
    let at = |gx: f32, gy: f32| pos2(left + gx * sx, top + gy * sy);
    let line = Stroke::new((0.5 * sx).max(0.3), color);
    for r in [Rect::from_min_max(at(0.25, 1.25), at(24.75, 14.75)), Rect::from_min_max(at(25.25, 5.25), at(28.75, 11.75))] {
        p.rect_filled(r, 0.0, color);
        p.rect_stroke(r, 0.0, line);
    }
    let b = [at(12.503, 10.488), at(6.349, 10.145), at(13.069, 0.343), at(12.72, 6.609), at(18.874, 6.952), at(12.154, 16.754)];
    // (the original fills the bolt white; here it takes the chart's background, the same thing
    // on a light chart)
    p.add(Shape::convex_polygon(vec![b[0], b[1], b[2], b[3]], bolt, Stroke::NONE));
    p.add(Shape::convex_polygon(vec![b[0], b[3], b[5], b[4]], bolt, Stroke::NONE));
    p.add(Shape::closed_line(b.to_vec(), Stroke::new(line.width * 0.7, color)));
}

fn dashed(p: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke, dash: f32, gap: f32) {
    p.extend(Shape::dashed_line(&[a, b], stroke, dash, gap));
}

fn heikin(bars: &[Bar]) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::with_capacity(bars.len());
    for (i, b) in bars.iter().enumerate() {
        let c = (b.o + b.h + b.l + b.c) / 4.0;
        let o = if i == 0 { (b.o + b.c) / 2.0 } else { (out[i - 1].o + out[i - 1].c) / 2.0 };
        out.push(Bar { o, c, h: b.h.max(o).max(c), l: b.l.min(o).min(c), ..*b });
    }
    out
}

/// Compact number for axes and tables.
pub fn short_num(v: f64) -> String {
    let a = v.abs();
    if !v.is_finite() {
        "".into()
    } else if a < 1e-9 {
        "0".into()
    } else if a >= 1e6 {
        format!("{:.1}M", v / 1e6)
    } else if a >= 10_000.0 {
        format!("{:.0}K", v / 1e3)
    } else if a >= 1000.0 {
        format!("{:.1}K", v / 1e3)
    } else if a >= 100.0 || v.fract() == 0.0 {
        format!("{:.0}", v)
    } else if a >= 1.0 {
        format!("{:.2}", v)
    } else {
        format!("{:.4}", v)
    }
}

/// Time left in a candle: 00:42, 1:05:09, or 2d 05h for long bars.
pub fn candle_timer(secs: i64) -> String {
    let s = secs.max(0);
    if s >= 86400 {
        format!("{}d {:02}h", s / 86400, (s % 86400) / 3600)
    } else if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() > 0.0 { ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
    (p - (a + ab * t)).length()
}

/// Which chart of a split window is being drawn: its widgets get their own ids.
static PANE_SLOT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn set_pane_slot(s: usize) {
    PANE_SLOT.store(s, std::sync::atomic::Ordering::Relaxed);
}

/// Colour of a calendar event by its impact.
pub fn news_colour(impact: u8) -> Color32 {
    match impact {
        3 => Color32::from_rgb(232, 76, 76),
        2 => Color32::from_rgb(240, 150, 60),
        1 => Color32::from_rgb(226, 204, 92),
        _ => Color32::from_rgb(128, 136, 150),
    }
}

fn cid(x: impl std::hash::Hash) -> egui::Id {
    egui::Id::new((PANE_SLOT.load(std::sync::atomic::Ordering::Relaxed), x))
}


thread_local! {
    /// The pointer is on one of the small buttons drawn over a chart, this frame.
    static ON_BUTTON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A button drawn over the chart. The chart, its price scale and the trade levels under it set
/// cursors of their own (cross, resize); on a button the plain arrow is the right one.
fn click_at(ui: &Ui, r: Rect, id: egui::Id) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    if resp.hovered() {
        ON_BUTTON.with(|b| b.set(true));
    }
    resp
}

/// Called once the whole window is laid out: the arrow wins over what lay under a button.
pub fn settle_cursor(ctx: &egui::Context) {
    if ON_BUTTON.with(|b| b.replace(false)) {
        ctx.set_cursor_icon(egui::CursorIcon::Default);
    }
}

/// Makes a horizontal trade level draggable along its whole length. While the mouse is held the
/// new price is kept in `drag`; the price is returned once, when the mouse is released.
fn drag_level(ui: &Ui, id: egui::Id, main: Rect, geo: &Geo, price: f64, line: &TradeLine, drag: &mut Option<(TradeLine, f64)>) -> Option<f64> {
    let held = drag.as_ref().map(|d| d.0 == *line).unwrap_or(false);
    let y = geo.y(price);
    // a level outside the visible prices is not drawn, so it cannot be grabbed either
    if !held && (y < main.top() + 2.0 || y > main.bottom() - 2.0) {
        return None;
    }
    let y = y.clamp(main.top() + 4.0, main.bottom() - 4.0);
    let r = ui.interact(Rect::from_min_max(pos2(main.left(), y - 4.0), pos2(main.right(), y + 4.0)), id, Sense::drag());
    if r.hovered() || r.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if r.dragged() {
        let origin = ui.input(|i| i.pointer.press_origin());
        if let Some(h) = r.interact_pointer_pos() {
            // a press without movement is a click, not a move
            if held || origin.map(|o| (h.y - o.y).abs() > 3.0).unwrap_or(true) {
                *drag = Some((line.clone(), geo.price(h.y.clamp(main.top(), main.bottom()))));
            }
        }
    }
    if r.drag_stopped() {
        if let Some((l, px)) = drag.take() {
            if l == *line {
                return Some(px);
            }
        }
    }
    None
}

/// The colour of an indicator's mark in the legend: that of its first line that is shown (for a
/// line coloured bar by bar, the colour of its latest bar); the layer colour when it has no lines.
fn legend_colour(a: &crate::app::Active) -> Color32 {
    let shown = a.out.lines.iter().enumerate().find(|(j, _)| !a.styles.get(*j).map(|s| s.hidden).unwrap_or(false));
    match shown {
        Some((_, l)) => match &l.colors {
            Some(c) => (0..c.len().min(l.values.len())).rev().find(|i| !l.values[*i].is_nan()).map(|i| c[i]).unwrap_or(l.color),
            None => l.color,
        },
        None => a.color,
    }
}

impl App {
    pub fn ui_chart(&mut self, ui: &mut Ui) {
        let pl = *pal();
        let full = ui.max_rect();
        let axis_w = 78.0;
        let time_h = 24.0;
        let inst = self.inst().clone();
        let n = self.md.cfd.len();
        self.chart_rect = full;
        if n == 0 {
            self.chart_empty(ui, full);
            return;
        }
        // lower panes: line panes share the space, a table pane is as tall as its rows
        let lowers: Vec<usize> = self.actives.iter().enumerate().filter(|(_, a)| a.visible && ind::def(a.id).pane == Pane::Lower).map(|(k, _)| k).collect();
        let mut pane_heights: Vec<f32> = lowers
            .iter()
            .map(|k| {
                let a = &self.actives[*k];
                if !a.out.table.is_empty() {
                    a.out.table.len() as f32 * 18.0 + 6.0
                } else {
                    ((full.height() - time_h) * 0.4 / lowers.len() as f32).clamp(60.0, 96.0)
                }
            })
            .collect();
        let lower_total: f32 = pane_heights.iter().sum();
        let lower_room = (full.height() - time_h - 80.0).max(0.0);
        if lower_total > lower_room && lower_total > 0.0 {
            for h in pane_heights.iter_mut() {
                *h *= lower_room / lower_total;
            }
        }
        let lower_total: f32 = pane_heights.iter().sum();
        let main = Rect::from_min_max(full.min, pos2(full.right() - axis_w, (full.bottom() - time_h - lower_total).max(full.top() + 80.0)));
        let bars: Vec<Bar> = if self.chart_type == ChartType::Heikin { heikin(&self.md.cfd) } else { self.md.cfd.clone() };
        let step_secs = self.tf.secs();

        // ---------------- input
        let plot_rect = Rect::from_min_max(full.min, pos2(full.right() - axis_w, full.bottom() - time_h));
        let resp = ui.interact(plot_rect, cid("chart"), Sense::click_and_drag());
        let axis_rect = Rect::from_min_max(pos2(main.right(), main.top()), pos2(full.right(), main.bottom()));
        let axis_resp = ui.interact(axis_rect, cid("chart-axis"), Sense::click_and_drag());
        let hover = resp.hover_pos();
        // (the view was moved by hand this frame: at the first bars that asks for older history)
        let edge_before = self.right_edge;
        if resp.hovered() {
            let (scroll, shift) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers.shift));
            if scroll.x != 0.0 || (shift && scroll.y != 0.0) {
                self.right_edge -= ((scroll.x + if shift { scroll.y } else { 0.0 }) / self.bar_w) as f64;
            } else if scroll.y != 0.0 {
                let anchor_x = hover.map(|h| h.x).unwrap_or(main.right());
                let g = Geo { plot: main, right_edge: self.right_edge, bw: self.bar_w, lo: 0.0, hi: 1.0 };
                let anchor_i = g.idx(anchor_x);
                let nb = (self.bar_w * (1.0 + scroll.y * 0.0025)).clamp(1.0, 220.0);
                self.right_edge = anchor_i + ((main.right() - anchor_x) / nb) as f64 + 0.5;
                self.bar_w = nb;
            }
        }
        // keep some bars on screen
        let vis = (main.width() / self.bar_w) as f64;
        self.right_edge = self.right_edge.clamp(3.0, (n as f64 + vis * 0.8).max(3.0));
        if (self.right_edge != edge_before || resp.dragged()) && n > 0 && self.right_edge - vis < crate::app::OLDER_MARGIN {
            self.want_older();
        }

        // ---------------- price range
        let first = ((self.right_edge - vis).floor().max(0.0)) as usize;
        let last = (self.right_edge.ceil().max(0.0) as usize).min(n);
        if self.auto_y {
            let (mut lo, mut hi) = (f64::MAX, f64::MIN);
            for b in bars.iter().take(last).skip(first) {
                lo = lo.min(b.l);
                hi = hi.max(b.h);
            }
            if !(hi > lo) {
                let c = bars[n - 1].c;
                let e = (c.abs() * 0.001).max(1e-6);
                lo = c - e;
                hi = c + e;
            }
            let pad = (hi - lo) * 0.08;
            self.y_lo = lo - pad;
            self.y_hi = hi + pad;
        }
        if axis_resp.dragged() {
            let k = (axis_resp.drag_delta().y * 0.006).exp() as f64;
            let mid = (self.y_lo + self.y_hi) / 2.0;
            let half = ((self.y_hi - self.y_lo) / 2.0 * k).max((mid.abs() * 1e-6).max(1e-9));
            self.y_lo = mid - half;
            self.y_hi = mid + half;
            self.auto_y = false;
        }
        if axis_resp.double_clicked() {
            self.auto_y = true;
        }
        if axis_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        let geo = Geo { plot: main, right_edge: self.right_edge, bw: self.bar_w, lo: self.y_lo, hi: self.y_hi };

        // pointer in chart coordinates, with the magnet
        let snap = |app: &App, h: Pos2| -> (f64, f64) {
            let idx = geo.idx(h.x);
            let mut price = geo.price(h.y);
            if app.magnet {
                let i = idx.round();
                if i >= 0.0 && (i as usize) < n {
                    let b = &bars[i as usize];
                    let best = [b.o, b.h, b.l, b.c].into_iter().min_by(|x, y| (geo.y(*x) - h.y).abs().total_cmp(&(geo.y(*y) - h.y).abs())).unwrap();
                    if (geo.y(best) - h.y).abs() < 14.0 {
                        price = best;
                    }
                }
            }
            (app.time_at(idx), price)
        };
        let to_px = |app: &App, pt: (f64, f64)| pos2(geo.x(app.idx_of(pt.0)), geo.y(pt.1));

        // ---------------- drawing tools, selection, panning
        // an armed alert takes the next click on the chart as its price
        if self.alert_arm {
            if hover.map(|h| main.contains(h)).unwrap_or(false) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            if resp.clicked() {
                if let Some(h) = resp.interact_pointer_pos().filter(|h| main.contains(*h)) {
                    self.add_alert(geo.price(h.y));
                }
                self.alert_arm = false;
            }
        }
        let sym = inst.cfd;
        if self.tool == Tool::Cursor {
            // what is under the pointer: a handle of the selected drawing first, then any drawing
            let under = |app: &App, h: Pos2| -> Option<(usize, DragMode)> {
                if !main.contains(h) {
                    return None;
                }
                app.hit_handle(&geo, h).or_else(|| app.hit_drawing(&geo, main, h).map(|k| (k, DragMode::Move)))
            };
            let over = hover.and_then(|h| under(self, h));
            self.hover_draw = over.map(|o| o.0);
            if let (Some((_, mode)), false) = (over, self.lock_draw) {
                ui.ctx().set_cursor_icon(if mode == DragMode::Move { egui::CursorIcon::Grab } else { egui::CursorIcon::Crosshair });
            }
            if resp.drag_started() {
                self.drag_mode = DragMode::None;
                self.drag_from = None;
                let origin = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
                if let (Some(h), false) = (origin, self.lock_draw) {
                    // a press on a drawing selects it and starts moving it in the same gesture
                    if let Some((k, mode)) = under(self, h) {
                        self.sel_draw = Some(k);
                        self.drag_mode = mode;
                        self.drag_from = Some((self.time_at(geo.idx(h.x)), geo.price(h.y)));
                    }
                }
            }
            if resp.dragged() {
                match (self.drag_mode, self.sel_draw, resp.interact_pointer_pos()) {
                    (DragMode::Move, Some(k), Some(h)) if k < self.drawings.len() => {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        let from = self.drag_from.unwrap_or((0.0, 0.0));
                        let now_pt = (self.time_at(geo.idx(h.x)), geo.price(h.y));
                        let (mut di, mut dp) = (geo.idx(h.x) - self.idx_of(from.0), now_pt.1 - from.1);
                        // a level only moves in price, a vertical line only in time
                        match self.drawings[k].tool {
                            Tool::HLine => di = 0.0,
                            Tool::VLine | Tool::Avwap => dp = 0.0,
                            _ => {}
                        }
                        let (a, b) = (self.drawings[k].a, self.drawings[k].b);
                        let (ta, tb) = (self.time_at(self.idx_of(a.0) + di), self.time_at(self.idx_of(b.0) + di));
                        let d = &mut self.drawings[k];
                        d.a = (ta, a.1 + dp);
                        d.b = (tb, b.1 + dp);
                        if d.c.is_finite() {
                            d.c += dp;
                        }
                        self.drag_from = Some(now_pt);
                    }
                    (mode @ (DragMode::HandleA | DragMode::HandleB), Some(k), Some(h)) if k < self.drawings.len() => {
                        let pt = snap(self, h);
                        if mode == DragMode::HandleA {
                            self.drawings[k].a = pt;
                        } else {
                            self.drawings[k].b = pt;
                        }
                    }
                    (DragMode::HandleC, Some(k), Some(h)) if k < self.drawings.len() => {
                        self.drawings[k].c = snap(self, h).1;
                    }
                    _ => {
                        self.right_edge -= (resp.drag_delta().x / self.bar_w) as f64;
                        if !self.auto_y {
                            let dp = (resp.drag_delta().y / main.height()) as f64 * (self.y_hi - self.y_lo);
                            self.y_lo += dp;
                            self.y_hi += dp;
                        }
                    }
                }
            }
            if resp.drag_stopped() {
                self.drag_mode = DragMode::None;
                self.drag_from = None;
            }
            let at_pointer = resp.interact_pointer_pos().and_then(|h| under(self, h)).map(|o| o.0);
            if resp.clicked() {
                self.sel_draw = at_pointer;
                if at_pointer.is_none() {
                    self.draw_edit = None;
                }
            }
            // a right-click on the empty chart opens the menu of what can be done at that price
            if resp.secondary_clicked() {
                self.ctx_pt = match at_pointer {
                    Some(_) => None,
                    None => resp.interact_pointer_pos().filter(|h| main.contains(*h)).map(|h| (self.time_at(geo.idx(h.x)), geo.price(h.y))),
                };
            }
            if let Some(pt) = self.ctx_pt {
                resp.context_menu(|ui| self.ui_chart_menu(ui, pt));
            }
            // double-click or right-click on a drawing opens its settings
            if resp.double_clicked() || resp.secondary_clicked() {
                match at_pointer {
                    Some(k) => {
                        self.sel_draw = Some(k);
                        self.draw_edit = Some(k);
                    }
                    None if resp.double_clicked() => {
                        self.right_edge = n as f64 + 6.0;
                        self.auto_y = true;
                    }
                    None => {}
                }
            }
        } else if let Some(h) = resp.interact_pointer_pos().or(hover) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            let pt = snap(self, h);
            let one_click = matches!(self.tool, Tool::HLine | Tool::VLine | Tool::Text | Tool::Avwap);
            if one_click {
                if resp.clicked() && main.contains(h) {
                    let dr = self.new_drawing(sym, self.tool, pt, pt);
                    self.drawings.push(dr);
                    self.sel_draw = Some(self.drawings.len() - 1);
                    if self.tool == Tool::Text {
                        self.text_edit = self.sel_draw;
                    }
                    self.tool = Tool::Cursor;
                }
            } else {
                if resp.drag_started() {
                    // the line starts where the mouse was pressed, not where the drag was recognised
                    let o = ui.input(|i| i.pointer.press_origin()).unwrap_or(h);
                    self.drag_from = main.contains(o).then(|| snap(self, o));
                }
                if resp.drag_stopped() {
                    if let Some(a) = self.drag_from.take() {
                        if self.tool == Tool::Measure {
                            // a measurement is a look, not a drawing: it goes when the mouse is released
                        } else {
                            let dr = self.new_drawing(sym, self.tool, a, pt);
                            self.drawings.push(dr);
                            self.sel_draw = Some(self.drawings.len() - 1);
                            self.tool = Tool::Cursor;
                        }
                    }
                }
            }
        }

        let p = ui.painter_at(full);
        p.rect_filled(full, 0.0, pl.bg);

        // ---------------- depth heatmap: where orders rested in the book over time (behind everything)
        if let Some(a) = self.actives.iter().find(|a| a.id == "heatmap" && a.visible) {
            let tick = self.fut_live.get(&self.md.fut_symbol).map(|l| l.tick).filter(|t| *t > 0.0).unwrap_or(inst.fut_tick);
            if let Some(hist) = self.book_hist.get(&self.md.fut_symbol).filter(|h| !h.is_empty() && tick > 0.0 && last > first) {
                let hp = ui.painter_at(main);
                let basis = self.basis.iter().rev().find(|b| b.is_finite()).cloned().unwrap_or(0.0);
                let per_side = a.params.first().cloned().unwrap_or(60.0).clamp(5.0, 400.0) as i64;
                let min_size = a.params.get(1).cloned().unwrap_or(0.0) as f32;
                let (t0, t1) = (bars[first].t - step_secs, bars[last - 1].t + step_secs);
                let vis: Vec<&crate::app::BookSnap> = hist[hist.partition_point(|s| s.t < t0)..hist.partition_point(|s| s.t <= t1)].iter().collect();
                // no more columns than the screen can show
                let stride = ((vis.len() as f32 / (main.width() / 2.0).max(1.0)).ceil() as usize).max(1);
                let mut sizes: Vec<f32> = vis.iter().step_by(stride).flat_map(|s| s.levels.iter().filter(|l| (l.0 - s.mid).abs() <= per_side).map(|l| l.1)).collect();
                sizes.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
                // the brightest colour is the 98th percentile, so one huge order does not dim the rest
                let top = sizes.get(sizes.len() * 98 / 100).cloned().unwrap_or(1.0).max(1.0);
                // a look lasts until the next one; across a pause (the terminal was closed) it does not
                let own = 5;
                for (j, s) in vis.iter().enumerate().step_by(stride) {
                    let span = vis.get(j + stride).map(|n| n.t - s.t).unwrap_or(own).clamp(1, (own * 3).max(step_secs) * stride as i64);
                    let x0 = geo.x(self.idx_of(s.t as f64)) - self.bar_w / 2.0;
                    let x1 = (geo.x(self.idx_of((s.t + span) as f64)) - self.bar_w / 2.0).max(x0 + 1.0);
                    if x1 < main.left() || x0 > main.right() {
                        continue;
                    }
                    for (k, size) in s.levels.iter() {
                        if (k - s.mid).abs() > per_side || *size < min_size {
                            continue;
                        }
                        let ya = geo.y(self.md.map.conv(*k as f64 * tick) - basis);
                        let yb = geo.y(self.md.map.conv((*k + 1) as f64 * tick) - basis);
                        let (y0, y1) = (ya.min(yb), ya.max(yb).max(ya.min(yb) + 1.0));
                        if y1 < main.top() || y0 > main.bottom() {
                            continue;
                        }
                        let v = (size / top).min(1.0).sqrt();
                        let col = if v < 0.7 { theme::mix(pl.bg, pl.accent, v * 0.6) } else { theme::mix(theme::mix(pl.bg, pl.accent, 0.42), pl.gold, (v - 0.7) / 0.3) };
                        hp.rect_filled(Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), 0.0, col);
                    }
                }
            }
        }

        // ---------------- grid & axes
        for t in nice_ticks(geo.lo, geo.hi, (main.height() / 56.0) as usize) {
            let y = geo.y(t);
            p.line_segment([pos2(main.left(), y), pos2(main.right(), y)], Stroke::new(1.0, pl.grid));
            // no number where it would be cut by the top edge, sit under a split window's corner
            // buttons, or stick out from behind the last-price tag
            let top_room = if self.panes.len() > 1 { 26.0 } else { 8.0 };
            let at_last = bars.last().map(|b| geo.y(b.c)).map(|ly| y > ly - 15.0 && y < ly + 30.0).unwrap_or(false);
            if y < main.top() + top_room || at_last {
                continue;
            }
            p.text(pos2(full.right() - 8.0, y), Align2::RIGHT_CENTER, fmt::price(t, inst.digits), theme::mono(11.0), pl.muted);
        }
        let label_every = ((96.0 / self.bar_w).ceil() as usize).max(1);
        let time_y = full.bottom() - time_h / 2.0;
        let mut placed: Vec<f32> = Vec::new();
        if step_secs < 86400 {
            for i in first.max(1)..last {
                // date separators stand where the trading day starts (22:00 UTC, the New York
                // close) — the same moment the daily profiles, VWAP and CVD start again — and
                // carry that trading day's date, as a broker's own platform does
                ind::set_weekend_days(self.inst().class == crate::data::Class::Crypto);
                let day = ind::day_of(bars[i].t);
                if day != ind::day_of(bars[i - 1].t) {
                    let x = geo.x(i as f64) - self.bar_w / 2.0;
                    // a label at the very edge would run under the AUTO / MANUAL corner
                    if x <= main.right() - 24.0 && x >= main.left() + 18.0 && placed.last().map(|l| x - l > 46.0).unwrap_or(true) {
                        placed.push(x);
                        p.line_segment([pos2(x, main.top()), pos2(x, full.bottom() - time_h)], Stroke::new(1.0, pl.line));
                        p.text(pos2(x, time_y), Align2::CENTER_CENTER, fmt::date(day * 86400, "%d %b"), theme::mono(11.0), pl.text);
                    }
                }
            }
        }
        for i in first..last {
            if i % label_every != 0 {
                continue;
            }
            let x = geo.x(i as f64);
            if x > main.right() - 22.0 || x < main.left() + 18.0 || placed.iter().any(|l| (x - l).abs() < 64.0) {
                continue;
            }
            p.line_segment([pos2(x, main.top()), pos2(x, main.bottom())], Stroke::new(1.0, pl.grid));
            let txt = if step_secs >= 86400 { fmt::date(bars[i].t, "%d %b '%y") } else { fmt::dt(bars[i].t, "%H:%M") };
            p.text(pos2(x, time_y), Align2::CENTER_CENTER, txt, theme::mono(11.0), pl.muted);
        }
        p.line_segment([pos2(main.right(), full.top()), pos2(main.right(), full.bottom())], Stroke::new(1.0, pl.line));
        p.line_segment([pos2(full.left(), full.bottom() - time_h), pos2(full.right(), full.bottom() - time_h)], Stroke::new(1.0, pl.line));

        // ---------------- watermark (brand book: single-colour logo, bottom right)
        {
            let h = 18.0;
            let w = icons::logo_width(&p, h, true);
            icons::logo_mono(&p, pos2(main.right() - w - 14.0, main.bottom() - 18.0), h, theme::mix(pl.bg, pl.text, 0.22));
        }

        let mainp = ui.painter_at(main);
        // ---------------- under the candles: fills, profiles
        for a in self.actives.iter().filter(|a| a.visible && ind::def(a.id).pane == Pane::Overlay) {
            for (ia, ib, col) in a.out.fills.iter() {
                let (Some(la), Some(lb)) = (a.out.lines.get(*ia), a.out.lines.get(*ib)) else { continue };
                let mut mesh = egui::Mesh::default();
                if la.style == Style::Step && lb.style == Style::Step {
                    for i in first..last.min(la.values.len()).min(lb.values.len()) {
                        let (va, vb) = (la.values[i], lb.values[i]);
                        if va.is_nan() || vb.is_nan() {
                            continue;
                        }
                        let x = geo.x(i as f64);
                        mesh.add_colored_rect(Rect::from_min_max(pos2(x - geo.bw / 2.0, geo.y(va.max(vb))), pos2(x + geo.bw / 2.0, geo.y(va.min(vb)))), *col);
                    }
                } else {
                    for i in first.max(1)..last.min(la.values.len()).min(lb.values.len()) {
                        let (a0, a1, b0, b1) = (la.values[i - 1], la.values[i], lb.values[i - 1], lb.values[i]);
                        if a0.is_nan() || a1.is_nan() || b0.is_nan() || b1.is_nan() {
                            continue;
                        }
                        let (x0, x1) = (geo.x(i as f64 - 1.0), geo.x(i as f64));
                        let base = mesh.vertices.len() as u32;
                        for pt in [pos2(x0, geo.y(a0)), pos2(x1, geo.y(a1)), pos2(x1, geo.y(b1)), pos2(x0, geo.y(b0))] {
                            mesh.colored_vertex(pt, *col);
                        }
                        mesh.add_triangle(base, base + 1, base + 2);
                        mesh.add_triangle(base, base + 2, base + 3);
                    }
                }
                mainp.add(Shape::mesh(mesh));
            }
            // whole-range profile at the right edge
            if let Some(prof) = &a.out.profile {
                let maxv = prof.rows.iter().map(|r| r.2).fold(1e-9, f64::max);
                let width = (main.width() * prof.width_pct.max(3.0) / 100.0).min(main.width() * 0.6);
                // delta mode scales by the largest net amount, the others by the largest total
                let maxv = if prof.mode == 2 { prof.rows.iter().map(|r| (2.0 * r.3 - r.2).abs()).fold(1e-9, f64::max) } else { maxv };
                for (plo, phi, v, buy) in prof.rows.iter() {
                    let (y0, y1) = (geo.y(*phi), geo.y(*plo));
                    if y1 < main.top() || y0 > main.bottom() {
                        continue;
                    }
                    let w = (*v / maxv) as f32 * width;
                    let wb = (*buy / maxv) as f32 * width;
                    let in_va = *plo >= prof.val - 1e-9 && *phi <= prof.vah + 1e-9;
                    let k = if in_va { 0.42 } else { 0.2 };
                    let gap = if y1 - y0 > 3.0 { 0.5 } else { 0.0 };
                    match prof.mode {
                        1 => {
                            mainp.rect_filled(Rect::from_min_max(pos2(main.right() - w, y0 + gap), pos2(main.right(), y1 - gap)), 0.0, theme::mix(pl.bg, pl.text, k * 0.7));
                        }
                        2 => {
                            let net = 2.0 * buy - v;
                            let wd = (net.abs() / maxv) as f32 * width;
                            mainp.rect_filled(Rect::from_min_max(pos2(main.right() - wd, y0 + gap), pos2(main.right(), y1 - gap)), 0.0, theme::mix(pl.bg, if net >= 0.0 { pl.buy } else { pl.sell }, k));
                        }
                        _ => {
                            mainp.rect_filled(Rect::from_min_max(pos2(main.right() - w, y0 + gap), pos2(main.right() - w + wb, y1 - gap)), 0.0, theme::mix(pl.bg, pl.buy, k));
                            mainp.rect_filled(Rect::from_min_max(pos2(main.right() - w + wb, y0 + gap), pos2(main.right(), y1 - gap)), 0.0, theme::mix(pl.bg, pl.sell, k));
                        }
                    }
                }
            }
            // per-session profiles at the left edge of each session
            for dp in a.out.day_profiles.iter() {
                if dp.to_idx < first || dp.from_idx >= last {
                    continue;
                }
                let x0 = geo.x(dp.from_idx as f64) - self.bar_w / 2.0;
                let span = (dp.to_idx - dp.from_idx + 1) as f32 * self.bar_w;
                let width = (span * dp.width_pct.max(5.0) / 100.0).min(if dp.tpo { 220.0 } else { 320.0 });
                if width < 6.0 {
                    continue;
                }
                let maxv = if dp.mode == 2 && !dp.tpo {
                    (0..dp.total.len()).map(|k| (2.0 * dp.buy.get(k).cloned().unwrap_or(0.0) - dp.total[k]).abs()).fold(1e-9f32, f32::max)
                } else {
                    dp.total.iter().cloned().fold(1e-9f32, f32::max)
                };
                let row_px = (geo.y(dp.lo) - geo.y(dp.lo + dp.step)).abs();
                let gap = if row_px > 3.0 { 0.5 } else { 0.0 };
                for k in 0..dp.total.len() {
                    if dp.total[k] <= 0.0 {
                        continue;
                    }
                    let (y0, y1) = (geo.y(dp.lo + dp.step * (k + 1) as f64), geo.y(dp.lo + dp.step * k as f64));
                    if y1 < main.top() || y0 > main.bottom() {
                        continue;
                    }
                    let w = dp.total[k] / maxv * width;
                    let in_va = k >= dp.va_lo && k <= dp.va_hi;
                    if dp.tpo {
                        mainp.rect_filled(Rect::from_min_max(pos2(x0, y0 + gap), pos2(x0 + w, y1 - gap)), 0.0, theme::mix(pl.bg, a.color, if in_va { 0.45 } else { 0.2 }));
                    } else if dp.mode == 1 {
                        mainp.rect_filled(Rect::from_min_max(pos2(x0, y0 + gap), pos2(x0 + w, y1 - gap)), 0.0, theme::mix(pl.bg, pl.text, if in_va { 0.24 } else { 0.11 }));
                    } else if dp.mode == 2 {
                        let net = 2.0 * dp.buy.get(k).cloned().unwrap_or(0.0) - dp.total[k];
                        let wd = net.abs() / maxv * width;
                        mainp.rect_filled(Rect::from_min_max(pos2(x0, y0 + gap), pos2(x0 + wd, y1 - gap)), 0.0, theme::mix(pl.bg, if net >= 0.0 { pl.buy } else { pl.sell }, if in_va { 0.36 } else { 0.18 }));
                    } else {
                        let wb = dp.buy.get(k).cloned().unwrap_or(0.0) / maxv * width;
                        let s = if in_va { 0.30 } else { 0.14 };
                        mainp.rect_filled(Rect::from_min_max(pos2(x0, y0 + gap), pos2(x0 + wb, y1 - gap)), 0.0, theme::mix(pl.bg, pl.buy, s));
                        mainp.rect_filled(Rect::from_min_max(pos2(x0 + wb, y0 + gap), pos2(x0 + w, y1 - gap)), 0.0, theme::mix(pl.bg, pl.sell, s));
                    }
                }
                // point of control across the session
                let y = geo.y(dp.lo + dp.step * (dp.poc as f64 + 0.5));
                mainp.line_segment([pos2(x0, y), pos2(x0 + span, y)], Stroke::new(1.5, pl.gold));
                if span > 120.0 {
                    mainp.text(pos2(x0 + 3.0, y - 7.0), Align2::LEFT_CENTER, if dp.tpo { "TPO POC" } else { "POC" }, theme::mono(9.5), pl.gold);
                }
            }
        }

        // ---------------- trading sessions: a box over the range of each one
        if self.opts.sessions && !self.opts.sess_hidden && step_secs <= 3600 {
            for k in (0..4).filter(|k| self.sess_on[*k]) {
                let col = ind::ser(k + 1);
                let mut i = first;
                while i < last {
                    let Some(day) = crate::sessions::session_day(k, bars[i].t) else {
                        i += 1;
                        continue;
                    };
                    let mut from = i;
                    while from > 0 && crate::sessions::session_day(k, bars[from - 1].t) == Some(day) {
                        from -= 1;
                    }
                    i = from;
                    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
                    while i < n && crate::sessions::session_day(k, bars[i].t) == Some(day) {
                        lo = lo.min(bars[i].l);
                        hi = hi.max(bars[i].h);
                        i += 1;
                    }
                    let r = Rect::from_min_max(pos2(geo.x(from as f64) - self.bar_w / 2.0, geo.y(hi)), pos2(geo.x((i - 1) as f64) + self.bar_w / 2.0, geo.y(lo)));
                    mainp.rect_filled(r, 0.0, theme::alpha(col, 16));
                    mainp.rect_stroke(r, 0.0, Stroke::new(1.0, theme::alpha(col, 110)));
                    if r.width() > 56.0 {
                        // the names of overlapping sessions go to different corners
                        let (at, align) = if k % 2 == 0 { (pos2(r.left() + 3.0, r.top() - 7.0), Align2::LEFT_CENTER) } else { (pos2(r.right() - 3.0, r.bottom() + 7.0), Align2::RIGHT_CENTER) };
                        mainp.text(at, align, crate::sessions::NAMES[k], theme::mono(9.5), col);
                    }
                }
            }
        }

        // ---------------- candles / footprint
        let body_w = (self.bar_w * 0.72).max(1.0);
        match self.chart_type {
            ChartType::Line => {
                let pts: Vec<Pos2> = (first..last).map(|i| pos2(geo.x(i as f64), geo.y(bars[i].c))).collect();
                mainp.add(Shape::line(pts, Stroke::new(1.8, pl.accent)));
            }
            ChartType::Footprint => self.draw_footprint(&mainp, &geo, &bars, first, last),
            _ => {
                for i in first..last {
                    let b = &bars[i];
                    let x = geo.x(i as f64);
                    let col = if b.c >= b.o { pl.buy } else { pl.sell };
                    if self.chart_type == ChartType::Bars {
                        mainp.line_segment([pos2(x, geo.y(b.h)), pos2(x, geo.y(b.l))], Stroke::new(1.3, col));
                        mainp.line_segment([pos2(x - body_w / 2.0, geo.y(b.o)), pos2(x, geo.y(b.o))], Stroke::new(1.3, col));
                        mainp.line_segment([pos2(x, geo.y(b.c)), pos2(x + body_w / 2.0, geo.y(b.c))], Stroke::new(1.3, col));
                        continue;
                    }
                    mainp.line_segment([pos2(x, geo.y(b.h)), pos2(x, geo.y(b.l))], Stroke::new(1.0, col));
                    let (y0, y1) = (geo.y(b.o.max(b.c)), geo.y(b.o.min(b.c)));
                    mainp.rect_filled(Rect::from_min_max(pos2(x - body_w / 2.0, y0), pos2(x + body_w / 2.0, y1.max(y0 + 1.0))), if body_w > 6.0 { 1.0 } else { 0.0 }, col);
                }
            }
        }

        // ---------------- overlay lines, levels, markers, bubbles
        let mut legend_rows: Vec<(String, Color32, String, usize)> = Vec::new();
        let mut label_rects: Vec<Rect> = Vec::new();
        {
            // room the level names leave free: the plates of the person's own trades and orders
            // (drawn later, over everything) and the closed-market badge
            let mut keep = |price: f64| {
                let y = geo.y(price);
                if y.is_finite() {
                    label_rects.push(Rect::from_min_max(pos2(main.right() - 340.0, y - 23.0), pos2(main.right(), y + 3.0)));
                }
            };
            for (_, x) in self.chart_positions(inst.cfd) {
                for v in [Some(x.entry), x.sl, x.tp].into_iter().flatten() {
                    keep(v);
                }
            }
            for (_, x) in self.chart_orders(inst.cfd) {
                for v in [Some(x.price), x.sl, x.tp].into_iter().flatten() {
                    keep(v);
                }
            }
            if self.replay.is_none() && crate::data::closed_note(self.inst(), chrono::Utc::now().timestamp()).is_some() {
                let w = if main.width() > 620.0 { 350.0 } else { 130.0 };
                label_rects.push(Rect::from_min_max(pos2(main.right() - w, main.top() + 26.0), pos2(main.right(), main.top() + 54.0)));
            }
        }
        for (k, a) in self.actives.iter().enumerate() {
            let d = ind::def(a.id);
            // the list at the top left names every indicator of the chart, the ones in the lower
            // panes too: it is the one place where all of them can be hidden, set up and removed
            // numbers only: switches and list choices would read as meaningless 0 / 1
            let params = d.params.iter().zip(a.params.iter()).filter(|(dp, _)| ind::choices(d.id, dp.0).is_none()).take(3).map(|(_, v)| short_num(*v)).collect::<Vec<_>>().join(" ");
            legend_rows.push((format!("{} {}", d.name, params).trim().to_string(), legend_colour(a), a.out.note.clone().unwrap_or_default(), k));
            if d.pane != Pane::Overlay {
                continue;
            }
            if !a.visible {
                continue;
            }
            for l in a.out.lines.iter() {
                draw_series(&mainp, &geo, l, first, last);
            }
            // The original's look for its levels and marks (MECHANICS.md, "Original look of levels
            // and marks"). Its lines thin out as more bars come on screen: full width at 5 bars,
            // 0.3 of it from 250 on (names: 1.0 down to 0.8).
            let classic = matches!(a.id, "srlevels" | "vollevels" | "dayext" | "reaction" | "ivl");
            let end_text = matches!(a.id, "srlevels" | "vollevels");
            let ramp = ((last.saturating_sub(first) as f32 - 5.0) / 245.0).clamp(0.0, 1.0);
            let (zoom, text_zoom) = (1.0 - 0.7 * ramp, 1.0 - 0.2 * ramp);
            let last_x = geo.x(bars.len().saturating_sub(1) as f64) + self.bar_w / 2.0;
            for lv in a.out.levels.iter() {
                let x0 = lv.from_idx.map(|i| geo.x(i as f64) - self.bar_w / 2.0).unwrap_or(main.left()).max(main.left());
                // (a level with plain-text name ends at the last candle, the name follows it)
                let open_end = if end_text { last_x } else { main.right() };
                let x1 = lv.to_idx.map(|i| geo.x(i as f64) + self.bar_w / 2.0).unwrap_or(open_end).min(main.right());
                let y = geo.y(lv.price);
                let seen = |y: f32| y >= main.top() && y <= main.bottom();
                if x1 <= x0 || (lv.steps.len() < 2 && !seen(y)) {
                    continue;
                }
                // the width on screen: zoomed, not under the kind's floor, and a line that comes
                // out thinner than a pixel is drawn one pixel wide and fainter instead
                let st = if classic {
                    let floor = match a.id {
                        "srlevels" => 2.0,
                        "dayext" => 0.5,
                        _ => 0.0,
                    };
                    let w = (lv.width * zoom).max(floor);
                    if w < 1.0 { Stroke::new(1.0, lv.color.gamma_multiply(w.clamp(0.5, 1.0))) } else { Stroke::new(w, lv.color) }
                } else {
                    Stroke::new(lv.width, lv.color)
                };
                if lv.steps.len() > 1 {
                    // a level that steps from day to day: each day's stretch at its own price,
                    // as the original draws a level (the name stays with the newest stretch)
                    let start = |i: usize| (geo.x(i as f64) - self.bar_w / 2.0).clamp(x0, x1);
                    for (j, (i, price)) in lv.steps.iter().enumerate() {
                        let xa = if j == 0 { x0 } else { start(*i) };
                        let xb = lv.steps.get(j + 1).map(|n| start(n.0)).unwrap_or(x1);
                        let ys = geo.y(*price);
                        if xb > xa && seen(ys) {
                            mainp.line_segment([pos2(xa, ys), pos2(xb, ys)], st);
                        }
                    }
                    if !seen(y) {
                        continue;
                    }
                }
                if lv.band_min > 0.0 {
                    // A band (a level reaction), drawn as the original's level painter draws its
                    // "touch area": a filled rectangle centred on the level, whose thickness
                    // shrinks as the chart is zoomed out but never under the band's floor, and the
                    // number over it, 2 px clear, at the middle of the stretch.
                    let half = (lv.width * zoom).max(lv.band_min) / 2.0;
                    mainp.rect_filled(Rect::from_min_max(pos2(x0, y - half), pos2(x1, y + half)), 0.0, lv.color);
                    if !lv.label.is_empty() && x1 - x0 > 14.0 {
                        mainp.text(pos2((x0 + x1) / 2.0, y - half - 2.0), Align2::CENTER_BOTTOM, &lv.label, theme::mono(9.5), crate::indicators::without_alpha(lv.color));
                    }
                    continue;
                }
                if lv.steps.len() > 1 {
                    // (drawn above, stretch by stretch)
                } else if lv.dashed && classic {
                    // the original's dashes: 16 on, 16 off, shortened so that a line holds eight
                    let period = 32f32.min((x1 - x0) / 8.0).max(2.0);
                    dashed(&mainp, pos2(x0, y), pos2(x1, y), st, period / 2.0, period / 2.0);
                } else if lv.dashed {
                    dashed(&mainp, pos2(x0, y), pos2(x1, y), st, 6.0, 4.0);
                } else {
                    mainp.line_segment([pos2(x0, y), pos2(x1, y)], st);
                }
                if end_text {
                    // The name as the original writes it: plain text after the end of a level that
                    // reaches the last candle, in the text colour, left out when it would cover
                    // another one. When that end is beyond the right edge, a square tag at the
                    // edge instead. A level that has ended carries no name.
                    if lv.to_idx.is_none() && !lv.label.is_empty() {
                        let g = mainp.layout_no_wrap(lv.label.clone(), theme::mono(crate::indicators::LEVEL_TEXT * text_zoom), pl.text);
                        let gap = crate::indicators::LEVEL_TEXT_GAP;
                        let (r, tag) = if last_x + gap + g.size().x <= main.right() {
                            (Rect::from_min_size(pos2(last_x + gap, y - g.size().y / 2.0), g.size()), false)
                        } else {
                            let side = g.size().x.max(g.size().y) + 6.0;
                            (Rect::from_min_size(pos2(main.right() - side - 1.0, y - side / 2.0), vec2(side, side)), true)
                        };
                        if !label_rects.iter().any(|o: &Rect| o.intersects(r)) {
                            label_rects.push(r);
                            if tag {
                                mainp.rect_filled(r, 0.0, pl.bg);
                                mainp.rect_stroke(r, 0.0, Stroke::new(1.0, pl.text));
                            }
                            mainp.galley(r.center() - g.size() / 2.0, g, pl.text);
                        }
                    }
                    continue;
                }
                if lv.to_idx.is_some() && x1 - x0 > 70.0 && !lv.label.is_empty() {
                    // a level that covers one stretch of bars carries its name at the right end
                    mainp.text(pos2(x1 - 4.0, y - 7.0), Align2::RIGHT_CENTER, &lv.label, theme::mono(9.5), lv.color);
                }
                // (a level without a name runs to the edge with no tag)
                if lv.to_idx.is_none() && !lv.label.is_empty() {
                    let g = mainp.layout_no_wrap(lv.label.clone(), theme::mono(10.0), pl.bg);
                    let mut r = Rect::from_min_size(pos2(x1 - g.size().x - 12.0, y - g.size().y - 4.0), g.size() + vec2(8.0, 3.0));
                    let mut tries = 0;
                    while label_rects.iter().any(|o: &Rect| o.intersects(r)) && r.left() > main.left() + 60.0 && tries < 12 {
                        r = r.translate(vec2(-(r.width() + 6.0), 0.0));
                        tries += 1;
                    }
                    label_rects.push(r);
                    mainp.rect_filled(r, 3.0, lv.color);
                    // dark text on the light brand colours, light text on the dark ones
                    let lum = 0.299 * lv.color.r() as f32 + 0.587 * lv.color.g() as f32 + 0.114 * lv.color.b() as f32;
                    mainp.galley(r.min + vec2(4.0, 1.5), g, if lum > 140.0 { Color32::from_rgb(0x0A, 0x0E, 0x13) } else { Color32::WHITE });
                }
            }
            for s in a.out.strips.iter() {
                // (the original's global extreme: 2% under the top of the pane or 2% over its foot)
                let y = main.top() + main.height() * if s.top { 0.02 } else { 0.98 };
                let (xa, xb) = (geo.x(s.from_idx as f64).max(main.left()), geo.x(s.to_idx as f64).min(main.right()));
                if xb > xa {
                    mainp.line_segment([pos2(xa, y), pos2(xb, y)], Stroke::new(1.6, s.color));
                }
            }
            // the height of a pin's triangle, from the number of bars on screen
            let pin_h = (pin_size(last.saturating_sub(first) as f32) * ind::PIN_SCALE).max(ind::PIN_MIN).round().max(2.0);
            for m in a.out.markers.iter() {
                if m.idx < first || m.idx >= last {
                    continue;
                }
                let x = geo.x(m.idx as f64);
                let y = geo.y(m.price);
                match m.kind {
                    ind::Mark::Pin => {
                        // the base on the mark's price, the point away from the candle
                        let (half, base) = ((pin_h / 2.0).round(), y.round());
                        let tip = if m.above { base - pin_h } else { base + pin_h };
                        mainp.add(Shape::convex_polygon(vec![pos2(x.round(), tip), pos2(x.round() - half, base), pos2(x.round() + half, base)], m.color, Stroke::NONE));
                    }
                    ind::Mark::Battery => battery(&mainp, x, main, geo.x(1.0) - geo.x(0.0), m.color, pl.bg),
                    ind::Mark::Tag => {
                        let s = (self.bar_w * 0.45).clamp(3.0, 6.0);
                        let tri = if m.above { vec![pos2(x - s, y - 5.0 - s * 1.4), pos2(x + s, y - 5.0 - s * 1.4), pos2(x, y - 5.0)] } else { vec![pos2(x - s, y + 5.0 + s * 1.4), pos2(x, y + 5.0), pos2(x + s, y + 5.0 + s * 1.4)] };
                        mainp.add(Shape::convex_polygon(tri, m.color, Stroke::NONE));
                        if self.bar_w >= 7.0 {
                            let ty = if m.above { y - 9.0 - s * 2.4 } else { y + 9.0 + s * 2.4 };
                            mainp.text(pos2(x, ty), Align2::CENTER_CENTER, &m.text, theme::mono(9.0), m.color);
                        }
                    }
                }
            }
            for bb in a.out.bubbles.iter() {
                if bb.idx < first || bb.idx >= last {
                    continue;
                }
                let r = (3.0 + 4.0 * (bb.size as f32).sqrt()).min(self.bar_w * 2.5 + 4.0).min(34.0);
                let col = if bb.buy { pl.buy } else { pl.sell };
                mainp.circle(pos2(geo.x(bb.idx as f64), geo.y(bb.price)), r, theme::alpha(col, 70), Stroke::new(1.0, col));
            }
        }

        // ---------------- depth of market: resting orders of the future at the right edge
        if let Some(a) = self.actives.iter().find(|a| a.id == "dom" && a.visible) {
            if let Some(l) = self.fut_live.get(&self.md.fut_symbol).filter(|l| l.tick > 0.0) {
                let basis = self.basis.iter().rev().find(|b| b.is_finite()).cloned().unwrap_or(0.0);
                let levels = a.params.first().cloned().unwrap_or(60.0).clamp(5.0, 500.0) as usize;
                let max_w = main.width() * (a.params.get(1).cloned().unwrap_or(14.0).clamp(3.0, 40.0) as f32) / 100.0;
                // levels closer than three pixels share one row, so a zoomed-out chart stays readable
                let mut rows: std::collections::BTreeMap<i32, (f64, f64)> = Default::default();
                let cumulative = a.params.get(4).cloned().unwrap_or(0.0) >= 0.5;
                let (show_sizes, min_size) = (a.params.get(2).cloned().unwrap_or(1.0) >= 0.5, a.params.get(3).cloned().unwrap_or(0.0));
                let mut add = |k: i64, size: f64, bid: bool| {
                    if size < min_size && !cumulative {
                        return;
                    }
                    let y = geo.y(self.md.map.conv(k as f64 * l.tick) - basis);
                    if y < main.top() || y > main.bottom() {
                        return;
                    }
                    let e = rows.entry((y / 3.0).round() as i32).or_insert((0.0, 0.0));
                    // a bid for an inverted future (6J, 6C, 6S) is an offer in CFD terms
                    let slot = if bid != self.md.map.inverse { &mut e.0 } else { &mut e.1 };
                    // running totals of rows sharing a pixel row must not be added up again
                    *slot = if cumulative { slot.max(size) } else { *slot + size };
                };
                // cumulative mode: each level shows everything resting between it and the best price
                let mut run = 0.0;
                for (k, sz) in l.bids.iter().rev().take(levels) {
                    run += *sz;
                    add(*k, if cumulative { run } else { *sz }, true);
                }
                run = 0.0;
                for (k, sz) in l.asks.iter().take(levels) {
                    run += *sz;
                    add(*k, if cumulative { run } else { *sz }, false);
                }
                let max = rows.values().map(|v| v.0.max(v.1)).fold(1e-9f64, f64::max);
                let mut labelled: Vec<f32> = Vec::new();
                let mut by_size: Vec<(&i32, &(f64, f64))> = rows.iter().collect();
                for (row, (bid, ask)) in rows.iter() {
                    let y = *row as f32 * 3.0;
                    for (size, col) in [(*bid, pl.buy), (*ask, pl.sell)] {
                        if size <= 0.0 {
                            continue;
                        }
                        let w = ((size / max).sqrt() as f32 * max_w).max(2.0);
                        mainp.rect_filled(Rect::from_min_max(pos2(main.right() - w, y - 1.0), pos2(main.right(), y + 1.0)), 0.0, theme::mix(pl.bg, col, 0.75));
                    }
                }
                // sizes of the largest levels, biggest first, skipping ones that would overlap
                by_size.sort_by(|x, y| (y.1 .0.max(y.1 .1)).total_cmp(&(x.1 .0.max(x.1 .1))));
                for (row, (bid, ask)) in by_size.into_iter().take(if show_sizes { 12 } else { 0 }) {
                    let y = *row as f32 * 3.0;
                    let size = bid.max(*ask);
                    if size < max * 0.25 || labelled.iter().any(|o| (o - y).abs() < 11.0) {
                        continue;
                    }
                    labelled.push(y);
                    let w = ((size / max).sqrt() as f32 * max_w).max(2.0);
                    mainp.text(pos2(main.right() - w - 4.0, y), Align2::RIGHT_CENTER, short_num(size), theme::mono(9.5), if bid >= ask { pl.buy } else { pl.sell });
                }
            }
        }

        // ---------------- positions and waiting orders of this symbol (paper, or the broker's): movable on the chart
        {
            use crate::trade::{is_stop_order, order_label, pnl_usd, LevelUnit};
            let (bid, ask) = self.bid_ask();
            let d = inst.digits;
            let can_edit = self.tool == Tool::Cursor && !self.exness.order_busy && self.trade_ask.is_none();
            // a level with its tag at the right edge (`dash`: None is a solid line); gives back the tag's rectangle
            let level = |price: f64, c: Color32, label: String, dash: Option<(f32, f32)>| -> Option<Rect> {
                let y = geo.y(price);
                if y < main.top() + 2.0 || y > main.bottom() - 2.0 {
                    return None;
                }
                match dash {
                    Some((on, off)) => dashed(&mainp, pos2(main.left(), y), pos2(main.right(), y), Stroke::new(1.0, c), on, off),
                    None => {
                        mainp.line_segment([pos2(main.left(), y), pos2(main.right(), y)], Stroke::new(1.0, c));
                    }
                }
                let g = mainp.layout_no_wrap(label, theme::mono(10.0), c);
                let r = Rect::from_min_size(pos2(main.right() - g.size().x - 40.0, y - g.size().y - 7.0), g.size() + vec2(10.0, 5.0));
                mainp.rect(r, 3.0, pl.bg, Stroke::new(1.0, c));
                mainp.galley(r.min + vec2(5.0, 2.5), g, c);
                Some(r)
            };
            // a small button to the left of a tag
            let chip = |ui: &Ui, tag: Rect, slot: usize, text: &str, c: Color32, id: egui::Id, sense: Sense, tip: &str| -> egui::Response {
                let r = Rect::from_min_size(pos2(tag.left() - (slot as f32 + 1.0) * 28.0, tag.top()), vec2(24.0, tag.height()));
                let resp = ui.interact(r, id, sense).on_hover_text(tip);
                if resp.hovered() && !sense.drag {
                    ON_BUTTON.with(|b| b.set(true));
                }
                mainp.rect(r, 3.0, if resp.hovered() { theme::mix(pl.bg, c, 0.28) } else { pl.bg }, Stroke::new(1.0, c));
                mainp.text(r.center(), Align2::CENTER_CENTER, text, theme::mono(9.5), c);
                resp
            };
            let mut done: Option<(TradeLine, Option<f64>)> = None;
            let mut close: Option<PosKey> = None;
            let mut cancel: Option<PosKey> = None;
            for (key, pos) in self.chart_positions(inst.cfd) {
                let buy = pos.side == Side::Buy;
                let col = if buy { pl.buy } else { pl.sell };
                let exit = if buy { bid } else { ask };
                let pnl = pnl_usd(&inst, pos.side, pos.lots, pos.entry, exit);
                let tag = level(pos.entry, col, format!("{} {:.2} @ {}   {}", pos.side.label(), pos.lots, fmt::price(pos.entry, d), fmt::signed(pnl, 2)), None);
                if let (Some(tag), true) = (tag, can_edit) {
                    if chip(ui, tag, 0, "×", pl.muted, cid(("pos-x", &key)), Sense::click(), "Close the position at market").clicked() {
                        close = Some(key.clone());
                    }
                    let mut slot = 1;
                    for (is_sl, has) in [(false, pos.tp.is_some()), (true, pos.sl.is_some())] {
                        if has {
                            continue;
                        }
                        let line = if is_sl { TradeLine::Sl(key.clone()) } else { TradeLine::Tp(key.clone()) };
                        let tip = if is_sl { "Stop: click to add, or drag to the price" } else { "Target: click to add, or drag to the price" };
                        let r = chip(ui, tag, slot, if is_sl { "SL" } else { "TP" }, if is_sl { pl.sell } else { pl.buy }, cid(("pos-add", &key, is_sl)), Sense::click_and_drag(), tip);
                        slot += 1;
                        if r.dragged() {
                            if let Some(h) = r.interact_pointer_pos() {
                                self.trade_drag = Some((line.clone(), geo.price(h.y.clamp(main.top(), main.bottom()))));
                            }
                        }
                        if r.drag_stopped() {
                            if let Some((l, px)) = self.trade_drag.take() {
                                done = Some((l, Some(px)));
                            }
                        } else if r.clicked() {
                            // a stop starts on the losing side of the price, a target on the winning side
                            let sign = pos.side.sign() * if is_sl { -1.0 } else { 1.0 };
                            let base = if sign > 0.0 { pos.entry.max(exit) } else { pos.entry.min(exit) };
                            done = Some((line, Some(base + sign * (self.y_hi - self.y_lo) * 0.10)));
                        }
                    }
                }
                for (is_sl, cur) in [(true, pos.sl), (false, pos.tp)] {
                    let line = if is_sl { TradeLine::Sl(key.clone()) } else { TradeLine::Tp(key.clone()) };
                    let moving = self.trade_drag.as_ref().filter(|x| x.0 == line).map(|x| x.1);
                    let Some(px) = moving.or(cur) else { continue };
                    let c = if is_sl { pl.sell } else { pl.buy };
                    if can_edit && cur.is_some() {
                        if let Some(released) = drag_level(ui, cid(("pos-line", &key, is_sl)), main, &geo, px, &line, &mut self.trade_drag) {
                            done = Some((line.clone(), Some(released)));
                        }
                    }
                    let at = pnl_usd(&inst, pos.side, pos.lots, pos.entry, px);
                    let tag = level(px, c, format!("{} {}   {}", if is_sl { "STOP" } else { "TARGET" }, fmt::price(px, d), fmt::signed(at, 2)), Some((5.0, 4.0)));
                    if let (Some(tag), true) = (tag, can_edit && cur.is_some() && moving.is_none()) {
                        if chip(ui, tag, 0, "×", pl.muted, cid(("pos-rm", &key, is_sl)), Sense::click(), if is_sl { "Remove the stop" } else { "Remove the target" }).clicked() {
                            done = Some((line, None));
                        }
                    }
                }
            }
            // waiting limit / stop orders: drag to move, × to cancel
            for (key, o) in self.chart_orders(inst.cfd) {
                let col = if o.side == Side::Buy { pl.buy } else { pl.sell };
                let line = TradeLine::Order(key.clone());
                let moving = self.trade_drag.as_ref().filter(|x| x.0 == line).map(|x| x.1);
                let px = moving.unwrap_or(o.price);
                if can_edit {
                    if let Some(released) = drag_level(ui, cid(("ord-line", &key)), main, &geo, px, &line, &mut self.trade_drag) {
                        done = Some((line.clone(), Some(released)));
                    }
                }
                let stop = if moving.is_some() { is_stop_order(o.side, px, bid, ask) } else { o.stop };
                let tag = level(px, col, format!("{} {:.2} @ {}", order_label(o.side, stop), o.lots, fmt::price(px, d)), Some((10.0, 3.0)));
                if let (Some(tag), true) = (tag, can_edit && moving.is_none()) {
                    if chip(ui, tag, 0, "×", pl.muted, cid(("ord-x", &key)), Sense::click(), "Cancel the order").clicked() {
                        cancel = Some(key.clone());
                    }
                }
                for (is_sl, v) in [(true, o.sl), (false, o.tp)] {
                    if let Some(v) = v {
                        level(v, theme::mix(pl.bg, if is_sl { pl.sell } else { pl.buy }, 0.65), format!("ORDER {} {}", if is_sl { "STOP" } else { "TARGET" }, fmt::price(v, d)), Some((3.0, 4.0)));
                    }
                }
            }
            // the price, stop and target typed into the ticket for the next order: shown, and movable too
            if self.dock == Some(Dock::Trade) && self.ticket.confirm.is_none() {
                let prices = self.ticket.unit == LevelUnit::Price;
                for (line, text, name, c, on) in [
                    (TradeLine::TicketPx, self.ticket.price.clone(), "PRICE", pl.text, true),
                    (TradeLine::TicketSl, self.ticket.sl.clone(), "STOP", pl.sell, prices),
                    (TradeLine::TicketTp, self.ticket.tp.clone(), "TARGET", pl.buy, prices),
                ] {
                    let moving = self.trade_drag.as_ref().filter(|x| x.0 == line).map(|x| x.1);
                    let Some(px) = moving.or(if on { parse_px(&text).ok().flatten() } else { None }) else { continue };
                    if self.tool == Tool::Cursor {
                        if let Some(released) = drag_level(ui, cid(("ticket-line", name)), main, &geo, px, &line, &mut self.trade_drag) {
                            done = Some((line.clone(), Some(released)));
                        }
                    }
                    level(px, theme::mix(pl.bg, c, 0.65), format!("NEW ORDER {} {}", name, fmt::price(px, d)), Some((5.0, 4.0)));
                }
            }
            // a drag that lost its mouse button is over
            if done.is_none() && self.trade_drag.is_some() && !ui.input(|i| i.pointer.primary_down()) {
                self.trade_drag = None;
            }
            if let Some(key) = close {
                self.trade_close(key);
            }
            if let Some(key) = cancel {
                self.trade_cancel(key);
            }
            if let Some((line, px)) = done {
                self.trade_level(line, px, bid, ask);
            }
            // price alerts of this symbol: a line with × to remove it
            let mut drop_alert = None;
            for (k, al) in self.alerts.iter().enumerate().filter(|(_, a)| a.sym == inst.cfd) {
                if let Some(tag) = level(al.price, pl.gold, format!("ALERT {}", fmt::price(al.price, d)), Some((2.0, 4.0))) {
                    if chip(ui, tag, 0, "×", pl.muted, cid(("alert-x", k)), Sense::click(), "Remove the alert").clicked() {
                        drop_alert = Some(k);
                    }
                }
            }
            if let Some(k) = drop_alert {
                self.alerts.remove(k);
            }
            // alerts that fired stay here until clicked away
            if !self.alert_fired.is_empty() {
                let g = mainp.layout_no_wrap(format!("{}   (click to dismiss)", self.alert_fired.join("   ·   ")), theme::mono(11.0), pl.bg);
                let r = Rect::from_min_size(pos2(main.center().x - g.size().x / 2.0 - 10.0, main.top() + 40.0), g.size() + vec2(20.0, 10.0));
                let resp = click_at(ui, r, cid("alert-fired"));
                mainp.rect_filled(r, 4.0, pl.gold);
                mainp.galley(r.min + vec2(10.0, 5.0), g, pl.bg);
                if resp.clicked() {
                    self.alert_fired.clear();
                }
            }
            // replay controls
            if let Some((pos, playing, speed, at, from, to)) = self.replay.as_ref().map(|r| (r.pos, r.playing, r.speed, r.full.cfd.get(r.pos.saturating_sub(1)).map(|b| b.t).unwrap_or(0), r.full.cfd.first().map(|b| b.t).unwrap_or(0), r.full.cfd.last().map(|b| b.t).unwrap_or(0))) {
                let _ = pos;
                let daily = self.tf.secs() >= 86_400;
                // a daily bar is a day: the clock setting never moves it
                let when = |t: i64, f: &str| if daily { chrono::DateTime::from_timestamp(t, 0).map(|d| d.format(f).to_string()).unwrap_or_default() } else { fmt::dt(t, f) };
                let stamp = if daily { "%d %b %Y" } else { "%d %b %H:%M" };
                let parts: Vec<(String, f32, u8)> = vec![
                    (format!("REPLAY · {}", when(at, stamp)), 176.0, 0),
                    ("<".into(), 28.0, 1),
                    (if playing { "PAUSE".into() } else { "PLAY".into() }, 58.0, 2),
                    (">".into(), 28.0, 3),
                    (format!("{}x", speed as i32), 44.0, 4),
                    ("GO TO".into(), 56.0, 6),
                    ("EXIT".into(), 48.0, 5),
                ];
                let total_w: f32 = parts.iter().map(|p| p.1 + 4.0).sum();
                let (mut x, y, mut act) = (main.center().x - total_w / 2.0, main.bottom() - 34.0, 0u8);
                for (text, w, id) in parts {
                    let r = Rect::from_min_size(pos2(x, y), vec2(w, 24.0));
                    x += w + 4.0;
                    if id == 0 {
                        mainp.rect(r, 3.0, pl.bg, Stroke::new(1.0, pl.gold));
                        mainp.text(r.center(), Align2::CENTER_CENTER, text, theme::mono(10.5), pl.gold);
                        continue;
                    }
                    let tip = ["", "One bar back", "Play / pause", "One bar forward", "Speed, bars per second: click for the next one", "Back to the live chart", "Go to a date and time of the loaded history"][id as usize];
                    let resp = click_at(ui, r, cid(("replay", id))).on_hover_text(tip);
                    let lit = id == 6 && self.replay_goto.is_some();
                    mainp.rect(r, 3.0, if resp.hovered() || lit { pl.raised } else { pl.bg }, Stroke::new(1.0, pl.line));
                    mainp.text(r.center(), Align2::CENTER_CENTER, text, theme::mono(10.5), pl.text);
                    if resp.clicked() {
                        act = id;
                    }
                }
                match act {
                    1 => self.replay_step(-1),
                    3 => self.replay_step(1),
                    2 | 4 => {
                        if let Some(r) = &mut self.replay {
                            if act == 2 {
                                r.playing = !r.playing;
                                r.last = std::time::Instant::now();
                            } else {
                                r.speed = match r.speed as i32 {
                                    1 => 2.0,
                                    2 => 5.0,
                                    5 => 10.0,
                                    10 => 20.0,
                                    20 => 60.0,
                                    _ => 1.0,
                                };
                            }
                        }
                    }
                    5 => self.replay_stop(),
                    6 => {
                        self.replay_goto = match self.replay_goto {
                            Some(_) => None,
                            None => Some(when(at, if daily { "%Y-%m-%d" } else { "%Y-%m-%d %H:%M" })),
                        };
                    }
                    _ => {}
                }
                // the date box: a moment typed on the chosen clock
                if let Some(mut text) = self.replay_goto.clone() {
                    let (mut go, mut shut) = (false, false);
                    egui::Area::new(cid("replay-goto")).order(egui::Order::Foreground).fixed_pos(pos2(main.center().x - 170.0, y - 92.0)).show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_width(340.0);
                            ui.label(egui::RichText::new(if daily { "Go to · year-month-day".to_string() } else { format!("Go to · year-month-day hour:minute, {}", fmt::tz_label()) }).size(11.5).color(pl.muted));
                            ui.horizontal(|ui| {
                                let edit = ui.add(egui::TextEdit::singleline(&mut text).hint_text("2026-11-13 14:30").font(theme::mono(12.5)).desired_width(170.0));
                                if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                    go = true;
                                }
                                if ui.button("Go").clicked() {
                                    go = true;
                                }
                                if ui.button("Close").clicked() {
                                    shut = true;
                                }
                            });
                            ui.label(egui::RichText::new(format!("Loaded: {} to {}. A smaller timeframe loads fewer days.", when(from, if daily { "%Y-%m-%d" } else { "%Y-%m-%d %H:%M" }), when(to, if daily { "%Y-%m-%d" } else { "%Y-%m-%d %H:%M" }))).size(11.0).color(pl.muted));
                        });
                    });
                    self.replay_goto = if shut { None } else { Some(text.clone()) };
                    if go {
                        let typed = text.trim();
                        let typed_moment = chrono::NaiveDateTime::parse_from_str(typed, "%Y-%m-%d %H:%M").ok().or_else(|| chrono::NaiveDate::parse_from_str(typed, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0)));
                        // on daily bars the whole typed day counts, wherever in it the bar is stamped
                        let typed_at = typed_moment.map(|w| w.and_utc().timestamp()).map(|w| if daily { w + 86_399 } else { w - fmt::tz_offset(w) });
                        match typed_at {
                            None => self.toast("Write the moment as 2026-11-13 14:30", true),
                            Some(t) if t < from || t - if daily { 86_399 } else { 0 } > to => self.toast("That moment is outside the loaded history", true),
                            Some(t) => {
                                self.replay_goto_time(t);
                                self.replay_goto = None;
                            }
                        }
                    }
                }
            }
            // closing a broker position asks here while order confirmations are on
            if let Some(a) = self.trade_ask.clone() {
                let y = geo.y(a.price).clamp(main.top() + 18.0, main.bottom() - 18.0);
                let g = mainp.layout_no_wrap(a.text.clone(), theme::mono(11.0), pl.text);
                let (bw, h) = (64.0, 26.0);
                let r = Rect::from_center_size(pos2(main.center().x, y), vec2(g.size().x + 28.0 + 2.0 * bw, h));
                mainp.rect(r, 6.0, pl.surface, Stroke::new(1.0, pl.gold));
                mainp.galley(pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0), g, pl.text);
                let mut answer = None;
                for (j, (text, c)) in [("Close", pl.gold), ("Keep", pl.muted)].into_iter().enumerate() {
                    let br = Rect::from_min_size(pos2(r.right() - (2 - j) as f32 * bw - 3.0, r.top() + 3.0), vec2(bw - 3.0, h - 6.0));
                    let resp = click_at(ui, br, cid(("trade-ask", j)));
                    mainp.rect(br, 4.0, if resp.hovered() { theme::mix(pl.surface, c, 0.30) } else { pl.bg }, Stroke::new(1.0, c));
                    mainp.text(br.center(), Align2::CENTER_CENTER, text, theme::mono(10.5), c);
                    if resp.clicked() {
                        answer = Some(j == 0);
                    }
                }
                match answer {
                    Some(true) => self.trade_confirm(),
                    Some(false) => self.trade_ask = None,
                    None => {}
                }
            }
            // "+" at the right edge, level with the pointer: puts the next order's price there
            if self.tool == Tool::Cursor && self.trade_drag.is_none() {
                if let Some(h) = hover.filter(|h| main.contains(*h)) {
                    self.plus_y = Some(h.y);
                }
                if let Some(y) = self.plus_y {
                    let br = Rect::from_center_size(pos2(main.right() - 12.0, y), vec2(18.0, 18.0));
                    let over = ui.input(|i| i.pointer.latest_pos()).map(|q| br.expand(3.0).contains(q)).unwrap_or(false);
                    if over || hover.map(|h| main.contains(h)).unwrap_or(false) {
                        let resp = click_at(ui, br, cid("order-plus")).on_hover_text("Order at this price: sets the price in the ticket, then press LONG or SHORT");
                        mainp.rect(br, 4.0, if resp.hovered() { pl.accent } else { pl.surface }, Stroke::new(1.0, if resp.hovered() { pl.accent } else { pl.line }));
                        mainp.text(br.center(), Align2::CENTER_CENTER, "+", theme::mono_bold(13.0), if resp.hovered() { pl.bg } else { pl.text });
                        if resp.clicked() {
                            self.trade_level(TradeLine::TicketPx, Some(geo.price(y)), bid, ask);
                            self.dock = Some(Dock::Trade);
                            self.fullscreen = false;
                        }
                    }
                }
            }
        }

        // ---------------- drawings
        if !self.hide_draw {
            let mut list: Vec<(Option<usize>, Drawing)> = self.drawings.iter().enumerate().filter(|(_, d)| d.sym == sym).map(|(k, d)| (Some(k), d.clone())).collect();
            if let (Some(a), Some(h)) = (self.drag_from, hover) {
                if self.tool != Tool::Cursor && resp.dragged() {
                    list.push((None, self.new_drawing(sym, self.tool, a, snap(self, h))));
                }
            }
            for (k, d) in list.iter() {
                let sel = k.is_some() && *k == self.sel_draw;
                let hot = sel || (k.is_some() && *k == self.hover_draw && !self.lock_draw);
                let col = d.color.unwrap_or(pl.accent);
                let st = Stroke::new(d.width + if hot { 0.8 } else { 0.0 }, col);
                let (pa, pb) = (to_px(self, d.a), to_px(self, d.b));
                // every line of the drawing goes through here so "dashed" applies to all of them
                let seg = |a: Pos2, b: Pos2, st: Stroke| {
                    if d.dashed {
                        dashed(&mainp, a, b, st, 7.0, 5.0);
                    } else {
                        mainp.line_segment([a, b], st);
                    }
                };
                // anchor points appear on the selected drawing and can be dragged
                let handle = |pt: Pos2| {
                    if sel {
                        mainp.circle(pt, 4.5, pl.bg, Stroke::new(1.5, col));
                    }
                };
                match d.tool {
                    Tool::Trend => {
                        seg(pa, pb, st);
                        handle(pa);
                        handle(pb);
                    }
                    Tool::Ray => {
                        let dir = pb - pa;
                        let far = if dir.length() > 0.5 { pa + dir.normalized() * ((main.center() - pa).length() + main.width() + main.height()) } else { pb };
                        seg(pa, far, st);
                        handle(pa);
                        handle(pb);
                    }
                    Tool::HLine => {
                        seg(pos2(main.left(), pa.y), pos2(main.right(), pa.y), st);
                        mainp.text(pos2(main.left() + 8.0, pa.y - 8.0), Align2::LEFT_CENTER, if d.alert { format!("{} · alert", fmt::price(d.a.1, inst.digits)) } else { fmt::price(d.a.1, inst.digits) }, theme::mono(10.5), col);
                        if sel {
                            // grip in the middle: the whole line drags up and down
                            mainp.rect(Rect::from_center_size(pos2(main.center().x, pa.y), vec2(9.0, 9.0)), 2.0, pl.bg, Stroke::new(1.5, col));
                        }
                    }
                    Tool::VLine => {
                        seg(pos2(pa.x, main.top()), pos2(pa.x, main.bottom()), st);
                        if sel {
                            mainp.rect(Rect::from_center_size(pos2(pa.x, main.center().y), vec2(9.0, 9.0)), 2.0, pl.bg, Stroke::new(1.5, col));
                        }
                    }
                    Tool::Avwap => {
                        // the average price paid since the chosen bar, weighted by the future's volume
                        let n = bars.len();
                        if n > 0 {
                            let i0 = self.idx_of(d.a.0).round().clamp(0.0, (n - 1) as f64) as usize;
                            let fut_vol = |i: usize| self.aligned.get(i).and_then(|x| x.as_ref()).map(|f| f.v).filter(|v| *v > 0.0);
                            let real = (i0..n).any(|i| fut_vol(i).is_some());
                            let (mut pv, mut vv, mut vw) = (0.0, 0.0, f64::NAN);
                            let mut pts: Vec<egui::Pos2> = Vec::new();
                            for i in i0..n {
                                // without futures volume every bar counts the same
                                let w = if real { fut_vol(i).unwrap_or(0.0) } else { 1.0 };
                                // (the real candles: on a Heikin-Ashi chart `bars` are the smoothed ones)
                                let b = self.md.cfd.get(i).unwrap_or(&bars[i]);
                                pv += (b.h + b.l + b.c) / 3.0 * w;
                                vv += w;
                                if vv > 0.0 {
                                    vw = pv / vv;
                                    let x = geo.x(i as f64);
                                    if x >= main.left() - 40.0 && x <= main.right() + 40.0 {
                                        pts.push(pos2(x, geo.y(vw)));
                                    }
                                }
                            }
                            if let Some(end) = pts.last().cloned() {
                                mainp.add(egui::Shape::line(pts, st));
                                if vw.is_finite() {
                                    mainp.text(pos2(end.x.min(main.right() - 4.0), end.y - 6.0), Align2::RIGHT_BOTTOM, format!("AVWAP {}", fmt::price(vw, inst.digits)), theme::mono(10.0), col);
                                }
                            }
                            // the starting mark: this is what is clicked and dragged
                            mainp.circle(pa, 4.0, pl.bg, Stroke::new(1.5, col));
                            if sel {
                                mainp.rect(Rect::from_center_size(pa, vec2(11.0, 11.0)), 2.0, Color32::TRANSPARENT, Stroke::new(1.5, col));
                            }
                        }
                    }
                    Tool::Rect => {
                        let r = Rect::from_two_pos(pa, pb);
                        mainp.rect_filled(r, 0.0, theme::alpha(col, 22));
                        seg(r.left_top(), r.right_top(), st);
                        seg(r.right_top(), r.right_bottom(), st);
                        seg(r.right_bottom(), r.left_bottom(), st);
                        seg(r.left_bottom(), r.left_top(), st);
                        handle(pa);
                        handle(pb);
                    }
                    Tool::Fib => {
                        let cfg = &d.fib;
                        let (xa, xb) = (pa.x.min(pb.x), pa.x.max(pb.x).max(pa.x.min(pb.x) + 40.0));
                        let x0 = if cfg.extend_left { main.left() } else { xa };
                        let x1 = if cfg.extend_right { main.right() } else { xb };
                        let levels: Vec<(f64, f64, f32, Color32)> = cfg.prices(d.a.1, d.b.1).into_iter().map(|(r, price, c)| (r, price, geo.y(price), if cfg.one_color { col } else { c })).collect();
                        if cfg.background && cfg.opacity > 0.0 {
                            for w in levels.windows(2) {
                                let r = Rect::from_min_max(pos2(x0, w[0].2.min(w[1].2)), pos2(x1, w[0].2.max(w[1].2)));
                                mainp.rect_filled(r, 0.0, theme::alpha(w[1].3, (cfg.opacity.clamp(0.0, 1.0) * 255.0) as u8));
                            }
                        }
                        if cfg.trend_line {
                            dashed(&mainp, pa, pb, Stroke::new(1.0, pl.muted), 4.0, 4.0);
                        }
                        for (ratio, price, y, c) in levels {
                            seg(pos2(x0, y), pos2(x1, y), Stroke::new((d.width - 0.5).max(1.0) + if hot { 0.5 } else { 0.0 }, c));
                            let text = cfg.label(ratio, fmt::price(price, inst.digits));
                            if text.is_empty() {
                                continue;
                            }
                            // beside the line where there is room, above it where the line runs to the edge
                            let (at, align) = match (cfg.labels_left, cfg.extend_left, cfg.extend_right) {
                                (true, false, _) => (pos2(x0 - 4.0, y), Align2::RIGHT_CENTER),
                                (true, true, _) => (pos2(main.left() + 6.0, y - 7.0), Align2::LEFT_CENTER),
                                (false, _, false) => (pos2(x1 + 4.0, y), Align2::LEFT_CENTER),
                                (false, _, true) => (pos2(main.right() - 6.0, y - 7.0), Align2::RIGHT_CENTER),
                            };
                            mainp.text(at, align, text, theme::mono(9.5), c);
                        }
                        handle(pa);
                        handle(pb);
                    }
                    Tool::Measure => {
                        let r = Rect::from_two_pos(pa, pb);
                        let c = if d.b.1 >= d.a.1 { pl.buy } else { pl.sell };
                        mainp.rect(r, 0.0, theme::alpha(c, 30), Stroke::new(1.0, c));
                        let diff = d.b.1 - d.a.1;
                        let nbars = (self.idx_of(d.b.0) - self.idx_of(d.a.0)).round();
                        let txt = format!("{}  {}  {} bars", fmt::signed(diff, inst.digits), fmt::pct(100.0 * diff / d.a.1.max(1e-12)), nbars);
                        let g = mainp.layout_no_wrap(txt, theme::mono(11.0), pl.text);
                        let br = Rect::from_center_size(pos2(r.center().x, r.top() - 14.0), g.size() + vec2(12.0, 6.0));
                        mainp.rect(br, theme::R_SM, pl.raised, Stroke::new(1.0, c));
                        mainp.galley(br.min + vec2(6.0, 3.0), g, pl.text);
                    }
                    Tool::Text => {
                        let g = mainp.layout_no_wrap(if d.text.is_empty() { "…".into() } else { d.text.clone() }, theme::body(12.5), pl.text);
                        let br = Rect::from_min_size(pa, g.size() + vec2(12.0, 8.0));
                        mainp.rect(br, theme::R_SM, pl.raised, Stroke::new(if hot { 1.5 } else { 1.0 }, if hot { col } else { pl.line }));
                        mainp.galley(br.min + vec2(6.0, 4.0), g, pl.text);
                    }
                    Tool::Long | Tool::Short => {
                        let (x0, x1) = (pa.x.min(pb.x), pa.x.max(pb.x).max(pa.x.min(pb.x) + 70.0));
                        let (entry, target, stop) = (d.a.1, d.b.1, if d.c.is_finite() { d.c } else { d.a.1 });
                        let (ye, yt, ys) = (geo.y(entry), geo.y(target), geo.y(stop));
                        mainp.rect_filled(Rect::from_min_max(pos2(x0, ye.min(yt)), pos2(x1, ye.max(yt))), 0.0, theme::alpha(pl.buy, if hot { 56 } else { 40 }));
                        mainp.rect_filled(Rect::from_min_max(pos2(x0, ye.min(ys)), pos2(x1, ye.max(ys))), 0.0, theme::alpha(pl.sell, if hot { 56 } else { 40 }));
                        seg(pos2(x0, ye), pos2(x1, ye), st);
                        mainp.line_segment([pos2(x0, yt), pos2(x1, yt)], Stroke::new(1.0, pl.buy));
                        mainp.line_segment([pos2(x0, ys), pos2(x1, ys)], Stroke::new(1.0, pl.sell));
                        let line = |name: &str, price: f64| format!("{} {}  {}  {}", name, fmt::price(price, inst.digits), fmt::signed(price - entry, inst.digits), fmt::pct(100.0 * (price - entry) / entry.abs().max(1e-12)));
                        let cx = (x0 + x1) / 2.0;
                        let up = yt < ye;
                        mainp.text(pos2(cx, yt + if up { -8.0 } else { 8.0 }), Align2::CENTER_CENTER, line("Target", target), theme::mono(10.5), pl.buy);
                        mainp.text(pos2(cx, ys + if up { 8.0 } else { -8.0 }), Align2::CENTER_CENTER, line("Stop", stop), theme::mono(10.5), pl.sell);
                        let rr = d.risk_reward();
                        let g = mainp.layout_no_wrap(format!("{} {}   risk : reward 1 : {}", if d.tool == Tool::Long { "Long" } else { "Short" }, fmt::price(entry, inst.digits), if rr.is_finite() { format!("{:.2}", rr) } else { "-".into() }), theme::mono(10.5), pl.text);
                        let br = Rect::from_center_size(pos2(cx, ye), g.size() + vec2(12.0, 6.0));
                        mainp.rect(br, theme::R_SM, pl.raised, Stroke::new(1.0, col));
                        mainp.galley(br.min + vec2(6.0, 3.0), g, pl.text);
                        handle(pos2(pa.x, ye));
                        handle(pb);
                        handle(pos2(pa.x, ys));
                    }
                    Tool::VolRange => {
                        // the volume by price of every bar between the two moments, as one profile
                        let n = bars.len();
                        let (ia, ib) = (self.idx_of(d.a.0).round().clamp(0.0, n.saturating_sub(1) as f64) as usize, self.idx_of(d.b.0).round().clamp(0.0, n.saturating_sub(1) as f64) as usize);
                        let (i0, i1) = (ia.min(ib), ia.max(ib));
                        let (x0, x1) = (geo.x(i0 as f64) - self.bar_w / 2.0, geo.x(i1 as f64) + self.bar_w / 2.0);
                        seg(pos2(x0, main.top()), pos2(x0, main.bottom()), Stroke::new(st.width, theme::alpha(col, 150)));
                        seg(pos2(x1, main.top()), pos2(x1, main.bottom()), Stroke::new(st.width, theme::alpha(col, 150)));
                        match crate::data::join_clusters(&self.clusters, i0, i1).filter(|c| c.volume() > 0.0) {
                            Some(c) => {
                                let maxv = (0..c.bid.len()).map(|k| c.total(k)).fold(1e-9f32, f32::max);
                                let width = ((x1 - x0) * 0.6).clamp(30.0, 360.0);
                                let row_px = (geo.y(c.lo) - geo.y(c.lo + c.step)).abs();
                                let gap = if row_px > 3.0 { 0.5 } else { 0.0 };
                                let va = c.value_area(0.7);
                                for k in 0..c.bid.len() {
                                    let tot = c.total(k);
                                    if tot <= 0.0 {
                                        continue;
                                    }
                                    let (y0, y1) = (geo.y(c.lo + c.step * (k + 1) as f64), geo.y(c.lo + c.step * k as f64));
                                    let inside = va.map(|(lo, hi)| k >= lo && k <= hi).unwrap_or(true);
                                    let s = if inside { 0.42 } else { 0.2 };
                                    let wb = c.ask[k] / maxv * width;
                                    mainp.rect_filled(Rect::from_min_max(pos2(x0, y0 + gap), pos2(x0 + wb, y1 - gap)), 0.0, theme::mix(pl.bg, pl.buy, s));
                                    mainp.rect_filled(Rect::from_min_max(pos2(x0 + wb, y0 + gap), pos2(x0 + tot / maxv * width, y1 - gap)), 0.0, theme::mix(pl.bg, pl.sell, s));
                                }
                                if let Some(k) = c.poc() {
                                    let y = geo.y(c.price(k));
                                    mainp.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.5, pl.gold));
                                    mainp.text(pos2(x1 - 3.0, y - 7.0), Align2::RIGHT_CENTER, format!("POC {}", fmt::price(c.price(k), inst.digits)), theme::mono(9.5), pl.gold);
                                }
                                let dl = c.delta();
                                mainp.text(pos2(x0 + 4.0, main.top() + 44.0), Align2::LEFT_CENTER, format!("V {}   Δ {}{}   {} bars", short_num(c.volume().round() as f64), if dl < 0.0 { "-" } else { "+" }, short_num(dl.abs().round() as f64), i1 - i0 + 1), theme::mono(10.0), col);
                            }
                            None => {
                                mainp.text(pos2(x0 + 4.0, main.top() + 44.0), Align2::LEFT_CENTER, "no futures volume for these bars", theme::mono(10.0), pl.muted);
                            }
                        }
                        handle(pa);
                        handle(pb);
                    }
                    Tool::Cursor => {}
                }
            }
        }

        // ---------------- last price
        if let Some(lb) = self.md.cfd.last() {
            let y = geo.y(lb.c);
            // one neutral colour: the tag marks where price is, not which way the candle goes
            let col = pl.text;
            if y > main.top() && y < main.bottom() {
                dashed(&mainp, pos2(main.left(), y), pos2(main.right(), y), Stroke::new(1.0, pl.muted), 2.0, 3.0);
                // time left in the forming candle, right under the last price (shown while the market is open)
                let now = chrono::Utc::now().timestamp();
                let left = self.tf.bucket(now) + step_secs - now;
                // shown when the newest bar is the forming one (or the feed is one bar behind / ahead)
                let timer = (matches!(self.bar_mode, crate::data::BarMode::Time) && crate::data::market_open_for(&inst, now) && (lb.t - self.tf.bucket(now)).abs() <= step_secs).then(|| candle_timer(left));
                let r = Rect::from_min_size(pos2(main.right() + 1.0, y - 9.0), vec2(axis_w - 3.0, if timer.is_some() { 33.0 } else { 18.0 }));
                p.rect_filled(r, 3.0, col);
                p.text(pos2(r.right() - 6.0, y), Align2::RIGHT_CENTER, fmt::price(lb.c, inst.digits), theme::mono_bold(11.0), pl.bg);
                if let Some(t) = timer {
                    p.text(pos2(r.right() - 6.0, y + 15.0), Align2::RIGHT_CENTER, t, theme::mono(10.5), pl.bg);
                }
            }
        }

        // ---------------- lower panes
        // hide / settings / remove buttons in every pane's header; 0 = hide, 1 = settings, 2 = remove
        let mut pane_action: Option<(usize, usize)> = None;
        let pane_buttons = |x: f32, y: f32, k: usize, backed: bool| -> Option<usize> {
            let mut hit = None;
            if backed {
                p.rect_filled(Rect::from_min_size(pos2(x - 3.0, y - 9.0), vec2(62.0, 18.0)), theme::R_SM, theme::alpha(pl.bg, 215));
            }
            for (j, ic) in [Icon::Eye, Icon::Settings, Icon::Close].into_iter().enumerate() {
                let br = Rect::from_center_size(pos2(x + 8.0 + j as f32 * 19.0, y), vec2(17.0, 17.0));
                let resp = click_at(ui, br, cid(("pane-btn", k, j)));
                if resp.hovered() {
                    p.rect_filled(br, 4.0, pl.raised);
                }
                icons::draw(&p, br.center(), 10.0, ic, if resp.hovered() { pl.text } else { pl.muted });
                if resp.on_hover_text(["Hide", "Settings", "Remove"][j]).clicked() {
                    hit = Some(j);
                }
            }
            hit
        };
        let mut top = main.bottom();
        for (pk, &k) in lowers.iter().enumerate() {
            let pane_h = pane_heights[pk];
            let pr = Rect::from_min_max(pos2(full.left(), top), pos2(main.right(), top + pane_h));
            top += pane_h;
            p.line_segment([pos2(full.left(), pr.top()), pos2(full.right(), pr.top())], Stroke::new(1.0, pl.line));
            let a = &self.actives[k];
            let d = ind::def(a.id);
            let pp = ui.painter_at(pr);
            if !a.out.table.is_empty() {
                self.draw_table(&pp, &p, pr, full.right(), &a.out.table, first, last);
                if let Some(j) = pane_buttons(pr.left() + 8.0, pr.top() + 12.0, k, true) {
                    pane_action = Some((k, j));
                }
                continue;
            }
            let (mut vlo, mut vhi) = (f64::MAX, f64::MIN);
            for l in a.out.lines.iter() {
                for i in first..last {
                    let v = l.values.get(i).cloned().unwrap_or(f64::NAN);
                    if v.is_finite() {
                        vlo = vlo.min(v);
                        vhi = vhi.max(v);
                    }
                }
                if l.style == Style::Histogram {
                    vlo = vlo.min(0.0);
                    vhi = vhi.max(0.0);
                }
            }
            for g in a.out.guides.iter() {
                if vlo <= vhi {
                    vlo = vlo.min(*g);
                    vhi = vhi.max(*g);
                }
            }
            if vlo > vhi {
                vlo = 0.0;
                vhi = 1.0;
            }
            if vhi - vlo < 1e-12 {
                vhi += 1.0;
                vlo -= 1.0;
            }
            let padv = (vhi - vlo) * 0.08;
            let inner = Rect::from_min_max(pos2(pr.left(), pr.top() + 18.0), pos2(pr.right(), pr.bottom() - 4.0));
            let pg = Geo { plot: inner, right_edge: self.right_edge, bw: self.bar_w, lo: vlo - padv, hi: vhi + padv };
            for g in a.out.guides.iter() {
                dashed(&pp, pos2(pr.left(), pg.y(*g)), pos2(pr.right(), pg.y(*g)), Stroke::new(1.0, pl.line), 4.0, 4.0);
            }
            for l in a.out.lines.iter() {
                if l.style == Style::Histogram {
                    let zero = pg.y(0.0f64.clamp(pg.lo, pg.hi));
                    for i in first..last {
                        let v = l.values.get(i).cloned().unwrap_or(f64::NAN);
                        if !v.is_finite() {
                            continue;
                        }
                        let x = pg.x(i as f64);
                        let y = pg.y(v);
                        let col = l.colors.as_ref().and_then(|c| c.get(i).cloned()).unwrap_or(l.color);
                        pp.rect_filled(Rect::from_min_max(pos2(x - body_w / 2.0, y.min(zero)), pos2(x + body_w / 2.0, y.max(zero).max(y.min(zero) + 1.0))), 0.0, col);
                    }
                } else {
                    draw_series(&pp, &pg, l, first, last);
                }
            }
            for t in nice_ticks(pg.lo, pg.hi, 3) {
                p.text(pos2(full.right() - 8.0, pg.y(t)), Align2::RIGHT_CENTER, short_num(t), theme::mono(10.0), pl.muted);
            }
            let hi_idx = hover.map(|h| geo.idx(h.x).round()).filter(|i| *i >= 0.0 && (*i as usize) < n).map(|i| i as usize).unwrap_or(last.saturating_sub(1));
            let lastv: Vec<String> = a.out.lines.iter().filter_map(|l| l.values.get(hi_idx).filter(|v| v.is_finite()).map(|v| short_num(*v))).collect();
            let g = pp.layout_no_wrap(d.name.to_string(), theme::body(11.5), pl.muted);
            let w = g.size().x;
            pp.galley(pos2(pr.left() + 10.0, pr.top() + 3.0), g, pl.muted);
            if let Some(j) = pane_buttons(pr.left() + 16.0 + w, pr.top() + 10.0, k, false) {
                pane_action = Some((k, j));
            }
            pp.text(pos2(pr.left() + 80.0 + w, pr.top() + 10.0), Align2::LEFT_CENTER, lastv.join("  "), theme::mono(11.0), pl.text);
            if let Some(note) = &a.out.note {
                pp.text(pr.center(), Align2::CENTER_CENTER, note, theme::body(11.5), pl.gold);
            }
        }

        match pane_action {
            Some((k, 0)) => self.actives[k].visible = false,
            Some((k, 1)) => self.edit_ind = Some(k),
            Some((k, _)) => {
                self.actives.remove(k);
                self.edit_ind = None;
                self.dirty = true;
            }
            None => {}
        }

        // the session boxes are a layer of the chart like any indicator: they are in the list too
        if self.opts.sessions {
            legend_rows.push(("Trading sessions".to_string(), pal().muted, if self.tf.secs() > 3600 { "shown on charts up to 1 hour".to_string() } else { String::new() }, usize::MAX));
        }
        // ---------------- legend
        let hi = hover.filter(|h| h.x < main.right()).map(|h| geo.idx(h.x).round() as isize);
        self.draw_legend(ui, &p, main, &bars, hi, legend_rows);
        // ---------------- a closed market says so (never during a replay)
        if self.replay.is_none() {
            if let Some(opens) = crate::data::closed_note(self.inst(), chrono::Utc::now().timestamp()) {
                let pl = *pal();
                let text = if main.width() > 620.0 { format!("MARKET CLOSED · opens {}", opens) } else { "MARKET CLOSED".to_string() };
                let g = p.layout_no_wrap(text, theme::mono_bold(10.5), pl.sell);
                let r = Rect::from_min_size(pos2(main.right() - g.size().x - 26.0, main.top() + 30.0), vec2(g.size().x + 18.0, 20.0));
                p.rect(r, theme::R_SM, Color32::from_rgba_unmultiplied(pl.bg.r(), pl.bg.g(), pl.bg.b(), 215), Stroke::new(1.0, pl.sell));
                p.galley(pos2(r.left() + 9.0, r.center().y - g.size().y / 2.0), g, pl.sell);
            }
        }

        // ---------------- calendar: the events that move this instrument, at the bottom of the plot
        if self.news_marks && !self.cal.events.is_empty() && !bars.is_empty() {
            let cur = crate::calendar::currencies(inst.cfd);
            let (t0, t1) = (self.time_at(geo.idx(main.left())), self.time_at(geo.idx(main.right())));
            let mut tip: Vec<String> = Vec::new();
            let mut tip_x = 0.0;
            for e in self.cal.events.iter().filter(|e| e.impact >= self.news_min && e.matches(&cur) && e.t as f64 >= t0 && e.t as f64 <= t1) {
                let x = geo.x((self.idx_of(e.t as f64) + 1e-6).floor());
                let col = news_colour(e.impact);
                if e.impact >= 3 {
                    dashed(&p, pos2(x, main.top()), pos2(x, main.bottom() - 16.0), Stroke::new(1.0, theme::alpha(col, 90)), 2.0, 5.0);
                }
                p.rect_filled(Rect::from_min_max(pos2(x - 3.0, main.bottom() - 15.0), pos2(x + 3.0, main.bottom() - 4.0)), 1.5, col);
                if let Some(h) = hover {
                    if (h.x - x).abs() <= 6.0 && h.y > main.bottom() - 26.0 && h.y < main.bottom() {
                        tip.push(format!("{}  {}  {}  {}", fmt::dt(e.t, "%a %H:%M"), e.cur, crate::calendar::IMPACTS[e.impact.min(3) as usize], e.title));
                        if !e.forecast.is_empty() || !e.previous.is_empty() {
                            tip.push(format!("      forecast {}   previous {}", if e.forecast.is_empty() { "-" } else { &e.forecast }, if e.previous.is_empty() { "-" } else { &e.previous }));
                        }
                        tip_x = x;
                    }
                }
            }
            if !tip.is_empty() {
                let g = p.layout_no_wrap(tip.join("\n"), theme::mono(11.0), pl.text);
                let size = g.size() + vec2(16.0, 12.0);
                let r = Rect::from_min_size(pos2((tip_x - size.x / 2.0).clamp(main.left() + 4.0, (main.right() - size.x - 4.0).max(main.left() + 4.0)), main.bottom() - 30.0 - size.y), size);
                p.rect(r, 4.0, pl.raised, Stroke::new(1.0, pl.line));
                p.galley(r.min + vec2(8.0, 6.0), g, pl.text);
            }
        }

        // ---------------- crosshair
        if let Some(h) = hover {
            if h.x < main.right() && h.y < full.bottom() - time_h {
                let cs = Stroke::new(1.0, pl.muted);
                let i = geo.idx(h.x).round();
                let x = geo.x(i);
                dashed(&p, pos2(x, full.top()), pos2(x, full.bottom() - time_h), cs, 3.0, 4.0);
                dashed(&p, pos2(full.left(), h.y), pos2(main.right(), h.y), cs, 3.0, 4.0);
                if h.y < main.bottom() {
                    let r = Rect::from_min_size(pos2(main.right() + 1.0, h.y - 9.0), vec2(axis_w - 3.0, 18.0));
                    p.rect(r, 3.0, pl.raised, Stroke::new(1.0, pl.muted));
                    p.text(pos2(r.right() - 6.0, r.center().y), Align2::RIGHT_CENTER, fmt::price(geo.price(h.y), inst.digits), theme::mono(11.0), pl.text);
                }
                let t = self.time_at(i) as i64;
                let txt = if step_secs >= 86400 { fmt::date(t, "%a %d %b '%y") } else { fmt::dt(t, "%a %d %b  %H:%M") };
                let g = p.layout_no_wrap(txt, theme::mono(11.0), pl.text);
                let r = Rect::from_center_size(pos2(x.clamp(full.left() + 70.0, (main.right() - 70.0).max(full.left() + 70.0)), time_y), g.size() + vec2(14.0, 6.0));
                p.rect(r, 3.0, pl.raised, Stroke::new(1.0, pl.muted));
                p.galley(r.min + vec2(7.0, 3.0), g, pl.text);
                // told to the other charts of the window
                self.xhair = Some((self.time_at(i), if h.y < main.bottom() { geo.price(h.y) } else { f64::NAN }, self.sel, PANE_SLOT.load(std::sync::atomic::Ordering::Relaxed)));
            }
        } else if let Some((t, price, sel, slot)) = self.xhair_prev.filter(|_| self.sync_cross) {
            // the crosshair of another chart: the same moment here, and the same price when the symbol is the same
            if slot != PANE_SLOT.load(std::sync::atomic::Ordering::Relaxed) {
                let cs = Stroke::new(1.0, theme::mix(pl.bg, pl.muted, 0.8));
                let x = geo.x((self.idx_of(t) + 1e-6).floor());
                if x > full.left() && x < main.right() {
                    dashed(&p, pos2(x, full.top()), pos2(x, full.bottom() - time_h), cs, 3.0, 4.0);
                }
                if sel == self.sel && price.is_finite() {
                    let y = geo.y(price);
                    if y > main.top() && y < main.bottom() {
                        dashed(&p, pos2(full.left(), y), pos2(main.right(), y), cs, 3.0, 4.0);
                        let r = Rect::from_min_size(pos2(main.right() + 1.0, y - 9.0), vec2(axis_w - 3.0, 18.0));
                        p.rect(r, 3.0, pl.raised, Stroke::new(1.0, pl.line));
                        p.text(pos2(r.right() - 6.0, r.center().y), Align2::RIGHT_CENTER, fmt::price(price, inst.digits), theme::mono(11.0), pl.muted);
                    }
                }
            }
        }
        // price-scale mode, bottom right
        let corner = Rect::from_min_max(pos2(main.right(), full.bottom() - time_h), full.max);
        let cr = click_at(ui, corner, cid("autoscale"));
        p.rect_filled(corner.shrink2(vec2(0.5, 0.5)), 0.0, pl.bg);
        p.text(corner.center(), Align2::CENTER_CENTER, if self.auto_y { "AUTO" } else { "MANUAL" }, theme::mono(10.0), if self.auto_y { pl.accent } else { pl.gold });
        if cr.on_hover_text("Price scale: drag the scale to stretch it, double-click it (or click here) for auto").clicked() {
            self.auto_y = !self.auto_y;
        }
    }

    fn chart_empty(&mut self, ui: &mut Ui, full: Rect) {
        let pl = *pal();
        let p = ui.painter_at(full);
        p.rect_filled(full, 0.0, pl.bg);
        let h = 34.0;
        let w = icons::logo_width(&p, h, true);
        let c = full.center() - vec2(0.0, 30.0);
        icons::logo_mono(&p, pos2(c.x - w / 2.0, c.y), h, theme::mix(pl.bg, pl.text, 0.3));
        let inst = self.inst();
        let (msg, col) = if self.cfd_loading {
            (format!("Loading {} from {}…", inst.cfd, self.cfd_src.short()), pl.muted)
        } else if self.fut_loading {
            (format!("{} — waiting for {} futures…", self.cfd_err.clone().unwrap_or_default(), inst.fut_root), pl.muted)
        } else {
            (format!("No {} data: {}", inst.cfd, self.cfd_err.clone().unwrap_or_else(|| "the source returned nothing".into())), pl.sell)
        };
        p.text(pos2(c.x, c.y + 44.0), Align2::CENTER_CENTER, msg, theme::body(13.0), col);
        if !self.loading() {
            let r = Rect::from_center_size(pos2(c.x, c.y + 84.0), vec2(120.0, 30.0));
            let resp = click_at(ui, r, cid("retry"));
            p.rect(r, theme::R_MD, if resp.hovered() { pl.raised } else { pl.surface }, Stroke::new(1.0, pl.line));
            p.text(r.center(), Align2::CENTER_CENTER, "Try again", theme::body(13.0), pl.text);
            if resp.clicked() {
                self.load_data(true);
            }
        }
    }

    /// An anchor point of the selected drawing under the pointer.
    pub fn hit_handle(&self, geo: &Geo, h: Pos2) -> Option<(usize, DragMode)> {
        let k = self.sel_draw?;
        let d = self.drawings.get(k)?;
        if self.hide_draw || !d.has_handles() || d.sym != self.inst().cfd {
            return None;
        }
        let pa = pos2(geo.x(self.idx_of(d.a.0)), geo.y(d.a.1));
        let pb = pos2(geo.x(self.idx_of(d.b.0)), geo.y(d.b.1));
        if matches!(d.tool, Tool::Long | Tool::Short) && d.c.is_finite() && (h - pos2(pa.x, geo.y(d.c))).length() <= 9.0 {
            Some((k, DragMode::HandleC))
        } else if (h - pb).length() <= 9.0 {
            Some((k, DragMode::HandleB))
        } else if (h - pa).length() <= 9.0 {
            Some((k, DragMode::HandleA))
        } else {
            None
        }
    }

    /// Index of the drawing under the pointer, topmost first.
    pub fn hit_drawing(&self, geo: &Geo, main: Rect, h: Pos2) -> Option<usize> {
        if self.hide_draw {
            return None;
        }
        let sym = self.inst().cfd;
        for (k, d) in self.drawings.iter().enumerate().rev() {
            if d.sym != sym {
                continue;
            }
            let pa = pos2(geo.x(self.idx_of(d.a.0)), geo.y(d.a.1));
            let pb = pos2(geo.x(self.idx_of(d.b.0)), geo.y(d.b.1));
            let hit = match d.tool {
                Tool::Trend => dist_to_segment(h, pa, pb) < 6.0,
                Tool::Ray => {
                    let dir = pb - pa;
                    let far = if dir.length() > 0.5 { pa + dir.normalized() * ((main.center() - pa).length() + main.width() + main.height()) } else { pb };
                    dist_to_segment(h, pa, far) < 6.0
                }
                Tool::HLine => (h.y - pa.y).abs() < 6.0,
                Tool::VLine => (h.x - pa.x).abs() < 6.0,
                // taken by its starting mark
                Tool::Avwap => (h.x - pa.x).abs() < 9.0 && (h.y - pa.y).abs() < 14.0,
                Tool::Rect => {
                    let r = Rect::from_two_pos(pa, pb);
                    r.expand(4.0).contains(h) && !r.shrink(6.0).contains(h) || (r.width() < 16.0 || r.height() < 16.0) && r.expand(4.0).contains(h)
                }
                Tool::Fib => {
                    let (xa, xb) = (pa.x.min(pb.x), pa.x.max(pb.x).max(pa.x.min(pb.x) + 40.0));
                    let x0 = if d.fib.extend_left { main.left() } else { xa };
                    let x1 = if d.fib.extend_right { main.right() } else { xb };
                    h.x >= x0 - 4.0 && h.x <= x1 + 4.0 && d.fib.prices(d.a.1, d.b.1).iter().any(|l| (geo.y(l.1) - h.y).abs() < 5.0)
                }
                Tool::Text => Rect::from_min_size(pa, vec2(d.text.chars().count().max(1) as f32 * 7.5 + 12.0, 26.0)).contains(h),
                Tool::Long | Tool::Short => {
                    let (x0, x1) = (pa.x.min(pb.x), pa.x.max(pb.x).max(pa.x.min(pb.x) + 70.0));
                    let ys = geo.y(if d.c.is_finite() { d.c } else { d.a.1 });
                    h.x >= x0 && h.x <= x1 && h.y >= pb.y.min(ys).min(pa.y) - 3.0 && h.y <= pb.y.max(ys).max(pa.y) + 3.0
                }
                Tool::VolRange => {
                    let top = self.md.cfd.len().saturating_sub(1) as f64;
                    let (ia, ib) = (self.idx_of(d.a.0).round().clamp(0.0, top), self.idx_of(d.b.0).round().clamp(0.0, top));
                    let (x0, x1) = (geo.x(ia.min(ib)) - self.bar_w / 2.0, geo.x(ia.max(ib)) + self.bar_w / 2.0);
                    (h.x - x0).abs() < 6.0 || (h.x - x1).abs() < 6.0
                }
                Tool::Measure | Tool::Cursor => false,
            };
            if hit && main.contains(h) {
                return Some(k);
            }
        }
        None
    }

    /// Footprint: each bar is a thin candle plus its futures volume by price row, shown the
    /// way the footprint settings ask for; without room for numbers the cells become bars.
    fn draw_footprint(&self, p: &egui::Painter, geo: &Geo, bars: &[Bar], first: usize, last: usize) {
        let pl = *pal();
        let cfg = &self.fp;
        let bw = self.bar_w;
        let (mut maxv, mut maxside, mut maxd) = (1e-9f32, 1e-9f32, 1e-9f32);
        for i in first..last {
            if let Some(c) = self.clusters.get(i).and_then(|c| c.as_ref()) {
                for k in 0..c.bid.len() {
                    let (bid, ask) = (c.bid[k], c.ask[k]);
                    maxv = maxv.max(bid + ask);
                    maxside = maxside.max(bid.max(ask));
                    maxd = maxd.max((ask - bid).abs());
                }
            }
        }
        let pair = cfg.mode <= 3;
        let want_imb = pair && (cfg.imbalance || cfg.mode == 3);
        let ratio = (cfg.ratio / 100.0).max(1.0);
        let num = |v: f32| short_num(v.abs().round() as f64);
        let signed = |v: f32| format!("{}{}", if v < 0.0 { "-" } else { "+" }, short_num(v.abs().round() as f64));
        for i in first..last {
            let b = &bars[i];
            let x = geo.x(i as f64);
            let left = x - bw / 2.0 + 2.0;
            let col = if b.c >= b.o { pl.buy } else { pl.sell };
            // candle at the left edge of the column
            let cw = if cfg.candle { (bw * 0.07).clamp(2.0, 5.0) } else { 0.0 };
            if cfg.candle {
                p.line_segment([pos2(left + cw / 2.0, geo.y(b.h)), pos2(left + cw / 2.0, geo.y(b.l))], Stroke::new(1.0, col));
                let (y0, y1) = (geo.y(b.o.max(b.c)), geo.y(b.o.min(b.c)));
                p.rect_filled(Rect::from_min_max(pos2(left, y0), pos2(left + cw, y1.max(y0 + 1.0))), 0.0, col);
            }
            let Some(c) = self.clusters.get(i).and_then(|c| c.as_ref()) else { continue };
            let cells = Rect::from_min_max(pos2(left + cw + 3.0, geo.plot.top()), pos2(x + bw / 2.0 - 3.0, geo.plot.bottom()));
            if cells.width() < 6.0 {
                continue;
            }
            let row_px = (geo.y(c.lo) - geo.y(c.lo + c.step)).abs();
            let numbers = row_px >= 9.0 && cells.width() >= if pair { 62.0 } else { 34.0 };
            let font = theme::mono((row_px - 3.0).clamp(8.0, cfg.font.max(8.0)));
            let (buy_imb, sell_imb) = if want_imb { c.imbalances(ratio, cfg.imb_min) } else { (Vec::new(), Vec::new()) };
            let (mid, w) = (cells.center().x, cells.width());
            let row_y = |k: usize| (geo.y(c.lo + c.step * (k + 1) as f64), geo.y(c.lo + c.step * k as f64));
            // a bar spread evenly has no busiest price
            let poc = if c.even { None } else { c.poc() };
            if c.even && numbers {
                let top = geo.y(c.lo + c.step * c.bid.len() as f64);
                if top > geo.plot.top() + 12.0 && top < geo.plot.bottom() {
                    p.text(pos2(mid, top - 7.0), Align2::CENTER_CENTER, "no prints · spread evenly", theme::mono(8.5), pl.muted);
                }
            }
            for k in 0..c.bid.len() {
                let tot = c.total(k);
                if tot <= 0.0 {
                    continue;
                }
                let (ya, yb) = row_y(k);
                if yb < geo.plot.top() || ya > geo.plot.bottom() {
                    continue;
                }
                let gap = if row_px > 3.0 { 0.5 } else { 0.0 };
                let cell = Rect::from_min_max(pos2(cells.left(), ya + gap), pos2(cells.right(), yb - gap));
                let (bid, ask) = (c.bid[k], c.ask[k]);
                let d = ask - bid;
                let side = if d >= 0.0 { pl.buy } else { pl.sell };
                let (bi, si) = (buy_imb.get(k).copied().unwrap_or(false), sell_imb.get(k).copied().unwrap_or(false));
                // background of a whole cell and colour of a bar, by the colour scheme
                let fill = match cfg.colour {
                    0 => Some(theme::mix(pl.bg, side, 0.08 + 0.42 * (tot / maxv).sqrt() * (0.25 + 0.75 * (d.abs() / tot)))),
                    1 => Some(theme::mix(pl.bg, pl.accent, 0.06 + 0.5 * (tot / maxv).sqrt())),
                    2 => Some(theme::mix(pl.bg, side, 0.06 + 0.5 * (d.abs() / tot))),
                    3 => Some(theme::mix(pl.bg, pl.muted, 0.16)),
                    _ => None,
                };
                let bar_col = match cfg.colour {
                    0 | 2 => theme::mix(pl.bg, side, 0.55),
                    1 => theme::mix(pl.bg, pl.accent, 0.5),
                    _ => theme::mix(pl.bg, pl.muted, 0.4),
                };
                // the same number in every row would look like data
                let show = numbers && tot >= cfg.min_size && !c.even;
                let cy = cell.center().y;
                let hbar = |x0: f32, x1: f32, c: Color32| {
                    p.rect_filled(Rect::from_min_max(pos2(x0.min(x1), cell.top()), pos2(x0.max(x1), cell.bottom())), 0.0, c);
                };
                // bought and sold as one bar, the bought part first
                let split_bar = || {
                    let wb = ask / maxv * w;
                    hbar(cell.left(), cell.left() + wb, theme::mix(pl.bg, pl.buy, 0.55));
                    hbar(cell.left() + wb, cell.left() + tot / maxv * w, theme::mix(pl.bg, pl.sell, 0.55));
                };
                match cfg.mode {
                    0 | 3 if !numbers => split_bar(),
                    0 | 3 => {
                        if cfg.mode == 0 {
                            if let Some(f) = fill {
                                p.rect_filled(cell, 1.0, f);
                            }
                        } else {
                            // only the imbalanced side of a row is lit
                            if si {
                                hbar(cell.left(), mid - 0.5, theme::mix(pl.bg, pl.sell, 0.55));
                            }
                            if bi {
                                hbar(mid + 0.5, cell.right(), theme::mix(pl.bg, pl.buy, 0.55));
                            }
                        }
                        if show {
                            let lit = cfg.mode == 3;
                            let cb = if si { if lit { pl.text } else { pl.sell } } else if d < 0.0 && !lit { pl.text } else { pl.muted };
                            let ca = if bi { if lit { pl.text } else { pl.buy } } else if d >= 0.0 && !lit { pl.text } else { pl.muted };
                            p.text(pos2(mid - 4.0, cy), Align2::RIGHT_CENTER, num(bid), font.clone(), cb);
                            p.text(pos2(mid, cy), Align2::CENTER_CENTER, "×", theme::mono(8.5), pl.muted);
                            p.text(pos2(mid + 4.0, cy), Align2::LEFT_CENTER, num(ask), font.clone(), ca);
                        }
                    }
                    1 if !numbers => split_bar(),
                    1 => {
                        // two columns, each shaded by its own size
                        let (l, r) = (Rect::from_min_max(cell.min, pos2(mid - 1.0, cell.bottom())), Rect::from_min_max(pos2(mid + 1.0, cell.top()), cell.max));
                        if cfg.colour != 4 {
                            p.rect_filled(l, 1.0, theme::mix(pl.bg, pl.sell, 0.06 + 0.5 * (bid / maxside).sqrt()));
                            p.rect_filled(r, 1.0, theme::mix(pl.bg, pl.buy, 0.06 + 0.5 * (ask / maxside).sqrt()));
                        }
                        if si {
                            p.rect_stroke(l.shrink(0.5), 1.0, Stroke::new(1.0, pl.sell));
                        }
                        if bi {
                            p.rect_stroke(r.shrink(0.5), 1.0, Stroke::new(1.0, pl.buy));
                        }
                        if show {
                            p.text(l.center(), Align2::CENTER_CENTER, num(bid), font.clone(), pl.text);
                            p.text(r.center(), Align2::CENTER_CENTER, num(ask), font.clone(), pl.text);
                        }
                    }
                    2 => {
                        // sold to the left of the middle, bought to the right
                        let half = w / 2.0 - 1.0;
                        hbar(mid - 0.5, mid - 0.5 - bid / maxside * half, theme::mix(pl.bg, pl.sell, if si { 0.9 } else { 0.5 }));
                        hbar(mid + 0.5, mid + 0.5 + ask / maxside * half, theme::mix(pl.bg, pl.buy, if bi { 0.9 } else { 0.5 }));
                        if show {
                            p.text(pos2(mid - 4.0, cy), Align2::RIGHT_CENTER, num(bid), font.clone(), pl.text);
                            p.text(pos2(mid + 4.0, cy), Align2::LEFT_CENTER, num(ask), font.clone(), pl.text);
                        }
                    }
                    4 if numbers => {
                        if let Some(f) = fill {
                            p.rect_filled(cell, 1.0, f);
                        }
                        if show {
                            p.text(cell.center(), Align2::CENTER_CENTER, num(tot), font.clone(), pl.text);
                        }
                    }
                    4 | 5 => {
                        if cfg.colour == 2 {
                            split_bar();
                        } else {
                            hbar(cell.left(), cell.left() + tot / maxv * w, bar_col);
                        }
                        if show {
                            p.text(pos2(cell.left() + 3.0, cy), Align2::LEFT_CENTER, num(tot), font.clone(), pl.text);
                        }
                    }
                    6 if numbers => {
                        if cfg.colour != 4 {
                            p.rect_filled(cell, 1.0, theme::mix(pl.bg, side, 0.06 + 0.5 * (d.abs() / maxd).sqrt()));
                        }
                        if show {
                            p.text(cell.center(), Align2::CENTER_CENTER, signed(d), font.clone(), pl.text);
                        }
                    }
                    _ => {
                        hbar(cell.left(), cell.left() + d.abs() / maxd * w, theme::mix(pl.bg, side, 0.55));
                        if show {
                            p.text(pos2(cell.left() + 3.0, cy), Align2::LEFT_CENTER, signed(d), font.clone(), pl.text);
                        }
                    }
                }
                if cfg.poc && poc == Some(k) {
                    if row_px >= 5.0 {
                        p.rect_stroke(cell, 1.0, Stroke::new(1.0, pl.gold));
                    } else {
                        p.line_segment([pos2(cells.left(), cy), pos2(cells.right(), cy)], Stroke::new(1.5, pl.gold));
                    }
                }
            }
            // the rows that hold most of the bar's volume
            if cfg.value_area {
                if let Some((lo, hi)) = c.value_area(cfg.va_pct / 100.0) {
                    let xr = cells.right() + 1.5;
                    p.line_segment([pos2(xr, row_y(hi).0), pos2(xr, row_y(lo).1)], Stroke::new(1.5, theme::mix(pl.bg, pl.accent, 0.8)));
                }
            }
            // several imbalances in a row: a mark at the side of the column
            if want_imb && cfg.stacked >= 2 {
                for (flags, xs, colr) in [(&buy_imb, cells.right() - 1.0, pl.buy), (&sell_imb, cells.left() + 1.0, pl.sell)] {
                    let mut k = 0;
                    while k < flags.len() {
                        if !flags[k] {
                            k += 1;
                            continue;
                        }
                        let from = k;
                        while k < flags.len() && flags[k] {
                            k += 1;
                        }
                        if k - from >= cfg.stacked as usize {
                            p.line_segment([pos2(xs, row_y(k - 1).0), pos2(xs, row_y(from).1)], Stroke::new(2.5, colr));
                        }
                    }
                }
            }
            if cfg.totals && w >= 34.0 {
                let (dl, y) = (c.delta(), geo.y(c.lo) + 4.0);
                p.text(pos2(mid, y), Align2::CENTER_TOP, format!("Δ {}", signed(dl)), theme::mono(9.5), if dl >= 0.0 { pl.buy } else { pl.sell });
                p.text(pos2(mid, y + 12.0), Align2::CENTER_TOP, format!("V {}", num(c.volume())), theme::mono(9.5), pl.muted);
            }
        }
    }

    /// Cluster statistic: one shaded cell per bar and row.
    fn draw_table(&self, pp: &egui::Painter, axis: &egui::Painter, pr: Rect, right: f32, rows: &[ind::TableRow], first: usize, last: usize) {
        let pl = *pal();
        let geo = Geo { plot: pr, right_edge: self.right_edge, bw: self.bar_w, lo: 0.0, hi: 1.0 };
        let rh = 18.0;
        for (r, row) in rows.iter().enumerate() {
            let y0 = pr.top() + 3.0 + r as f32 * rh;
            let maxv = (first..last).filter_map(|i| row.values.get(i)).filter(|v| v.is_finite()).fold(1e-9f64, |m, v| m.max(v.abs()));
            for i in first..last {
                let Some(v) = row.values.get(i).cloned().filter(|v| v.is_finite()) else { continue };
                let x = geo.x(i as f64);
                // narrow bars lose the gap between the cells, never the cells themselves
                let half = if self.bar_w >= 3.0 { self.bar_w / 2.0 - 0.5 } else { (self.bar_w / 2.0).max(0.5) };
                let cell = Rect::from_min_max(pos2(x - half, y0), pos2(x + half, y0 + rh - 1.0));
                let s = (v.abs() / maxv).sqrt() as f32;
                let base = match row.kind {
                    RowKind::Amount => pl.muted,
                    RowKind::Signed => {
                        if v >= 0.0 {
                            pl.buy
                        } else {
                            pl.sell
                        }
                    }
                };
                pp.rect_filled(cell, 1.0, theme::mix(pl.bg, base, 0.1 + 0.5 * s));
                if self.bar_w >= 36.0 {
                    let txt = if row.percent { format!("{:.0}%", v) } else { short_num(v) };
                    pp.text(cell.center(), Align2::CENTER_CENTER, txt, theme::mono(9.5), pl.text);
                }
            }
            axis.text(pos2(right - 8.0, y0 + rh / 2.0), Align2::RIGHT_CENTER, row.name, theme::mono(9.5), pl.muted);
        }
    }

    fn draw_legend(&mut self, ui: &mut Ui, p: &egui::Painter, main: Rect, bars: &[Bar], hover_idx: Option<isize>, rows: Vec<(String, Color32, String, usize)>) {
        let pl = *pal();
        let inst = self.inst().clone();
        let n = bars.len();
        let i = hover_idx.filter(|i| *i >= 0 && (*i as usize) < n).map(|i| i as usize).unwrap_or(n - 1);
        let b = bars[i];
        let x0 = main.left() + 12.0;
        let mut y = main.top() + 18.0;
        // the text sits on a see-through plate, so it reads over candles and a heatmap alike
        let plate = Color32::from_rgba_unmultiplied(pl.bg.r(), pl.bg.g(), pl.bg.b(), 170);
        let back = |slot: egui::layers::ShapeIdx, y: f32, right: f32| {
            p.set(slot, egui::Shape::rect_filled(Rect::from_min_max(pos2(x0 - 5.0, y - 10.0), pos2(right + 6.0, y + 10.0)), theme::R_SM, plate));
        };
        let slot = p.add(egui::Shape::Noop);
        // line 1: symbol, timeframe, OHLC
        let g = p.layout_no_wrap(inst.cfd.to_string(), theme::display(15.0), pl.text);
        let mut x = x0 + g.size().x + 8.0;
        p.galley(pos2(x0, y - g.size().y / 2.0), g, pl.text);
        let g = p.layout_no_wrap(format!("{} · {}", self.tf.label(), inst.name), theme::body(12.0), pl.muted);
        let w = g.size().x;
        p.galley(pos2(x, y - g.size().y / 2.0), g, pl.muted);
        let mut right = x + w;
        x += w + 14.0;
        let col = if b.c >= b.o { pl.buy } else { pl.sell };
        if main.width() > 760.0 {
            for (k, v) in [("O", b.o), ("H", b.h), ("L", b.l), ("C", b.c)] {
                let g = p.layout_no_wrap(k.to_string(), theme::mono(11.5), pl.muted);
                let w = g.size().x;
                p.galley(pos2(x, y - g.size().y / 2.0), g, pl.muted);
                x += w + 3.0;
                let g = p.layout_no_wrap(fmt::price(v, inst.digits), theme::mono(11.5), col);
                let w = g.size().x;
                p.galley(pos2(x, y - g.size().y / 2.0), g, col);
                x += w + 9.0;
            }
            let prev_c = if i > 0 { bars[i - 1].c } else { b.o };
            right = p.text(pos2(x, y), Align2::LEFT_CENTER, format!("{} {}", fmt::signed(b.c - prev_c, inst.digits), fmt::pct(100.0 * (b.c - prev_c) / prev_c.max(1e-12))), theme::mono(11.5), col).right();
        }
        back(slot, y, right);
        // line 2: what the future did in this bar
        y += 20.0;
        let slot = p.add(egui::Shape::Noop);
        let fut = self.futures_label();
        match self.aligned.get(i).cloned().flatten() {
            Some(f) => {
                let g = p.layout_no_wrap(format!("{}  VOL {}", fut, short_num(f.v)), theme::mono(11.0), pl.muted);
                let w = g.size().x;
                p.galley(pos2(x0, y - g.size().y / 2.0), g, pl.muted);
                let r = p.text(pos2(x0 + w + 10.0, y), Align2::LEFT_CENTER, format!("Δ {}{}", fmt::signed(f.delta, 0), if f.delta_is_real { "" } else { " est." }), theme::mono(11.0), if f.delta >= 0.0 { pl.buy } else { pl.sell });
                back(slot, y, r.right());
            }
            None => {
                let msg = if self.fut_loading { format!("{}  loading…", fut) } else { format!("{}  no futures bar here", fut) };
                let r = p.text(pos2(x0, y), Align2::LEFT_CENTER, msg, theme::mono(11.0), pl.muted);
                back(slot, y, r.right());
            }
        }
        // indicator rows, behind a small see-through button that folds the list away
        y += 22.0;
        let (mut edit, mut toggle, mut remove) = (None, None, None);
        if !rows.is_empty() {
            let hidden = self.legend_hidden;
            let label = if hidden { rows.len().to_string() } else { String::new() };
            let g = p.layout_no_wrap(label, theme::mono(10.5), pl.muted);
            let br = Rect::from_min_size(pos2(x0 - 4.0, y - 9.0), vec2(if hidden { 26.0 + g.size().x } else { 22.0 }, 18.0));
            let resp = click_at(ui, br, cid("leg-fold")).on_hover_text(if hidden { "Show the indicator list" } else { "Hide the indicator list" });
            let a = if resp.hovered() { 235 } else { 120 };
            let fade = |c: Color32, a: u8| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a);
            p.rect(br, theme::R_SM, fade(pl.surface, a), Stroke::new(1.0, fade(pl.line, a)));
            // chevron: up while the list is open, down when it is folded
            let c = pos2(br.left() + 11.0, br.center().y);
            let d = if hidden { 2.5 } else { -2.5 };
            let col = fade(if resp.hovered() { pl.text } else { pl.muted }, if resp.hovered() { 255 } else { 190 });
            p.line_segment([pos2(c.x - 4.0, c.y - d), pos2(c.x, c.y + d)], Stroke::new(1.5, col));
            p.line_segment([pos2(c.x, c.y + d), pos2(c.x + 4.0, c.y - d)], Stroke::new(1.5, col));
            if hidden {
                p.galley(pos2(br.left() + 20.0, br.center().y - g.size().y / 2.0), g, col);
            }
            if resp.clicked() {
                self.legend_hidden = !hidden;
            }
            y += 22.0;
        }
        for (name, colr, note, k) in rows.iter().filter(|_| !self.legend_hidden) {
            let vis = if *k == usize::MAX { !self.opts.sess_hidden } else { self.actives.get(*k).map(|a| a.visible).unwrap_or(true) };
            let g = p.layout_no_wrap(name.clone(), theme::body(11.5), if vis { pl.text } else { pl.muted });
            let w = g.size().x;
            let r = Rect::from_min_size(pos2(x0 - 4.0, y - 10.0), vec2(w + 84.0, 20.0));
            let hovered = ui.rect_contains_pointer(r);
            let slot = p.add(egui::Shape::Noop);
            if hovered {
                p.rect(r, theme::R_SM, pl.surface, Stroke::new(1.0, pl.line));
            } else {
                p.set(slot, egui::Shape::rect_filled(Rect::from_min_max(pos2(x0 - 5.0, y - 9.0), pos2(x0 + w + 16.0, y + 9.0)), theme::R_SM, plate));
            }
            p.rect_filled(Rect::from_center_size(pos2(x0 + 3.0, y), vec2(3.0, 11.0)), 1.5, if vis { *colr } else { pl.line });
            p.galley(pos2(x0 + 11.0, y - g.size().y / 2.0), g, pl.text);
            if hovered {
                for (j, ic) in [if vis { Icon::Eye } else { Icon::EyeOff }, Icon::Settings, Icon::Close].into_iter().enumerate() {
                    let br = Rect::from_center_size(pos2(x0 + 26.0 + w + j as f32 * 20.0, y), vec2(18.0, 18.0));
                    let resp = click_at(ui, br, cid(("leg", *k, j)));
                    icons::draw(p, br.center(), 11.0, ic, if resp.hovered() { pl.text } else { pl.muted });
                    if resp.clicked() {
                        match j {
                            0 => toggle = Some(*k),
                            1 => edit = Some(*k),
                            _ => remove = Some(*k),
                        }
                    }
                }
            } else if !note.is_empty() {
                let nr = p.text(pos2(x0 + w + 20.0, y), Align2::LEFT_CENTER, note, theme::body(11.0), pl.gold);
                p.set(slot, egui::Shape::rect_filled(Rect::from_min_max(pos2(x0 - 5.0, y - 9.0), pos2(nr.right() + 6.0, y + 9.0)), theme::R_SM, plate));
            }
            y += 19.0;
        }
        // the row of the session boxes: the eye hides and shows them, the gear opens their
        // settings, the cross takes them off the chart
        if toggle == Some(usize::MAX) {
            self.opts.sess_hidden = !self.opts.sess_hidden;
            toggle = None;
        }
        if remove == Some(usize::MAX) {
            self.opts.sessions = false;
            self.opts.sess_hidden = false;
            remove = None;
        }
        if edit == Some(usize::MAX) {
            self.settings = Some(0);
            edit = None;
        }
        if let Some(k) = toggle {
            self.actives[k].visible = !self.actives[k].visible;
        }
        if let Some(k) = edit {
            self.edit_ind = Some(k);
        }
        if let Some(k) = remove {
            self.actives.remove(k);
            self.edit_ind = None;
        }
    }
}

fn draw_series(p: &egui::Painter, g: &Geo, l: &ind::Line, first: usize, last: usize) {
    match l.style {
        Style::Dots => {
            for i in first..last.min(l.values.len()) {
                let v = l.values[i];
                if v.is_finite() {
                    let col = l.colors.as_ref().and_then(|c| c.get(i).cloned()).unwrap_or(l.color);
                    p.circle_filled(pos2(g.x(i as f64), g.y(v)), (g.bw * 0.18).clamp(1.2, 2.6), col);
                }
            }
        }
        Style::Histogram => {}
        _ => {
            let s = first.saturating_sub(1);
            let e = last.min(l.values.len());
            let mut seg: Vec<Pos2> = Vec::new();
            let mut seg_col = l.color;
            let flush = |seg: &mut Vec<Pos2>, col: Color32| {
                if seg.len() >= 2 {
                    let w = ind::zoomed_width(l, (g.plot.width() / g.bw.max(0.1)) as f64);
                    let (w, col) = if l.zoom_floor.is_some() {
                        let (dw, a) = ind::crisp_stroke(w);
                        (dw, col.gamma_multiply(a))
                    } else {
                        (w, col)
                    };
                    p.add(Shape::line(std::mem::take(seg), Stroke::new(w, col)));
                } else {
                    seg.clear();
                }
            };
            for i in s..e {
                let v = l.values[i];
                if !v.is_finite() {
                    flush(&mut seg, seg_col);
                    continue;
                }
                let col = l.colors.as_ref().and_then(|c| c.get(i).cloned()).unwrap_or(l.color);
                let x = g.x(i as f64);
                let y = g.y(v);
                if col != seg_col && !seg.is_empty() {
                    seg.push(pos2(x, y));
                    flush(&mut seg, seg_col);
                    seg.push(pos2(x, y));
                    seg_col = col;
                    continue;
                }
                seg_col = col;
                if l.style == Style::Step {
                    if let Some(prev) = seg.last().cloned() {
                        if (prev.y - y).abs() > 0.5 {
                            seg.push(pos2(x - g.bw / 2.0, prev.y));
                            flush(&mut seg, seg_col);
                            seg.push(pos2(x - g.bw / 2.0, y));
                        }
                    }
                } else if l.style == Style::StepJoined {
                    // same staircase, but the riser stays part of the line
                    if let Some(prev) = seg.last().cloned() {
                        if (prev.y - y).abs() > 0.5 {
                            seg.push(pos2(x - g.bw / 2.0, prev.y));
                            seg.push(pos2(x - g.bw / 2.0, y));
                        }
                    }
                }
                seg.push(pos2(x, y));
            }
            flush(&mut seg, seg_col);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::candle_timer;

    #[test]
    fn timer_text() {
        assert_eq!(candle_timer(42), "00:42");
        assert_eq!(candle_timer(3599), "59:59");
        assert_eq!(candle_timer(3909), "1:05:09");
        assert_eq!(candle_timer(2 * 86400 + 5 * 3600 + 10), "2d 05h");
        assert_eq!(candle_timer(-3), "00:00");
    }
}
