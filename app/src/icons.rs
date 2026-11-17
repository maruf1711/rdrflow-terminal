//! Line icons (brand book: linear, 1.5–2 px, colour `text` or `text-muted`) and the rdrflow
//! mark, all drawn as vectors so they stay crisp at any scale.

use crate::theme;
use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // a few icons wait for their buttons
pub enum Icon {
    Cursor,
    Journal,
    Cross,
    Trend,
    Ray,
    HLine,
    VLine,
    Rect,
    Fib,
    Measure,
    Long,
    Short,
    VolRange,
    Avwap,
    Text,
    Magnet,
    Lock,
    Eye,
    EyeOff,
    Trash,
    Candles,
    Bars,
    Line,
    Heikin,
    Footprint,
    Indicators,
    Settings,
    Fullscreen,
    Plus,
    Close,
    Search,
    List,
    Gamma,
    Plug,
    Trade,
    Bell,
    Camera,
    Sun,
    Moon,
    Refresh,
    Layers,
    ChevronDown,
    Info,
    Reset,
    Calendar,
    Minimize,
    Maximize,
    Restore,
}

/// Draws `icon` centred on `c` inside a square of side `size`.
pub fn draw(p: &Painter, c: Pos2, size: f32, icon: Icon, col: Color32) {
    let s = size * 0.5;
    let st = Stroke::new(1.5, col);
    let at = |x: f32, y: f32| pos2(c.x + x * s, c.y + y * s);
    let seg = |a: (f32, f32), b: (f32, f32)| p.line_segment([at(a.0, a.1), at(b.0, b.1)], st);
    let poly = |pts: &[(f32, f32)], closed: bool| {
        let v: Vec<Pos2> = pts.iter().map(|q| at(q.0, q.1)).collect();
        if closed {
            p.add(Shape::closed_line(v, st));
        } else {
            p.add(Shape::line(v, st));
        }
    };
    let arc = |cx: f32, cy: f32, r: f32, a0: f32, a1: f32| {
        let n = 16;
        let v: Vec<Pos2> = (0..=n)
            .map(|k| {
                let a = a0 + (a1 - a0) * k as f32 / n as f32;
                at(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        p.add(Shape::line(v, st));
    };
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        p.rect_stroke(Rect::from_min_max(at(x0, y0), at(x1, y1)), r, st);
    };
    use std::f32::consts::{PI, TAU};
    match icon {
        Icon::Cursor => poly(&[(-0.5, -0.8), (-0.5, 0.55), (-0.12, 0.2), (0.15, 0.8), (0.4, 0.68), (0.13, 0.1), (0.62, 0.1)], true),
        Icon::Cross => {
            seg((-0.85, 0.0), (0.85, 0.0));
            seg((0.0, -0.85), (0.0, 0.85));
        }
        Icon::Trend => {
            seg((-0.62, 0.62), (0.62, -0.62));
            p.circle_stroke(at(-0.72, 0.72), 2.2, st);
            p.circle_stroke(at(0.72, -0.72), 2.2, st);
        }
        Icon::Ray => {
            seg((-0.6, 0.5), (0.9, -0.5));
            p.circle_stroke(at(-0.7, 0.57), 2.2, st);
        }
        Icon::HLine => {
            seg((-0.9, 0.0), (0.9, 0.0));
            p.circle_stroke(at(0.0, 0.0), 2.2, Stroke::new(1.5, col));
        }
        Icon::VLine => {
            seg((0.0, -0.9), (0.0, 0.9));
            p.circle_stroke(at(0.0, 0.0), 2.2, st);
        }
        Icon::Rect => rect(-0.8, -0.55, 0.8, 0.55, 2.0),
        Icon::Long | Icon::Short => {
            // a box split into the profit and the loss part, with an arrow the way of the trade
            let s = if icon == Icon::Long { 1.0f32 } else { -1.0 };
            poly(&[(-0.8, -0.8), (0.8, -0.8), (0.8, 0.8), (-0.8, 0.8)], true);
            seg((-0.8, 0.35 * s), (0.8, 0.35 * s));
            seg((0.0, 0.1 * s), (0.0, -0.55 * s));
            seg((-0.28, -0.25 * s), (0.0, -0.55 * s));
            seg((0.28, -0.25 * s), (0.0, -0.55 * s));
        }
        Icon::Avwap => {
            // a line that starts at a marked bar and flattens out
            p.circle_stroke(at(-0.75, 0.6), 2.0, st);
            seg((-0.6, 0.45), (-0.2, 0.0));
            seg((-0.2, 0.0), (0.3, -0.25));
            seg((0.3, -0.25), (0.85, -0.35));
        }
        Icon::VolRange => {
            seg((-0.8, -0.85), (-0.8, 0.85));
            seg((-0.8, -0.5), (0.1, -0.5));
            seg((-0.8, 0.0), (0.75, 0.0));
            seg((-0.8, 0.5), (-0.1, 0.5));
        }
        Icon::Fib => {
            for y in [-0.7, -0.2, 0.25, 0.7] {
                seg((-0.8, y), (0.8, y));
            }
            seg((-0.8, -0.7), (-0.8, 0.7));
        }
        Icon::Measure => {
            poly(&[(-0.9, 0.35), (0.35, -0.9), (0.9, -0.35), (-0.35, 0.9)], true);
            for k in 0..3 {
                let t = -0.38 + 0.36 * k as f32;
                seg((t, -t - 0.55 + 0.0), (t + 0.2, -t - 0.35));
            }
        }
        Icon::Text => {
            seg((-0.6, -0.7), (0.6, -0.7));
            seg((0.0, -0.7), (0.0, 0.75));
            seg((-0.25, 0.75), (0.25, 0.75));
        }
        Icon::Magnet => {
            arc(0.0, 0.05, 0.62, 0.0, PI);
            seg((-0.62, 0.05), (-0.62, -0.8));
            seg((0.62, 0.05), (0.62, -0.8));
            seg((-0.85, -0.45), (-0.4, -0.45));
            seg((0.4, -0.45), (0.85, -0.45));
        }
        Icon::Lock => {
            rect(-0.6, -0.1, 0.6, 0.8, 2.0);
            arc(0.0, -0.1, 0.38, PI, TAU);
            seg((-0.38, -0.1), (-0.38, -0.2));
            seg((0.38, -0.1), (0.38, -0.2));
        }
        Icon::Eye | Icon::EyeOff => {
            let n = 14;
            let top: Vec<Pos2> = (0..=n).map(|k| { let t = k as f32 / n as f32; at(-0.9 + 1.8 * t, -0.55 * (PI * t).sin()) }).collect();
            let bot: Vec<Pos2> = (0..=n).map(|k| { let t = k as f32 / n as f32; at(-0.9 + 1.8 * t, 0.55 * (PI * t).sin()) }).collect();
            p.add(Shape::line(top, st));
            p.add(Shape::line(bot, st));
            p.circle_stroke(c, s * 0.26, st);
            if icon == Icon::EyeOff {
                seg((-0.75, 0.75), (0.75, -0.75));
            }
        }
        Icon::Trash => {
            seg((-0.75, -0.5), (0.75, -0.5));
            poly(&[(-0.55, -0.5), (-0.45, 0.8), (0.45, 0.8), (0.55, -0.5)], false);
            poly(&[(-0.25, -0.5), (-0.25, -0.8), (0.25, -0.8), (0.25, -0.5)], false);
        }
        Icon::Candles => {
            for (x, top, bot, w0, w1) in [(-0.45, -0.35, 0.45, -0.75, 0.8), (0.45, -0.6, 0.15, -0.9, 0.55)] {
                seg((x, w0), (x, top));
                seg((x, bot), (x, w1));
                rect(x - 0.22, top, x + 0.22, bot, 1.0);
            }
        }
        Icon::Bars => {
            for (x, t, b, o, cl) in [(-0.45, -0.6, 0.8, 0.4, -0.3), (0.45, -0.85, 0.5, 0.1, -0.55)] {
                seg((x, t), (x, b));
                seg((x - 0.3, o), (x, o));
                seg((x, cl), (x + 0.3, cl));
            }
        }
        Icon::Line => poly(&[(-0.9, 0.5), (-0.35, -0.2), (0.1, 0.25), (0.9, -0.65)], false),
        Icon::Heikin => {
            for (x, top, bot) in [(-0.6, -0.1, 0.7), (0.0, -0.45, 0.35), (0.6, -0.8, 0.0)] {
                rect(x - 0.2, top, x + 0.2, bot, 1.0);
            }
        }
        Icon::Footprint => {
            rect(-0.85, -0.8, 0.85, 0.8, 2.0);
            seg((0.0, -0.8), (0.0, 0.8));
            seg((-0.85, -0.27), (0.85, -0.27));
            seg((-0.85, 0.27), (0.85, 0.27));
        }
        Icon::Indicators => {
            // the delta-wave motif: bars above and below a zero line
            seg((-0.9, 0.05), (0.9, 0.05));
            for (x, h) in [(-0.6, -0.55), (-0.2, -0.85), (0.2, 0.6), (0.6, -0.4)] {
                seg((x, 0.05), (x, 0.05 + h));
            }
        }
        Icon::Settings => {
            p.circle_stroke(c, s * 0.3, st);
            p.circle_stroke(c, s * 0.68, st);
            for k in 0..8 {
                let a = TAU * k as f32 / 8.0;
                seg((0.68 * a.cos(), 0.68 * a.sin()), (0.92 * a.cos(), 0.92 * a.sin()));
            }
        }
        Icon::Fullscreen => {
            for (x, y) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                poly(&[(0.8 * x, 0.3 * y), (0.8 * x, 0.8 * y), (0.3 * x, 0.8 * y)], false);
            }
        }
        Icon::Plus => {
            seg((-0.7, 0.0), (0.7, 0.0));
            seg((0.0, -0.7), (0.0, 0.7));
        }
        Icon::Close => {
            seg((-0.6, -0.6), (0.6, 0.6));
            seg((-0.6, 0.6), (0.6, -0.6));
        }
        Icon::Search => {
            p.circle_stroke(at(-0.15, -0.15), s * 0.55, st);
            seg((0.25, 0.25), (0.85, 0.85));
        }
        Icon::List => {
            for y in [-0.6, 0.0, 0.6] {
                seg((-0.35, y), (0.85, y));
                p.circle_filled(at(-0.75, y), 1.3, col);
            }
        }
        Icon::Gamma => {
            // strike ladder: horizontal exposure bars either side of a spine
            seg((0.0, -0.85), (0.0, 0.85));
            for (y, l, r) in [(-0.6, -0.3, 0.75), (-0.2, -0.7, 0.4), (0.2, -0.85, 0.2), (0.6, -0.45, 0.55)] {
                seg((l, y), (r, y));
            }
        }
        Icon::Plug => {
            seg((-0.3, -0.9), (-0.3, -0.4));
            seg((0.3, -0.9), (0.3, -0.4));
            poly(&[(-0.6, -0.4), (0.6, -0.4), (0.6, 0.0), (0.25, 0.4), (-0.25, 0.4), (-0.6, 0.0)], true);
            seg((0.0, 0.4), (0.0, 0.9));
        }
        Icon::Trade => {
            poly(&[(-0.75, -0.1), (-0.4, -0.6), (-0.05, -0.1)], false);
            seg((-0.4, -0.6), (-0.4, 0.75));
            poly(&[(0.05, 0.1), (0.4, 0.6), (0.75, 0.1)], false);
            seg((0.4, 0.6), (0.4, -0.75));
        }
        Icon::Bell => {
            arc(0.0, -0.05, 0.55, PI, TAU);
            seg((-0.55, -0.05), (-0.55, 0.4));
            seg((0.55, -0.05), (0.55, 0.4));
            seg((-0.8, 0.45), (0.8, 0.45));
            arc(0.0, 0.6, 0.2, 0.0, PI);
        }
        Icon::Camera => {
            rect(-0.9, -0.5, 0.9, 0.7, 2.0);
            p.circle_stroke(at(0.0, 0.1), s * 0.3, st);
            seg((-0.3, -0.5), (-0.15, -0.8));
            seg((-0.15, -0.8), (0.15, -0.8));
            seg((0.15, -0.8), (0.3, -0.5));
        }
        Icon::Sun => {
            p.circle_stroke(c, s * 0.35, st);
            for k in 0..8 {
                let a = TAU * k as f32 / 8.0;
                seg((0.58 * a.cos(), 0.58 * a.sin()), (0.9 * a.cos(), 0.9 * a.sin()));
            }
        }
        Icon::Moon => {
            arc(0.0, 0.0, 0.75, 0.6, 0.6 + PI * 1.45);
            arc(0.42, -0.3, 0.62, 1.95, 1.95 + PI * 0.78);
        }
        Icon::Refresh => {
            arc(0.0, 0.0, 0.7, -0.4, PI * 1.45);
            poly(&[(0.3, -0.72), (0.68, -0.3), (0.88, -0.78)], false);
        }
        Icon::Layers => {
            poly(&[(0.0, -0.8), (0.9, -0.3), (0.0, 0.2), (-0.9, -0.3)], true);
            poly(&[(-0.9, 0.15), (0.0, 0.65), (0.9, 0.15)], false);
        }
        Icon::ChevronDown => poly(&[(-0.5, -0.25), (0.0, 0.3), (0.5, -0.25)], false),
        Icon::Info => {
            p.circle_stroke(c, s * 0.82, st);
            seg((0.0, -0.1), (0.0, 0.45));
            p.circle_filled(at(0.0, -0.42), 1.2, col);
        }
        Icon::Reset => {
            rect(-0.8, -0.8, 0.8, 0.8, 2.0);
            poly(&[(-0.4, 0.4), (-0.1, -0.1), (0.15, 0.15), (0.45, -0.4)], false);
        }
        Icon::Minimize => {
            seg((-0.7, 0.55), (0.7, 0.55));
        }
        Icon::Maximize => rect(-0.7, -0.7, 0.7, 0.7, 1.5),
        Icon::Restore => {
            rect(-0.75, -0.35, 0.35, 0.75, 1.5);
            poly(&[(-0.35, -0.35), (-0.35, -0.75), (0.75, -0.75), (0.75, 0.35), (0.35, 0.35)], false);
        }
        Icon::Journal => {
            rect(-0.7, -0.85, 0.7, 0.85, 2.0);
            seg((-0.3, -0.35), (0.3, -0.35));
            seg((-0.3, 0.05), (0.3, 0.05));
            seg((-0.3, 0.45), (0.1, 0.45));
        }
        Icon::Calendar => {
            rect(-0.8, -0.6, 0.8, 0.8, 2.0);
            seg((-0.8, -0.15), (0.8, -0.15));
            seg((-0.4, -0.9), (-0.4, -0.45));
            seg((0.4, -0.9), (0.4, -0.45));
        }
    }
}

/// The "delta wave" mark: seven delta bars over and under a zero line, in a 64-unit box
/// (same geometry as the brand book's SVG). Buys above in `buy`, sells below in `sell`.
pub fn mark(p: &Painter, rect: Rect, buy: Color32, sell: Color32) {
    let k = rect.width().min(rect.height()) / 64.0;
    let o = rect.center() - vec2(32.0 * k, 32.0 * k);
    let bars: [(f32, f32, f32, bool); 7] = [
        (4.0, 22.0, 10.0, true),
        (12.0, 14.0, 18.0, true),
        (20.0, 20.0, 12.0, true),
        (28.0, 34.0, 8.0, false),
        (36.0, 34.0, 16.0, false),
        (44.0, 34.0, 10.0, false),
        (52.0, 12.0, 20.0, true),
    ];
    for (x, y, h, up) in bars {
        let r = Rect::from_min_size(o + vec2(x * k, y * k), vec2(5.0 * k, h * k));
        p.rect_filled(r, 1.5 * k, if up { buy } else { sell });
    }
}

/// Mark + word mark "rdrflow" (Manrope ExtraBold, "flow" in the accent colour). Returns the width.
pub fn logo(p: &Painter, left_center: Pos2, height: f32, text: Color32, with_mark: bool) -> f32 {
    let pal = theme::pal();
    let mut x = left_center.x;
    if with_mark {
        let r = Rect::from_min_size(pos2(x, left_center.y - height / 2.0), vec2(height, height));
        mark(p, r, pal.buy, pal.sell);
        x += height + height * 0.28;
    }
    let font = theme::display(height * 0.82);
    let g1 = p.layout_no_wrap("rdr".into(), font.clone(), text);
    let g2 = p.layout_no_wrap("flow".into(), font, pal.accent);
    let y = left_center.y - g1.size().y / 2.0;
    let w1 = g1.size().x;
    let w2 = g2.size().x;
    p.galley(pos2(x, y), g1, text);
    p.galley(pos2(x + w1, y), g2, pal.accent);
    x + w1 + w2 - left_center.x
}

/// Single-colour logo (brand book: the watermark on chart screenshots).
pub fn logo_mono(p: &Painter, left_center: Pos2, height: f32, col: Color32) -> f32 {
    let r = Rect::from_min_size(pos2(left_center.x, left_center.y - height / 2.0), vec2(height, height));
    mark(p, r, col, col);
    let g = p.layout_no_wrap("rdrflow".into(), theme::display(height * 0.82), col);
    let w = g.size().x;
    p.galley(pos2(r.right() + height * 0.28, left_center.y - g.size().y / 2.0), g, col);
    height * 1.28 + w
}

pub fn logo_width(p: &Painter, height: f32, with_mark: bool) -> f32 {
    let g = p.layout_no_wrap("rdrflow".into(), theme::display(height * 0.82), Color32::WHITE);
    g.size().x + if with_mark { height * 1.28 } else { 0.0 }
}
