//! Window layout: symbol strip, toolbar, tool rail, dock rail, status bar and the dialogs.

use crate::app::*;
use crate::data::*;
use crate::feeds::FutSource;
use crate::fmt;
use crate::icons::{self, Icon};
use crate::indicators::{self as ind, Category, Pane};
use crate::theme::{self, pal};
use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke, Ui};

// ---------------------------------------------------------------- small widgets

pub fn icon_button(ui: &mut Ui, icon: Icon, selected: bool, tip: &str) -> egui::Response {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect.shrink(2.0), theme::R_SM, theme::mix(p.surface, p.accent, 0.18));
    } else if resp.hovered() {
        ui.painter().rect_filled(rect.shrink(2.0), theme::R_SM, p.raised);
    }
    let col = if selected { p.accent } else if resp.hovered() { p.text } else { p.muted };
    icons::draw(ui.painter(), rect.center(), 15.0, icon, col);
    resp.on_hover_text(tip)
}

/// Text button in the toolbar. `mono` for numbers and timeframes.
pub fn text_button(ui: &mut Ui, label: &str, selected: bool, mono: bool) -> egui::Response {
    let p = pal();
    let font = if mono { theme::mono(12.5) } else { theme::body(13.0) };
    let g = ui.painter().layout_no_wrap(label.to_string(), font, p.text);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 14.0, 28.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, theme::R_SM, theme::mix(p.surface, p.accent, 0.18));
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, theme::R_SM, p.raised);
    }
    let col = if selected { p.accent } else if resp.hovered() { p.text } else { p.muted };
    ui.painter().galley(rect.center() - g.size() / 2.0, g, col);
    resp
}

/// Filled accent button — the one primary action of a view.
pub fn primary_button(ui: &mut Ui, label: &str, fill: Color32, width: f32) -> egui::Response {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    let fill = if resp.hovered() { theme::mix(fill, p.text, 0.12) } else { fill };
    ui.painter().rect_filled(rect, theme::R_MD, fill);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, theme::bold(13.0), p.on_accent);
    resp
}

/// A toolbar button with a word on it, and optionally an icon and a "there is a list" mark.
pub fn menu_button(ui: &mut Ui, icon: Option<Icon>, label: &str, selected: bool, chevron: bool) -> egui::Response {
    let p = pal();
    let col = if selected { p.accent } else { p.text };
    let g = ui.painter().layout_no_wrap(label.to_string(), theme::body(12.5), col);
    let w = g.size().x + 16.0 + if icon.is_some() { 20.0 } else { 0.0 } + if chevron { 12.0 } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
    if selected || resp.hovered() {
        ui.painter().rect_filled(r, theme::R_SM, if selected { p.raised } else { theme::mix(p.surface, p.raised, 0.6) });
    }
    let mut x = r.left() + 8.0;
    if let Some(ic) = icon {
        icons::draw(ui.painter(), pos2(x + 7.0, r.center().y), 14.0, ic, col);
        x += 20.0;
    }
    ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, col);
    if chevron {
        icons::draw(ui.painter(), pos2(r.right() - 10.0, r.center().y), 8.0, Icon::ChevronDown, p.muted);
    }
    resp
}

/// One row of a list that opens from a button: an icon and a name.
fn menu_row(ui: &mut Ui, icon: Option<Icon>, label: &str, selected: bool) -> egui::Response {
    let p = pal();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if selected {
        ui.painter().rect_filled(r, theme::R_SM, theme::mix(p.surface, p.accent, 0.16));
    } else if resp.hovered() {
        ui.painter().rect_filled(r, theme::R_SM, p.raised);
    }
    let col = if selected { p.accent } else { p.text };
    let mut x = r.left() + 8.0;
    if let Some(ic) = icon {
        icons::draw(ui.painter(), pos2(x + 7.0, r.center().y), 14.0, ic, col);
        x += 24.0;
    }
    ui.painter().text(pos2(x, r.center().y), Align2::LEFT_CENTER, label, theme::body(12.5), col);
    resp
}

/// The round mark that keeps a timeframe or an indicator as a button on the toolbar.
fn pin_mark(ui: &mut Ui, rect: Rect, id: egui::Id, on: bool) -> egui::Response {
    let p = pal();
    let resp = ui.interact(rect, id, Sense::click());
    if on {
        ui.painter().circle_filled(rect.center(), 4.0, p.accent);
    } else {
        ui.painter().circle_stroke(rect.center(), 4.0, Stroke::new(1.2, if resp.hovered() { p.text } else { p.muted }));
    }
    resp.on_hover_text(if on { "On the toolbar. Click to take it off." } else { "Keep as a button on the toolbar" })
}

/// A list that opens beside a button (the left rail has no room below it).
fn side_popup(ui: &Ui, id: egui::Id, anchor: &egui::Response, add: impl FnOnce(&mut Ui)) {
    if !ui.memory(|m| m.is_popup_open(id)) {
        return;
    }
    let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(anchor.rect.right_top() + vec2(8.0, 0.0)).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| add(ui));
    });
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) || (anchor.clicked_elsewhere() && area.response.clicked_elsewhere()) {
        ui.memory_mut(|m| m.close_popup());
    }
}

/// The short name an indicator has as a toolbar button.
fn pin_label(d: &ind::Def) -> String {
    match d.id {
        "volume" => "VOL".into(),
        "delta" => "Δ".into(),
        "cvd" => "CVD".into(),
        "clusterstat" => "STAT".into(),
        "sessionvp" => "VP".into(),
        "tpo" => "TPO".into(),
        "bigtrades" => "BIG".into(),
        "dom" => "DOM".into(),
        "heatmap" => "HEAT".into(),
        "gexlevels" => "GEX".into(),
        _ => d.name.split_whitespace().next().unwrap_or(d.name).chars().take(6).collect::<String>().to_uppercase(),
    }
}

pub fn vsep(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 28.0), Sense::hover());
    ui.painter().line_segment([pos2(r.center().x, r.top() + 5.0), pos2(r.center().x, r.bottom() - 5.0)], Stroke::new(1.0, pal().line));
}

/// Upper-case mono label (brand book: rubric labels).
pub fn label_caps(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text.to_uppercase()).font(theme::mono(10.5)).color(pal().muted).extra_letter_spacing(1.2));
}

pub fn status_dot(ui: &mut Ui, col: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 3.5, col);
}

fn feed_chip(ui: &mut Ui, tag: &str, value: &str, col: Color32, tip: &str) -> egui::Response {
    let p = pal();
    let g1 = ui.painter().layout_no_wrap(tag.to_string(), theme::mono(10.5), p.muted);
    let g2 = ui.painter().layout_no_wrap(value.to_string(), theme::body(12.0), p.text);
    let w = g1.size().x + g2.size().x + 34.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
    ui.painter().rect(rect, theme::R_SM, if resp.hovered() { p.raised } else { p.surface }, Stroke::new(1.0, p.line));
    ui.painter().circle_filled(pos2(rect.left() + 10.0, rect.center().y), 3.5, col);
    let x = rect.left() + 19.0;
    let w1 = g1.size().x;
    ui.painter().galley(pos2(x, rect.center().y - g1.size().y / 2.0), g1, p.muted);
    ui.painter().galley(pos2(x + w1 + 6.0, rect.center().y - g2.size().y / 2.0), g2, p.text);
    resp.on_hover_text(tip)
}

impl App {
    pub fn ui_frame(&mut self, ctx: &egui::Context) {
        let p = *pal();
        self.window_edges(ctx);
        self.keys(ctx);
        // sessions switched off anywhere come back shown, not hidden
        if !self.opts.sessions {
            self.opts.sess_hidden = false;
        }
        let bar = |fill: Color32| egui::Frame::none().fill(fill).inner_margin(egui::Margin::symmetric(8.0, 0.0));
        if !self.fullscreen {
            egui::TopBottomPanel::top("strip").exact_height(40.0).frame(bar(p.bg)).show(ctx, |ui| self.ui_strip(ui));
        }
        egui::TopBottomPanel::top("toolbar").exact_height(40.0).frame(bar(p.surface).stroke(Stroke::new(1.0, p.line))).show(ctx, |ui| self.ui_toolbar(ui));
        if !self.fullscreen {
            egui::TopBottomPanel::bottom("status").exact_height(26.0).frame(bar(p.bg)).show(ctx, |ui| self.ui_status(ui));
            egui::SidePanel::right("dockrail").exact_width(44.0).resizable(false).frame(egui::Frame::none().fill(p.surface).stroke(Stroke::new(1.0, p.line))).show(ctx, |ui| self.ui_dock_rail(ui));
            if self.dock.is_some() {
                egui::SidePanel::right("dock").exact_width(332.0).resizable(false).frame(egui::Frame::none().fill(p.surface).stroke(Stroke::new(1.0, p.line))).show(ctx, |ui| self.ui_dock(ui));
            }
        }
        egui::SidePanel::left("tools").exact_width(44.0).resizable(false).frame(egui::Frame::none().fill(p.surface).stroke(Stroke::new(1.0, p.line))).show(ctx, |ui| self.ui_tools(ui));
        egui::CentralPanel::default().frame(egui::Frame::none().fill(p.bg)).show(ctx, |ui| self.ui_center(ui));
        if self.new_tab_open {
            self.ui_new_tab(ctx);
        }
        if self.tab_kind == TabKind::Chart {
            self.ui_draw_bar(ctx);
            if let Some(k) = self.draw_edit {
                self.ui_draw_edit(ctx, k);
            }
            if self.fp_open {
                self.ui_fp_settings(ctx);
            }
            if let Some((k, st)) = self.pending_style.take() {
                self.draw_styles.insert(k, st);
            }
        }
        if self.news_open {
            self.ui_news(ctx);
        }
        if self.journal_open {
            self.ui_journal(ctx);
        }

        if self.search_open {
            self.ui_search(ctx);
        }
        if self.ind_dialog {
            self.ui_ind_dialog(ctx);
        }
        if let Some(k) = self.edit_ind {
            self.ui_ind_settings(ctx, k);
        }
        if let Some(k) = self.text_edit {
            self.ui_text_edit(ctx, k);
        }
        if let Some(k) = self.settings {
            self.ui_settings(ctx, k);
        }
        if self.about {
            self.ui_about(ctx);
        }
        self.ui_toast(ctx);
    }

    /// Empty bar space behaves like a title bar: drag moves the window, double-click maximises.
    /// Called before the bar's widgets are added, so they keep their own clicks.
    fn drag_area(ui: &mut Ui, id: &str) {
        let resp = ui.interact(ui.max_rect(), egui::Id::new(id), Sense::click_and_drag());
        if resp.double_clicked() {
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
        } else if resp.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }

    /// Minimise / maximise / close, drawn in the brand style (laid out right to left).
    fn window_controls(ui: &mut Ui) {
        let p = *pal();
        let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        let button = |ui: &mut Ui, icon: Icon, tip: &str, close: bool| -> bool {
            let (rect, resp) = ui.allocate_exact_size(vec2(38.0, 28.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, theme::R_SM, if close { p.sell } else { p.raised });
            }
            let col = if resp.hovered() && close { p.on_accent } else if resp.hovered() { p.text } else { p.muted };
            icons::draw(ui.painter(), rect.center(), 11.0, icon, col);
            resp.on_hover_text(tip).clicked()
        };
        ui.spacing_mut().item_spacing.x = 2.0;
        if button(ui, Icon::Close, "Close", true) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if button(ui, if max { Icon::Restore } else { Icon::Maximize }, if max { "Restore" } else { "Maximise" }, false) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
        }
        if button(ui, Icon::Minimize, "Minimise", false) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
    }

    /// Without the system frame the window still resizes from its edges and corners.
    fn window_edges(&mut self, ctx: &egui::Context) {
        use egui::viewport::ResizeDirection as D;
        if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            return;
        }
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        let r = ctx.screen_rect();
        let m = 5.0;
        let (l, rt, t, b) = (pos.x <= r.left() + m, pos.x >= r.right() - m, pos.y <= r.top() + m, pos.y >= r.bottom() - m);
        let dir = match (l, rt, t, b) {
            (true, _, true, _) => D::NorthWest,
            (_, true, true, _) => D::NorthEast,
            (true, _, _, true) => D::SouthWest,
            (_, true, _, true) => D::SouthEast,
            (true, ..) => D::West,
            (_, true, ..) => D::East,
            (_, _, true, _) => D::North,
            (_, _, _, true) => D::South,
            _ => return,
        };
        ctx.set_cursor_icon(match dir {
            D::East | D::West => egui::CursorIcon::ResizeHorizontal,
            D::North | D::South => egui::CursorIcon::ResizeVertical,
            D::NorthWest | D::SouthEast => egui::CursorIcon::ResizeNwSe,
            D::NorthEast | D::SouthWest => egui::CursorIcon::ResizeNeSw,
        });
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        // a key is being chosen for a trading action: the next key pressed is it (only while
        // the settings of trading are on screen: left open, it would take any later key)
        if self.settings != Some(2) {
            self.hotkey_capture = None;
        }
        if let Some(slot) = self.hotkey_capture {
            let pressed = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Key { key, pressed: true, modifiers, .. } = e { Some((*key, *modifiers)) } else { None }));
            if let Some((key, m)) = pressed {
                match key {
                    egui::Key::Escape => {}
                    egui::Key::Delete | egui::Key::Backspace => self.hotkeys[slot] = None,
                    _ => {
                        let h = Hotkey { key, ctrl: m.ctrl || m.command, shift: m.shift, alt: m.alt };
                        // one key, one action
                        for other in self.hotkeys.iter_mut() {
                            if *other == Some(h) {
                                *other = None;
                            }
                        }
                        self.hotkeys[slot] = Some(h);
                    }
                }
                self.hotkey_capture = None;
            }
            return;
        }
        let typing = ctx.wants_keyboard_input();
        let (esc, del, f11) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Delete), i.key_pressed(egui::Key::F11)));
        if esc {
            if self.new_tab_open {
                self.new_tab_open = false;
            } else if self.draw_edit.is_some() {
                self.draw_edit = None;
            } else if self.search_open || self.ind_dialog || self.edit_ind.is_some() || self.about || self.settings.is_some() || self.text_edit.is_some() || self.ticket.confirm.is_some() {
                self.search_open = false;
                self.ind_dialog = false;
                self.edit_ind = None;
                self.about = false;
                self.settings = None;
                // a note left empty is not kept
                if let Some(k) = self.text_edit {
                    if self.drawings.get(k).map(|d| d.text.trim().is_empty()).unwrap_or(false) {
                        self.delete_drawing(k);
                    }
                }
                self.text_edit = None;
                self.ticket.confirm = None;
            } else if self.alert_arm {
                self.alert_arm = false;
            } else if self.tool != Tool::Cursor || self.drag_from.is_some() {
                self.tool = Tool::Cursor;
                self.drag_from = None;
            } else if self.fullscreen {
                self.fullscreen = false;
            } else {
                self.sel_draw = None;
            }
        }
        if f11 {
            self.fullscreen = !self.fullscreen;
        }
        if self.panes.len() > 1 {
            let (alt_enter, tab) = ctx.input(|i| (i.modifiers.alt && i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Tab)));
            if alt_enter {
                self.pane_max = !self.pane_max;
            } else if tab && !typing {
                self.focus_pane((self.focus + 1) % self.panes.len());
            }
        }
        if typing {
            return;
        }
        if del {
            if let Some(k) = self.sel_draw {
                self.delete_drawing(k);
            }
        }
        // trading keys the person bound (never while a dialog is open or text is typed)
        if !self.search_open && !self.ind_dialog && self.settings.is_none() && self.edit_ind.is_none() && !self.new_tab_open && self.draw_edit.is_none() && self.text_edit.is_none() {
            // a key held down repeats itself: a trading key acts once for a press, never on the repeats
            let hit = ctx.input(|i| {
                self.hotkeys.iter().position(|h| {
                    h.map(|h| {
                        let down = i.events.iter().any(|e| matches!(e, egui::Event::Key { key, pressed: true, repeat: false, .. } if *key == h.key));
                        down && (i.modifiers.ctrl || i.modifiers.command) == h.ctrl && i.modifiers.shift == h.shift && i.modifiers.alt == h.alt
                    })
                    .unwrap_or(false)
                })
            });
            if let Some(slot) = hit {
                self.hotkey_action(slot);
                return;
            }
        }
        // start typing a symbol anywhere to search (no dialog open)
        if !self.search_open && !self.ind_dialog && self.settings.is_none() && self.edit_ind.is_none() && !self.new_tab_open {
            let typed: String = ctx.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Text(t) = e { Some(t.clone()) } else { None }).collect());
            if typed.chars().any(|c| c.is_ascii_alphanumeric()) {
                self.search_q = typed.to_uppercase();
                self.search_open = true;
                self.search_focus = true;
            }
        }
    }

    // ---------------------------------------------------------------- symbol strip

    fn ui_strip(&mut self, ui: &mut Ui) {
        let p = *pal();
        // the strip is the window's title bar: its empty space drags the window
        Self::drag_area(ui, "strip-drag");
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = icons::logo_width(ui.painter(), 20.0, true);
            let (r, resp) = ui.allocate_exact_size(vec2(w + 6.0, 32.0), Sense::click());
            icons::logo(ui.painter(), pos2(r.left() + 2.0, r.center().y), 20.0, p.text, true);
            if resp.on_hover_text("About rdrflow terminal").clicked() {
                self.about = true;
            }
            ui.add_space(4.0);
            ui.label(egui::RichText::new("TERMINAL").font(theme::mono(10.0)).color(p.muted).extra_letter_spacing(1.4));
            ui.add_space(10.0);
            // workspace tabs, then "+"; the right side keeps its room
            let right_w = 240.0 + 126.0;
            let tabs_w = (ui.available_width() - right_w - 40.0).max(60.0);
            let (mut switch, mut close) = (None, None);
            let n = self.tabs.len();
            let each = (tabs_w / n as f32).clamp(34.0, 176.0);
            for k in 0..n {
                let sel = k == self.tab;
                let (rect, resp) = ui.allocate_exact_size(vec2(each, 30.0), Sense::click());
                if sel {
                    ui.painter().rect_filled(rect, theme::R_SM, p.surface);
                    ui.painter().line_segment([pos2(rect.left() + 8.0, rect.bottom() - 1.0), pos2(rect.right() - 8.0, rect.bottom() - 1.0)], Stroke::new(2.0, p.accent));
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, theme::R_SM, p.surface);
                }
                let label = self.tab_label(k);
                let clip = Rect::from_min_max(rect.min, pos2(rect.right() - if n > 1 { 22.0 } else { 6.0 }, rect.bottom()));
                ui.painter().with_clip_rect(clip).text(pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, &label, theme::bold(12.0), if sel { p.text } else { p.muted });
                if n > 1 && (sel || resp.hovered()) {
                    let xr = Rect::from_center_size(pos2(rect.right() - 12.0, rect.center().y), vec2(16.0, 16.0));
                    let xresp = ui.interact(xr, egui::Id::new(("tab-close", k)), Sense::click());
                    if xresp.hovered() {
                        ui.painter().rect_filled(xr, 4.0, p.raised);
                    }
                    icons::draw(ui.painter(), xr.center(), 8.0, Icon::Close, if xresp.hovered() { p.text } else { p.muted });
                    if xresp.clicked() {
                        close = Some(k);
                    }
                }
                if resp.on_hover_text(label).clicked() && close.is_none() {
                    switch = Some(k);
                }
            }
            if icon_button(ui, Icon::Plus, self.new_tab_open, "New tab: chart, footprint, tape, DOM").clicked() {
                self.new_tab_open = !self.new_tab_open;
                self.new_q.clear();
                self.new_focus = true;
            }
            if let Some(k) = close {
                self.close_tab(k);
            } else if let Some(k) = switch {
                self.switch_tab(k);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                Self::window_controls(ui);
                ui.add_space(4.0);
                // what the chart is fed by right now: prices, then volume and order flow
                let bad = self.fut_err.is_some() || (self.md.cfd.is_empty() && !self.cfd_loading);
                let wait = self.cfd_loading || self.fut_loading || self.md.cfd_estimated;
                let col = if bad { p.sell } else if wait { p.gold } else { p.accent };
                let cfd_tip = if self.md.cfd.is_empty() { self.cfd_err.clone().unwrap_or_default() } else { self.md.cfd_note.clone() };
                let fut_tip = self.fut_err.clone().unwrap_or_else(|| self.md.fut_note.clone());
                let tip = format!("Prices: {} · {}\nVolume and order flow: {} · {}\nOptions: {}\n\nClick to choose the data sources.", self.cfd_src.label(), cfd_tip, self.fut_src.label(), fut_tip, self.chain_status);
                let value = format!("{} · {}", if self.md.cfd_estimated { "Estimated" } else { self.cfd_src.short() }, self.fut_src.short());
                if feed_chip(ui, "DATA", &value, col, &tip).clicked() {
                    self.settings = Some(1);
                }
            });
        });
    }

    /// "New tab": pick what to open, then the instrument.
    fn ui_new_tab(&mut self, ctx: &egui::Context) {
        let p = *pal();
        let mut pick = None;
        let mut close = false;
        egui::Window::new("newtab").title_bar(false).resizable(false).collapsible(false).anchor(Align2::CENTER_TOP, vec2(0.0, 70.0)).frame(Self::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(620.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("New tab").font(theme::display(18.0)).color(p.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, false, "Close (Esc)").clicked() {
                        close = true;
                    }
                });
            });
            ui.add_space(4.0);
            ui.horizontal_top(|ui| {
                // what to open
                ui.vertical(|ui| {
                    ui.set_width(220.0);
                    label_caps(ui, "Window");
                    ui.add_space(2.0);
                    let kinds: [(Option<NewKind>, Icon, &str, &str); 4] = [
                        (Some(NewKind::Candles), Icon::Candles, "Chart", "Candles with order-flow layers"),
                        (Some(NewKind::Footprint), Icon::Footprint, "Footprint", "Volume by price inside each bar"),
                        (Some(NewKind::Tape), Icon::List, "Tape", "Time & sales of the future"),
                        (Some(NewKind::Dom), Icon::Gamma, "DOM", "Order book of the future (Rithmic)"),
                    ];
                    for (kind, icon, name, hint) in kinds {
                        let (rect, r) = ui.allocate_exact_size(vec2(220.0, 46.0), if kind.is_some() { Sense::click() } else { Sense::hover() });
                        let sel = kind == Some(self.new_kind);
                        if sel {
                            ui.painter().rect(rect, theme::R_SM, theme::mix(p.surface, p.accent, 0.14), Stroke::new(1.0, p.accent));
                        } else if r.hovered() && kind.is_some() {
                            ui.painter().rect_filled(rect, theme::R_SM, p.raised);
                        }
                        let ink = if kind.is_none() { theme::mix(p.surface, p.muted, 0.6) } else if sel { p.accent } else { p.text };
                        icons::draw(ui.painter(), pos2(rect.left() + 20.0, rect.center().y), 15.0, icon, ink);
                        ui.painter().text(pos2(rect.left() + 40.0, rect.top() + 15.0), Align2::LEFT_CENTER, name, theme::bold(13.0), ink);
                        ui.painter().text(pos2(rect.left() + 40.0, rect.bottom() - 13.0), Align2::LEFT_CENTER, hint, theme::body(10.5), p.muted);
                        if let (Some(k), true) = (kind, r.clicked()) {
                            self.new_kind = k;
                        }
                        ui.add_space(2.0);
                    }
                });
                ui.add_space(10.0);
                // which instrument
                ui.vertical(|ui| {
                    ui.set_width(380.0);
                    label_caps(ui, "Instrument");
                    let resp = ui.add(egui::TextEdit::singleline(&mut self.new_q).hint_text("Symbol or name").font(theme::mono(13.0)).desired_width(f32::INFINITY).margin(vec2(10.0, 7.0)));
                    if self.new_focus {
                        resp.request_focus();
                        self.new_focus = false;
                    }
                    self.new_q = self.new_q.to_uppercase();
                    let q = self.new_q.trim().to_string();
                    let hits: Vec<usize> = (0..self.insts.len()).filter(|k| q.is_empty() || self.insts[*k].cfd.contains(&q) || self.insts[*k].name.to_uppercase().contains(&q) || self.insts[*k].fut_root.contains(&q)).collect();
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        pick = hits.first().cloned();
                    }
                    egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
                        let mut last_class = None;
                        for k in hits.iter() {
                            let i = &self.insts[*k];
                            if last_class != Some(i.class) {
                                last_class = Some(i.class);
                                ui.add_space(4.0);
                                label_caps(ui, i.class.label());
                            }
                            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, 28.0), Sense::click());
                            if r.hovered() {
                                ui.painter().rect_filled(rect, theme::R_SM, p.raised);
                            }
                            ui.painter().text(pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, i.cfd, theme::bold(13.0), p.text);
                            ui.painter().text(pos2(rect.left() + 92.0, rect.center().y), Align2::LEFT_CENTER, i.name, theme::body(12.0), p.muted);
                            ui.painter().text(pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, i.fut_root, theme::mono(11.0), p.muted);
                            if r.clicked() {
                                pick = Some(*k);
                            }
                        }
                        if hits.is_empty() {
                            ui.label(egui::RichText::new("Nothing found.").color(p.muted));
                        }
                    });
                });
            });
        });
        if let Some(k) = pick {
            let kind = self.new_kind;
            self.new_tab(kind, k);
            close = true;
        }
        if close {
            self.new_tab_open = false;
        }
    }

    /// Depth of market: the future's order book as a price ladder, with what traded at each
    /// price since connecting. Prices are shown both as the future quotes them and on the CFD scale.
    fn ui_dom(&mut self, ui: &mut Ui) {
        let p = *pal();
        let inst = self.inst().clone();
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, p.bg);
        let measured = self.basis.iter().rev().find(|b| b.is_finite()).cloned();
        let basis_known = measured.is_some();
        let basis = measured.unwrap_or(inst.typical_basis);
        let map = self.md.map;
        let symbol = if self.md.fut_symbol.is_empty() { self.rith.front.get(inst.fut_root).cloned().unwrap_or_default() } else { self.md.fut_symbol.clone() };
        // trading from the ladder: every order starts with a click of the person
        enum DomAct {
            Place(crate::trade::Side, f64),
            Move(PosKey, f64),
            Cancel(PosKey),
            Grab(PosKey),
            Drop,
        }
        use crate::trade::Side;
        if self.dom_drag.is_some() && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
            self.dom_drag = None;
        }
        // a look at the book every two seconds; the one about ten seconds old is what the
        // "added / pulled" columns compare with
        if let Some(l) = self.fut_live.get(&symbol) {
            if self.dom_snaps.iter().rev().find(|x| x.1 == symbol).map(|x| x.0.elapsed().as_secs_f32() >= 2.0).unwrap_or(true) {
                self.dom_snaps.push_back((std::time::Instant::now(), symbol.clone(), l.bids.clone(), l.asks.clone()));
            }
        }
        self.dom_snaps.retain(|x| x.0.elapsed().as_secs_f32() <= 12.5);
        let then = self.dom_snaps.iter().find(|x| x.1 == symbol && x.0.elapsed().as_secs_f32() >= 4.0).map(|x| (x.0.elapsed().as_secs_f32(), x.2.clone(), x.3.clone()));
        let (bid, ask) = self.bid_ask();
        let orders = self.chart_orders(inst.cfd);
        let positions = self.chart_positions(inst.cfd);
        let (mut lots, live, dragging) = (self.ticket.lots, self.ticket.live, self.dom_drag.clone());
        let mut act: Option<DomAct> = None;
        egui::Frame::none().inner_margin(egui::Margin::symmetric(16.0, 12.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("{} DOM", inst.cfd)).font(theme::display(16.0)).color(p.text));
                ui.label(egui::RichText::new(format!("{} order book", if symbol.is_empty() { inst.fut_root.to_string() } else { symbol.clone() })).font(theme::mono(11.0)).color(p.muted));
            });
            let Some(l) = self.fut_live.get(&symbol).filter(|l| l.tick > 0.0 && (!l.bids.is_empty() || !l.asks.is_empty() || l.last > 0.0)) else {
                let msg = if self.binance_here() {
                    "Waiting for the Binance order book…"
                } else if self.fut_src != crate::feeds::FutSource::Rithmic || !self.rith.link.is_on() {
                    "The order book comes from Rithmic. Connect it in the Connections panel and choose Rithmic for volume."
                } else {
                    "Connected — waiting for the first order book update or trade."
                };
                ui.add_space(8.0);
                ui.label(egui::RichText::new(msg).size(12.5).color(p.gold));
                return;
            };
            // decimals of the future's own tick (0.25 → 2, 0.0000005 → 7), not of the CFD
            let fd = crate::fmt::tick_digits(l.tick);
            let best_bid = l.bids.keys().next_back().cloned();
            let best_ask = l.asks.keys().next().cloned();
            let mid = match (best_bid, best_ask) {
                (Some(b), Some(a)) => (a + b) / 2,
                (Some(b), None) => b,
                (None, Some(a)) => a,
                _ => (l.last / l.tick).round() as i64,
            };
            let note = match (best_bid, best_ask) {
                (Some(b), Some(a)) => format!("bid {}  ask {}  spread {} ticks", fmt::price(b as f64 * l.tick, fd), fmt::price(a as f64 * l.tick, fd), a - b),
                _ if !l.book_seen => "No depth received yet: showing trades at price only.".to_string(),
                _ => "One side of the book is empty.".to_string(),
            };
            ui.label(egui::RichText::new(note).font(theme::mono(11.0)).color(p.muted));
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Lots").size(11.5).color(p.muted));
                ui.add(egui::DragValue::new(&mut lots).speed(0.01).range(0.01..=100.0).fixed_decimals(2));
                ui.label(egui::RichText::new(if live { "Exness account · asks before sending" } else { "Paper account" }).size(11.5).color(if live { p.gold } else { p.muted }));
                // on an inverse pair (USDJPY against 6J) the future's bids are the CFD's offers
                let (first, second) = if map.inverse { ("sell", "buy") } else { ("buy", "sell") };
                ui.label(egui::RichText::new(format!("Click BID SIZE to {} or ASK SIZE to {} {} at that price; drag an order to move it, its cross cancels it.", first, second, inst.cfd)).size(11.0).color(p.muted));
            });
            ui.label(egui::RichText::new("PROFILE: all that traded at the price since connecting, the largest in gold. ± columns: orders added to the book (+) or taken away (−) over the last seconds. A gold frame: a level three times the usual size.").size(11.0).color(p.muted));
            ui.add_space(6.0);
            // the columns shrink with the room, so "my orders" never falls off the screen; a narrow
            // place keeps the ladder itself and drops the profile and the two change columns
            let wide = ui.available_width() >= 800.0;
            // profile, sold, bought, bid change, bid, price, ask, ask change, on the CFD, mine
            let widths: [f32; 10] = if wide { [108.0, 92.0, 92.0, 64.0, 104.0, 92.0, 104.0, 64.0, 104.0, 176.0] } else { [0.0, 130.0, 130.0, 0.0, 90.0, 90.0, 130.0, 0.0, 110.0, 190.0] };
            let total: f32 = widths.iter().sum();
            let width = total.min(ui.available_width());
            let sc = (width / total).clamp(0.5, 1.0);
            let mut cx = [0.0f32; 10];
            for i in 1..10 {
                cx[i] = cx[i - 1] + widths[i - 1] * sc;
            }
            let secs = then.as_ref().map(|t| t.0.round() as i64).unwrap_or(10);
            let chip_w = (92.0 * sc).max(64.0);
            let kd = 10f64.powi(inst.digits as i32);
            let mut drop_px = None;
            let (hr, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
            let change_title = format!("± {} S", secs);
            let cfd_title = format!("ON {}", inst.cfd);
            for (i, t) in ["PROFILE", "SOLD", "BOUGHT", change_title.as_str(), "BID SIZE", "PRICE", "ASK SIZE", change_title.as_str(), cfd_title.as_str(), "MY ORDERS"].into_iter().enumerate() {
                if widths[i] > 0.0 {
                    ui.painter().text(pos2(hr.left() + cx[i], hr.center().y), Align2::LEFT_CENTER, t, theme::mono(10.0), p.muted);
                }
            }
            let row_h = 19.0;
            let rows = (((ui.available_height() - 8.0) / row_h) as i64).clamp(8, 80);
            let top = mid + rows / 2;
            let max_depth = l.bids.range(top - rows..=top).chain(l.asks.range(top - rows..=top)).map(|x| *x.1).fold(1.0f64, f64::max);
            let max_traded = l.vap.range(top - rows..=top).map(|x| x.1 .0.max(x.1 .1)).fold(1.0f64, f64::max);
            let max_total = l.vap.range(top - rows..=top).map(|x| x.1 .0 + x.1 .1).fold(1.0f64, f64::max);
            // the price most was traded at, of everything since connecting
            let poc = l.vap.iter().max_by(|a, b| (a.1 .0 + a.1 .1).total_cmp(&(b.1 .0 + b.1 .1))).map(|x| *x.0);
            // a level counts as large from three times the usual (median) size of its side on screen
            let large_from = |side: &std::collections::BTreeMap<i64, f64>| {
                let mut v: Vec<f64> = side.range(top - rows..=top).map(|x| *x.1).filter(|x| *x > 0.0).collect();
                if v.len() < 6 {
                    return f64::INFINITY;
                }
                v.sort_by(|a, b| a.total_cmp(b));
                v[v.len() / 2] * 3.0
            };
            let (large_bid, large_ask) = (large_from(&l.bids), large_from(&l.asks));
            let max_change = then.as_ref().map(|(_, b0, a0)| {
                let mut m = 1.0f64;
                for k in top - rows..=top {
                    m = m.max((l.bids.get(&k).cloned().unwrap_or(0.0) - b0.get(&k).cloned().unwrap_or(0.0)).abs());
                    m = m.max((l.asks.get(&k).cloned().unwrap_or(0.0) - a0.get(&k).cloned().unwrap_or(0.0)).abs());
                }
                m
            });
            let last_k = (l.last / l.tick).round() as i64;
            for i in 0..rows {
                let k = top - i;
                let (r, resp) = ui.allocate_exact_size(vec2(width, row_h), Sense::click_and_drag());
                let y = r.center().y;
                let price = k as f64 * l.tick;
                // this row on the CFD scale, and half of the distance to the next row
                let exact = map.conv(price) - basis;
                let cp = (exact * kd).round() / kd;
                let half = (map.conv(price + l.tick) - map.conv(price)).abs() / 2.0;
                let pt = ui.painter();
                if k == last_k && l.last > 0.0 {
                    pt.rect_filled(r, 2.0, p.raised);
                }
                // a bar in column `c`, as long as the value is large; `mark`: a gold frame around it
                let bar = |c: usize, v: f64, max: f64, col: egui::Color32, mark: bool| {
                    if v > 0.0 && widths[c] > 0.0 {
                        let room = (widths[c] - 10.0) * sc;
                        let w = ((v / max).sqrt() as f32 * room).max(2.0);
                        let br = Rect::from_min_size(pos2(r.left() + cx[c], r.top() + 1.0), vec2(w, row_h - 2.0));
                        pt.rect_filled(br, 2.0, theme::mix(p.bg, col, if mark { 0.45 } else { 0.28 }));
                        if mark {
                            pt.rect_stroke(br, 2.0, Stroke::new(1.0, p.gold));
                        }
                        pt.text(pos2(r.left() + cx[c] + 4.0, y), Align2::LEFT_CENTER, fmt::size(v), theme::mono(11.0), p.text);
                    }
                };
                let (sold, bought) = l.vap.get(&k).cloned().unwrap_or((0.0, 0.0));
                bar(0, sold + bought, max_total, if Some(k) == poc { p.gold } else { p.muted }, false);
                bar(1, sold, max_traded, p.sell, false);
                bar(2, bought, max_traded, p.buy, false);
                let (bid_size, ask_size) = (l.bids.get(&k).cloned().unwrap_or(0.0), l.asks.get(&k).cloned().unwrap_or(0.0));
                bar(4, bid_size, max_depth, p.buy, bid_size >= large_bid);
                bar(6, ask_size, max_depth, p.sell, ask_size >= large_ask);
                // what was added to the level or taken away from it over the last seconds
                if let (Some((_, b0, a0)), Some(most)) = (&then, max_change) {
                    for (c, now, was) in [(3usize, bid_size, b0.get(&k).cloned().unwrap_or(0.0)), (7, ask_size, a0.get(&k).cloned().unwrap_or(0.0))] {
                        let d = now - was;
                        // a level the price has just traded through is not an order pulled
                        let inside = match (best_bid, best_ask) {
                            (Some(b), Some(a)) => k > b && k < a,
                            _ => false,
                        };
                        if d.abs() > 1e-9 && widths[c] > 0.0 && !inside {
                            let col = if d > 0.0 { p.accent } else { p.gold };
                            let w = ((d.abs() / most).sqrt() as f32 * (widths[c] - 10.0) * sc).max(2.0);
                            pt.rect_filled(Rect::from_min_size(pos2(r.left() + cx[c], r.top() + 1.0), vec2(w, row_h - 2.0)), 2.0, theme::mix(p.bg, col, 0.22));
                            pt.text(pos2(r.left() + cx[c] + 4.0, y), Align2::LEFT_CENTER, format!("{}{}", if d > 0.0 { "+" } else { "−" }, fmt::size(d.abs())), theme::mono(10.5), col);
                        }
                    }
                }
                let col = if Some(k) == best_bid { p.buy } else if Some(k) == best_ask { p.sell } else { p.text };
                pt.text(pos2(r.left() + cx[5], y), Align2::LEFT_CENTER, fmt::price(price, fd), theme::mono_bold(11.5), col);
                pt.text(pos2(r.left() + cx[8], y), Align2::LEFT_CENTER, fmt::price(map.conv(price) - basis, inst.digits), theme::mono(11.0), p.muted);
                // own waiting orders and positions at this price
                let mut chips: Vec<(Rect, PosKey)> = Vec::new();
                let mut x = r.left() + cx[9];
                let mut held_here = false;
                for (key, o) in orders.iter().filter(|(_, o)| o.price - exact >= -half && o.price - exact < half) {
                    held_here |= dragging.as_ref() == Some(key);
                    let c = Rect::from_min_size(pos2(x, r.top() + 1.0), vec2(chip_w, row_h - 2.0));
                    let col = if o.side == Side::Buy { p.buy } else { p.sell };
                    pt.rect_filled(c, 3.0, theme::mix(p.bg, col, if dragging.as_ref() == Some(key) { 0.2 } else { 0.5 }));
                    pt.text(pos2(c.left() + 5.0, y), Align2::LEFT_CENTER, format!("{} {} {:.2}", if o.side == Side::Buy { "B" } else { "S" }, if o.stop { "stp" } else { "lim" }, o.lots), theme::mono(10.0), p.text);
                    let (m, h) = (pos2(c.right() - 9.0, y), 3.0);
                    pt.line_segment([pos2(m.x - h, m.y - h), pos2(m.x + h, m.y + h)], Stroke::new(1.2, p.text));
                    pt.line_segment([pos2(m.x - h, m.y + h), pos2(m.x + h, m.y - h)], Stroke::new(1.2, p.text));
                    chips.push((c, key.clone()));
                    x += chip_w + 4.0;
                }
                for (_, ps) in positions.iter().filter(|(_, ps)| ps.entry - exact >= -half && ps.entry - exact < half) {
                    let c = Rect::from_min_size(pos2(x, r.top() + 1.0), vec2(chip_w, row_h - 2.0));
                    let col = if ps.side == Side::Buy { p.buy } else { p.sell };
                    pt.rect_stroke(c, 3.0, Stroke::new(1.0, col));
                    pt.text(pos2(c.left() + 5.0, y), Align2::LEFT_CENTER, format!("{} {:.2} open", if ps.side == Side::Buy { "B" } else { "S" }, ps.lots), theme::mono(10.0), col);
                    x += chip_w + 4.0;
                }
                let side_at = |q: egui::Pos2| {
                    let dx = q.x - r.left();
                    if dx >= cx[4] && dx < cx[5] {
                        Some(if map.inverse { Side::Sell } else { Side::Buy })
                    } else if dx >= cx[6] && dx < cx[7] {
                        Some(if map.inverse { Side::Buy } else { Side::Sell })
                    } else {
                        None
                    }
                };
                if let Some(q) = ui.input(|i| i.pointer.latest_pos()).filter(|q| r.contains(*q)) {
                    if dragging.is_some() {
                        // let go on its own row: the order stays where it is
                        if !held_here {
                            pt.rect_stroke(r, 2.0, Stroke::new(1.0, p.gold));
                            drop_px = Some(cp);
                        }
                    } else if let Some(side) = side_at(q).filter(|_| !chips.iter().any(|c| c.0.contains(q))) {
                        let (a, b) = if q.x - r.left() < cx[5] { (cx[4], cx[5]) } else { (cx[6], cx[7]) };
                        pt.rect_stroke(Rect::from_min_max(pos2(r.left() + a, r.top()), pos2(r.left() + b - 6.0, r.bottom())), 2.0, Stroke::new(1.0, if side == Side::Buy { p.buy } else { p.sell }));
                    }
                }
                if resp.drag_started() {
                    if let Some(q) = ui.input(|i| i.pointer.press_origin()) {
                        if let Some((_, key)) = chips.iter().find(|c| c.0.contains(q)) {
                            act = Some(DomAct::Grab(key.clone()));
                        }
                    }
                }
                if resp.clicked() {
                    if let Some(q) = resp.interact_pointer_pos() {
                        if let Some((c, key)) = chips.iter().find(|c| c.0.contains(q)) {
                            if q.x > c.right() - 18.0 {
                                act = Some(DomAct::Cancel(key.clone()));
                            }
                        } else if let Some(side) = side_at(q) {
                            act = Some(DomAct::Place(side, cp));
                        }
                    }
                }
            }
            if let Some(key) = dragging.clone().filter(|_| ui.input(|i| i.pointer.any_released())) {
                act = Some(match drop_px {
                    Some(px) if orders.iter().any(|o| o.0 == key) && basis_known => DomAct::Move(key, px),
                    _ => DomAct::Drop,
                });
            }
        });
        self.ticket.lots = lots;
        // one request to the broker at a time
        if live && self.exness.order_busy && matches!(act, Some(DomAct::Move(..)) | Some(DomAct::Cancel(_)) | Some(DomAct::Place(..))) {
            self.dom_drag = None;
            self.toast("Wait: the previous request to Exness is still being answered", true);
            return;
        }
        if !basis_known && matches!(act, Some(DomAct::Place(..))) {
            self.toast("Wait: the difference between the future and the CFD is not measured yet, so these prices are not exact", true);
            return;
        }
        match act {
            Some(DomAct::Grab(key)) => self.dom_drag = Some(key),
            Some(DomAct::Drop) => self.dom_drag = None,
            Some(DomAct::Move(key, px)) => {
                self.dom_drag = None;
                self.trade_move_order(key, px, bid, ask);
            }
            Some(DomAct::Cancel(key)) => self.trade_cancel(key),
            Some(DomAct::Place(side, px)) => self.dom_order(side, px),
            None => {}
        }
    }

    /// Time & sales: the future's prints, newest first, priced on the CFD scale.
    fn ui_tape(&mut self, ui: &mut Ui) {
        let p = *pal();
        let inst = self.inst().clone();
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, p.bg);
        egui::Frame::none().inner_margin(egui::Margin::symmetric(16.0, 12.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("{} tape", inst.cfd)).font(theme::display(16.0)).color(p.text));
                ui.label(egui::RichText::new(format!("{} · prices on the {} scale", self.futures_label(), inst.cfd)).font(theme::mono(11.0)).color(p.muted));
            });
            let full_tape = self.md.tape_from.is_some();
            let unknown = self.fut_live.get(&self.md.fut_symbol).map(|l| l.unknown_side).unwrap_or(0);
            let note = if self.md.trades.is_empty() && self.binance_here() {
                "Waiting for the first prints from Binance.".to_string()
            } else if self.md.trades.is_empty() && self.fut_src == crate::feeds::FutSource::Rithmic && self.rith.link.is_on() {
                "Connected to Rithmic — no prints yet for this contract since connecting.".to_string()
            } else if self.md.trades.is_empty() {
                "No prints yet. The tape needs Rithmic (live trades), Binance for bitcoin, or the Demo feed.".to_string()
            } else if unknown > 0 {
                format!("{} prints · {} more came without a buy / sell side and are counted in volume only", self.md.trades.len(), unknown)
            } else if full_tape {
                format!("{} prints", self.md.trades.len())
            } else {
                format!("{} large prints only — this feed has no full tape", self.md.trades.len())
            };
            ui.label(egui::RichText::new(note).size(11.5).color(if self.md.trades.is_empty() { p.gold } else { p.muted }));
            ui.add_space(4.0);
            // ---- what the tape shows
            let key = inst.cfd.to_string();
            let [mut min, mut big] = self.tape_set.get(&key).cloned().unwrap_or([0.0, 0.0]);
            let whole = self.md.trades.iter().rev().take(200).all(|t| t.size.fract() == 0.0);
            let (speed, dec) = if whole { (1.0, 0) } else { (0.01, 2) };
            ui.horizontal(|ui| {
                if ui.checkbox(&mut self.tape_merge, "One row an order").on_hover_text("An order that takes several prints (one side, one second, one after another) is shown as a single row with its whole size").changed() {
                    self.dirty = true;
                }
                ui.add_space(10.0);
                ui.label(egui::RichText::new("Show from").size(11.5).color(p.muted));
                let a = ui.add(egui::DragValue::new(&mut min).speed(speed).range(0.0..=1e9).fixed_decimals(dec)).on_hover_text("Rows smaller than this are hidden. 0 shows everything.").changed();
                ui.add_space(10.0);
                ui.label(egui::RichText::new("Large from").size(11.5).color(p.muted));
                let b = ui.add(egui::DragValue::new(&mut big).speed(speed).range(0.0..=1e9).fixed_decimals(dec)).on_hover_text("Rows of this size and more stand out. 0 lets the terminal choose: four times the average row on screen.").changed();
                if a || b {
                    self.tape_set.insert(key.clone(), [min, big]);
                    self.dirty = true;
                }
            });
            // ---- how fast it runs
            let last_t = self.md.trades.last().map(|t| t.t).unwrap_or(0);
            let wall = chrono::Utc::now().timestamp();
            // a live tape is measured against the clock (a quiet market reads zero), a read or
            // replayed one against its own last print
            let now = if self.replay.is_none() && wall - last_t < 120 { wall } else { last_t };
            let sp = tape_speed(&self.md.trades, now, 10, 300);
            if !self.md.trades.is_empty() && full_tape {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(620.0), 34.0), Sense::hover());
                let pt = ui.painter();
                let ratio = if sp.usual_volume > 0.0 { sp.volume / sp.usual_volume } else { 0.0 };
                let hot = if ratio >= 3.0 { p.gold } else if ratio >= 1.5 { p.text } else { p.muted };
                pt.text(pos2(r.left(), r.top() + 9.0), Align2::LEFT_CENTER, "SPEED", theme::mono(10.0), p.muted);
                let mut line = format!("{:.1} prints/s · {} vol/s", sp.prints, fmt::size((sp.volume * 100.0).round() / 100.0));
                if sp.usual_volume > 0.0 {
                    line.push_str(&format!(" · ×{:.1} of the last 5 min", ratio));
                }
                pt.text(pos2(r.left() + 50.0, r.top() + 9.0), Align2::LEFT_CENTER, line, theme::mono(11.5), hot);
                // the meter: full at three times the usual
                let bar = Rect::from_min_size(pos2(r.left(), r.top() + 23.0), vec2(180.0f32.min(r.width()), 5.0));
                pt.rect_filled(bar, 2.0, p.raised);
                pt.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * (ratio / 3.0).clamp(0.0, 1.0) as f32, bar.height())), 2.0, hot);
                // who is pushing: aggressive buys against sells in the same 10 s
                let (mut bought, mut sold) = (sp.bought, sp.sold);
                if self.md.map.inverse {
                    std::mem::swap(&mut bought, &mut sold);
                }
                if bought + sold > 0.0 {
                    let g = pt.layout_no_wrap(format!("10 s  buy {} · sell {}", fmt::size((bought * 100.0).round() / 100.0), fmt::size((sold * 100.0).round() / 100.0)), theme::mono(10.5), p.muted);
                    let x = bar.right() + 16.0;
                    let side = Rect::from_min_size(pos2(x + g.size().x + 10.0, bar.top()), vec2((r.right() - x - g.size().x - 10.0).clamp(0.0, 160.0), 5.0));
                    pt.galley(pos2(x, bar.center().y - g.size().y / 2.0), g, p.muted);
                    let cut = side.left() + side.width() * (bought / (bought + sold)) as f32;
                    pt.rect_filled(Rect::from_min_max(side.min, pos2(cut, side.bottom())), 2.0, p.buy);
                    pt.rect_filled(Rect::from_min_max(pos2(cut, side.top()), side.max), 2.0, p.sell);
                }
                // the meter falls by itself when nothing trades
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            }
            ui.add_space(4.0);
            let basis = self.basis.iter().rev().find(|b| b.is_finite()).cloned().unwrap_or(self.inst().typical_basis);
            let merge = self.tape_merge;
            let cols: &[f32] = if merge { &[0.0, 150.0, 250.0, 340.0, 400.0, 460.0] } else { &[0.0, 150.0, 250.0, 340.0] };
            let width = if merge { 620.0 } else { 520.0 };
            {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(width), 20.0), Sense::hover());
                let time_head = format!("TIME {}", fmt::tz_label().to_uppercase());
                for (x, t) in cols.iter().zip([time_head.as_str(), "PRICE", "SIZE", "SIDE", "PRINTS", "FROM PRICE"]) {
                    ui.painter().text(pos2(r.left() + x, r.center().y), Align2::LEFT_CENTER, t, theme::mono(10.0), p.muted);
                }
            }
            let rows = smart_tape(&self.md.trades, merge, min, 400, 60_000);
            if rows.is_empty() && !self.md.trades.is_empty() {
                ui.label(egui::RichText::new(format!("No row of {} or more among the last {} prints.", fmt::size(min), self.md.trades.len().min(60_000))).size(11.5).color(p.muted));
            }
            let max_size = rows.iter().map(|t| t.size).fold(1e-9f64, f64::max);
            let large = if big > 0.0 { big } else { 4.0 * rows.iter().map(|t| t.size).sum::<f64>() / rows.len().max(1) as f64 };
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for t in &rows {
                    let buy = t.buy != self.md.map.inverse;
                    let col = if buy { p.buy } else { p.sell };
                    let is_large = t.size >= large && large > 0.0;
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(width), 20.0), Sense::hover());
                    // size bar behind the row; a large row is filled whole
                    let w = if is_large { r.width() } else { (t.size / max_size).sqrt() as f32 * r.width() };
                    ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(w, r.height() - 1.0)), 2.0, theme::mix(p.bg, col, if is_large { 0.42 } else { 0.16 }));
                    let y = r.center().y;
                    let px = |v: f64| fmt::price(self.md.map.conv(v) - basis, inst.digits);
                    ui.painter().text(pos2(r.left() + cols[0] + 4.0, y), Align2::LEFT_CENTER, fmt::dt(t.t, "%d %b %H:%M:%S"), theme::mono(11.0), if is_large { p.text } else { p.muted });
                    ui.painter().text(pos2(r.left() + cols[1], y), Align2::LEFT_CENTER, px(t.last), theme::mono(11.5), p.text);
                    ui.painter().text(pos2(r.left() + cols[2], y), Align2::LEFT_CENTER, fmt::size(t.size), theme::mono(if is_large { 12.5 } else { 11.5 }), p.text);
                    ui.painter().text(pos2(r.left() + cols[3], y), Align2::LEFT_CENTER, if buy { "BUY" } else { "SELL" }, theme::mono(11.0), col);
                    if merge && t.n > 1 {
                        ui.painter().text(pos2(r.left() + cols[4], y), Align2::LEFT_CENTER, format!("×{}", t.n), theme::mono(11.0), p.muted);
                        if t.first != t.last {
                            ui.painter().text(pos2(r.left() + cols[5], y), Align2::LEFT_CENTER, px(t.first), theme::mono(11.0), p.muted);
                        }
                    }
                }
            });
        });
    }

    // ---------------------------------------------------------------- toolbar

    fn ui_toolbar(&mut self, ui: &mut Ui) {
        let p = *pal();
        if self.fullscreen {
            Self::drag_area(ui, "toolbar-drag");
        }
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // symbol
            let inst = self.inst().clone();
            let g = ui.painter().layout_no_wrap(inst.cfd.to_string(), theme::display(15.0), p.text);
            let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 44.0, 30.0), Sense::click());
            ui.painter().rect(r, theme::R_MD, if resp.hovered() { p.raised } else { p.bg }, Stroke::new(1.0, p.line));
            icons::draw(ui.painter(), pos2(r.left() + 15.0, r.center().y), 12.0, Icon::Search, p.muted);
            ui.painter().galley(pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0), g, p.text);
            if resp.on_hover_text("Search symbol — or just start typing").clicked() {
                self.search_open = true;
                self.search_q.clear();
                self.search_focus = true;
            }
            ui.add_space(6.0);
            self.ui_tf_button(ui);
            vsep(ui);
            self.ui_type_button(ui);
            vsep(ui);
            let n = self.actives.len() + self.opts.sessions as usize;
            let label = if n > 0 { format!("Indicators · {}", n) } else { "Indicators".to_string() };
            if menu_button(ui, Some(Icon::Indicators), &label, self.ind_dialog, false).on_hover_text("Add and remove indicators, keep the ones you use as buttons here, save sets of them").clicked() {
                self.ind_dialog = !self.ind_dialog;
            }
            self.ui_premium_button(ui);
            // the indicators the person keeps one click away
            let right = 270.0 + if self.panes.len() > 1 { 55.0 } else { 0.0 } + if self.fullscreen { 105.0 } else { 0.0 };
            for id in self.ind_pins.clone() {
                // a narrow window keeps room for the buttons at the right
                if ui.available_width() < right + 60.0 {
                    break;
                }
                let Some(d) = ind::DEFS.iter().find(|d| d.id == id) else { continue };
                let on = self.actives.iter().any(|a| a.id == d.id);
                if text_button(ui, &pin_label(d), on, true).on_hover_text(d.name).clicked() {
                    self.toggle_indicator(d.id);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if self.fullscreen {
                    Self::window_controls(ui);
                    ui.add_space(6.0);
                }
                if primary_button(ui, "Trade", p.accent, 76.0).clicked() {
                    self.dock = if self.dock == Some(Dock::Trade) && !self.fullscreen { None } else { Some(Dock::Trade) };
                    self.fullscreen = false;
                }
                ui.add_space(4.0);
                if icon_button(ui, Icon::Settings, self.settings.is_some(), "Settings: time zone, data sources, trading, notifications").clicked() {
                    self.settings = if self.settings.is_some() { None } else { Some(0) };
                }
                self.ui_alerts_button(ui);
                if self.panes.len() > 1 && text_button(ui, "MAX", self.pane_max, true).on_hover_text("Show the active chart alone, and back (Alt+Enter)").clicked() {
                    self.pane_max = !self.pane_max;
                }
                self.ui_layout_button(ui);
                if text_button(ui, "REPLAY", self.replay.is_some(), true).on_hover_text("Play the loaded history again, bar by bar (paper trading works on it)").clicked() {
                    if self.replay.is_some() {
                        self.replay_stop();
                    } else {
                        self.replay_start();
                    }
                }
            });
        });
    }

    fn set_chart_type(&mut self, ct: ChartType) {
        if self.chart_type == ct {
            return;
        }
        let fp_change = ct == ChartType::Footprint || self.chart_type == ChartType::Footprint;
        self.chart_type = ct;
        if ct == ChartType::Footprint {
            self.bar_w = self.bar_w.max(56.0);
        } else if fp_change {
            self.bar_w = 9.0;
        }
        if fp_change {
            self.rebuild(false);
        }
    }

    /// The timeframe: one button with the list, then the timeframes the person pinned.
    fn ui_tf_button(&mut self, ui: &mut Ui) {
        use crate::data::BarMode;
        let kind = self.bar_mode.kind();
        let label = if kind == 0 { self.tf.label().to_string() } else { format!("{} · {}", self.tf.label(), BarMode::NAMES[kind]) };
        let resp = menu_button(ui, None, &label, false, true).on_hover_text("Timeframe, and what closes a bar: time, range, volume, ticks or Renko");
        let id = ui.make_persistent_id("tfmenu");
        if self.shot_open.as_deref() == Some("tf") {
            ui.memory_mut(|m| m.open_popup(id));
        }
        if resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        let (mut pick_tf, mut pick_mode) = (None, None);
        egui::popup::popup_below_widget(ui, id, &resp, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
            ui.set_width(230.0);
            let p = *pal();
            label_caps(ui, "Timeframe");
            for tf in Timeframe::ALL {
                let (r, row) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                let sel = tf == self.tf;
                if sel {
                    ui.painter().rect_filled(r, theme::R_SM, theme::mix(p.surface, p.accent, 0.16));
                } else if row.hovered() {
                    ui.painter().rect_filled(r, theme::R_SM, p.raised);
                }
                ui.painter().text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, tf.label(), theme::mono(12.0), if sel { p.accent } else { p.text });
                let pinned = self.tf_pins.contains(&tf);
                let pr = Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), vec2(22.0, 22.0));
                if pin_mark(ui, pr, ui.id().with(("tfpin", tf.label())), pinned).clicked() {
                    self.tf_pins = Timeframe::ALL.into_iter().filter(|t| self.tf_pins.contains(t) != (*t == tf)).collect();
                } else if row.clicked() {
                    pick_tf = Some(tf);
                }
            }
            ui.add_space(4.0);
            ui.separator();
            label_caps(ui, "A bar closes by");
            pick_mode = self.bar_mode_body(ui);
        });
        if let Some(tf) = pick_tf {
            self.set_tf(tf);
            ui.memory_mut(|m| m.close_popup());
        }
        if let Some(m) = pick_mode {
            self.set_bar_mode(m);
        }
        for tf in self.tf_pins.clone() {
            if text_button(ui, tf.label(), self.tf == tf, true).clicked() {
                self.set_tf(tf);
            }
        }
    }

    /// The chart type: one button with the list; the footprint's own choices sit in the same list.
    /// The premium indicators one click away: a list that stays open while they are switched.
    fn ui_premium_button(&mut self, ui: &mut Ui) {
        let p = *pal();
        let on = ind::PREMIUM_SET.iter().filter(|id| self.actives.iter().any(|a| a.id == **id)).count();
        let label = if on > 0 { format!("Premium · {}", on) } else { "Premium".to_string() };
        let resp = menu_button(ui, None, &label, on > 0, true).on_hover_text("Premium indicators: click one to put it on the chart, click again to take it off");
        let id = ui.make_persistent_id("premiummenu");
        if self.shot_open.as_deref() == Some("premium") {
            ui.memory_mut(|m| m.open_popup(id));
        }
        if resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        let mut toggle: Option<&'static str> = None;
        let mut all = false;
        egui::popup::popup_below_widget(ui, id, &resp, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
            ui.set_width(300.0);
            label_caps(ui, "Premium indicators");
            for pid in ind::PREMIUM_SET {
                let d = ind::def(pid);
                let is_on = self.actives.iter().any(|a| a.id == d.id);
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                if r.hovered() {
                    ui.painter().rect_filled(rect, theme::R_SM, p.raised);
                }
                // a switch mark, then the name
                let c = pos2(rect.left() + 14.0, rect.center().y);
                ui.painter().circle(c, 5.5, if is_on { p.accent } else { Color32::TRANSPARENT }, Stroke::new(1.2, if is_on { p.accent } else { p.muted }));
                ui.painter().text(pos2(rect.left() + 30.0, rect.center().y), Align2::LEFT_CENTER, d.name, theme::body(13.0), if is_on { p.text } else { p.muted });
                if is_on {
                    ui.painter().text(pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, "on", theme::mono(10.5), p.accent);
                }
                if r.clicked() {
                    toggle = Some(d.id);
                }
            }
            ui.add_space(4.0);
            ui.separator();
            if menu_row(ui, None, if on == ind::PREMIUM_SET.len() { "Turn all off" } else { "Turn all on" }, false).clicked() {
                all = true;
            }
        });
        if let Some(id) = toggle {
            self.toggle_indicator(id);
        }
        if all {
            self.toggle_premium_set();
        }
    }

    fn ui_type_button(&mut self, ui: &mut Ui) {
        let icon_of = |ct: ChartType| match ct {
            ChartType::Candles => Icon::Candles,
            ChartType::Bars => Icon::Bars,
            ChartType::Line => Icon::Line,
            ChartType::Heikin => Icon::Heikin,
            ChartType::Footprint => Icon::Footprint,
        };
        let resp = menu_button(ui, Some(icon_of(self.chart_type)), self.chart_type.label(), false, true).on_hover_text("Chart type");
        let id = ui.make_persistent_id("typemenu");
        if self.shot_open.as_deref() == Some("type") {
            ui.memory_mut(|m| m.open_popup(id));
        }
        if resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        let mut pick = None;
        let mut done = false;
        egui::popup::popup_below_widget(ui, id, &resp, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
            ui.set_width(200.0);
            for ct in ChartType::ALL {
                if menu_row(ui, Some(icon_of(ct)), ct.label(), ct == self.chart_type).clicked() {
                    pick = Some(ct);
                }
            }
            if self.chart_type == ChartType::Footprint {
                ui.add_space(4.0);
                ui.separator();
                label_caps(ui, "The footprint shows");
                let modes = crate::app::FP_MODES;
                for k in 0..modes.len() {
                    if menu_row(ui, None, modes[k], self.fp.mode.min(modes.len() - 1) == k).clicked() {
                        self.fp.mode = k;
                    }
                }
                ui.add_space(4.0);
                if ui.button("Footprint settings").clicked() {
                    self.fp_open = true;
                    done = true;
                }
            }
        });
        if let Some(ct) = pick {
            self.set_chart_type(ct);
            done = done || ct != ChartType::Footprint;
        }
        if done {
            ui.memory_mut(|m| m.close_popup());
        }
    }

    /// The bell: every alert there is, in one list.
    fn ui_alerts_button(&mut self, ui: &mut Ui) {
        let count = self.alerts.len() + self.drawings.iter().filter(|d| d.alert).count() + self.ind_alerts.len();
        let resp = icon_button(ui, Icon::Bell, self.alert_arm, "Alerts: on a price, on a line, on an indicator");
        if count > 0 {
            ui.painter().circle_filled(resp.rect.right_top() + vec2(-7.0, 7.0), 3.0, pal().accent);
        }
        let id = ui.make_persistent_id("alertmenu");
        if self.shot_open.as_deref() == Some("alerts") {
            ui.memory_mut(|m| m.open_popup(id));
        }
        if resp.clicked() {
            if self.alert_arm {
                self.alert_arm = false;
            } else {
                ui.memory_mut(|m| m.toggle_popup(id));
            }
        }
        let mut done = false;
        egui::popup::popup_below_widget(ui, id, &resp, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
            ui.set_width(300.0);
            let p = *pal();
            ui.horizontal(|ui| {
                label_caps(ui, "Alerts");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("New on a price").on_hover_text("Then click the chart at the price. A right-click on the chart does the same in one step.").clicked() {
                        self.alert_arm = true;
                        done = true;
                    }
                });
            });
            ui.add_space(4.0);
            let digits_of = |app: &App, sym: &str| app.insts.iter().find(|i| i.cfd == sym).map(|i| i.digits).unwrap_or(2);
            // (kind, place in its list, symbol, what it waits for, switched on)
            let mut rows: Vec<(u8, usize, String, String, bool)> = Vec::new();
            for (k, a) in self.alerts.iter().enumerate() {
                rows.push((0, k, a.sym.clone(), format!("price {} {}", if a.above { "rises to" } else { "falls to" }, fmt::price(a.price, digits_of(self, &a.sym))), a.on));
            }
            for (k, d) in self.drawings.iter().enumerate().filter(|(_, d)| d.alert) {
                let at = if d.tool == Tool::HLine { format!(" at {}", fmt::price(d.a.1, digits_of(self, &d.sym))) } else { String::new() };
                rows.push((1, k, d.sym.clone(), format!("price crosses the {}{}", d.tool_name().to_lowercase(), at), !d.alert_paused));
            }
            for (k, a) in self.ind_alerts.iter().enumerate() {
                let name = ind::DEFS.iter().find(|d| d.id == a.1).map(|d| d.name).unwrap_or("indicator");
                rows.push((2, k, a.0.clone(), format!("{} gives a signal", name), a.2 != crate::app::IND_ALERT_OFF));
            }
            // one change a frame, so the places stay right
            let mut change: Option<(u8, usize, bool)> = None;
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (kind, k, sym, what, on) in rows.iter() {
                    ui.horizontal(|ui| {
                        let mut now_on = *on;
                        if ui.checkbox(&mut now_on, "").on_hover_text(if *on { "Switched on. Untick to keep the alert but make it wait." } else { "Switched off: it does not fire. Tick to switch it on." }).changed() {
                            change = Some((*kind, *k, false));
                        }
                        ui.label(egui::RichText::new(sym).font(theme::bold(12.0)).color(if *on { p.text } else { p.muted }));
                        ui.add(egui::Label::new(egui::RichText::new(what).font(theme::mono(11.0)).color(p.muted)).truncate());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(ui, Icon::Close, false, "Remove this alert").clicked() {
                                change = Some((*kind, *k, true));
                            }
                        });
                    });
                }
            });
            match change {
                Some((0, k, true)) => {
                    self.alerts.remove(k);
                }
                Some((0, k, false)) => self.alerts[k].on = !self.alerts[k].on,
                Some((1, k, true)) => {
                    self.drawings[k].alert = false;
                    self.drawings[k].alert_paused = false;
                }
                Some((1, k, false)) => {
                    let d = &mut self.drawings[k];
                    d.alert_paused = !d.alert_paused;
                    // switched on again, it starts from the side the price is on now
                    d.alert_side = None;
                }
                Some((_, k, true)) => {
                    self.ind_alerts.remove(k);
                }
                Some((_, k, false)) => self.ind_alerts[k].2 = if self.ind_alerts[k].2 == crate::app::IND_ALERT_OFF { 0 } else { crate::app::IND_ALERT_OFF },
                None => {}
            }
            if count == 0 {
                ui.label(egui::RichText::new("No alerts yet. Right-click the chart for an alert on a price. An alert on a line or on an indicator is switched on in its own settings (double-click the line, or the gear next to the indicator's name).").size(11.5).color(p.muted));
            }
            ui.add_space(4.0);
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(if self.tg.on { "Telegram: on" } else { "Telegram: off" }).size(11.5).color(p.muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Notification settings").clicked() {
                        self.settings = Some(3);
                        done = true;
                    }
                });
            });
        });
        if done {
            ui.memory_mut(|m| m.close_popup());
        }
    }

    /// The menu of a right-click on the chart: what can be done at that price and bar.
    pub fn ui_chart_menu(&mut self, ui: &mut Ui, pt: (f64, f64)) {
        use crate::trade::Side;
        let inst = self.inst().clone();
        let px = fmt::price(pt.1, inst.digits);
        ui.set_min_width(240.0);
        if !self.md.cfd.is_empty() {
            let (bid, ask) = self.bid_ask();
            let above = pt.1 > (bid + ask) / 2.0;
            for side in [Side::Buy, Side::Sell] {
                // above the market a buy waits as a stop and a sell as a limit; below, the other way
                let stop = (side == Side::Buy) == above;
                if ui.button(format!("{} at {}", crate::trade::order_label(side, stop), px)).on_hover_text("A waiting order with the volume, stop, target and exit template of the Trade panel. On the Exness account it is shown for confirmation first.").clicked() {
                    self.dom_order(side, pt.1);
                    ui.close_menu();
                }
            }
            ui.separator();
        }
        if ui.button(format!("Alert at {}", px)).clicked() {
            self.add_alert(pt.1);
            ui.close_menu();
        }
        if ui.button(format!("Level at {}", px)).clicked() {
            let dr = self.new_drawing(inst.cfd, Tool::HLine, pt, pt);
            self.drawings.push(dr);
            ui.close_menu();
        }
        if ui.button("Anchored VWAP from this bar").clicked() {
            let dr = self.new_drawing(inst.cfd, Tool::Avwap, pt, pt);
            self.drawings.push(dr);
            ui.close_menu();
        }
        if ui.button(if self.replay.is_some() { "Replay: go to this bar" } else { "Replay from this bar" }).on_hover_text("Plays the loaded history again from here, bar by bar. Paper trading works on it.").clicked() {
            if self.replay.is_some() {
                self.replay_goto_time(pt.0 as i64);
            } else {
                self.replay_start_from(Some(pt.0 as i64));
            }
            ui.close_menu();
        }
        ui.separator();
        ui.checkbox(&mut self.opts.sessions, "Trading sessions");
        ui.checkbox(&mut self.news_marks, "News marks");
        ui.separator();
        if ui.button("Reset the view").clicked() {
            self.right_edge = self.md.cfd.len() as f64 + 6.0;
            self.bar_w = if self.chart_type == ChartType::Footprint { 56.0 } else { 9.0 };
            self.auto_y = true;
            ui.close_menu();
        }
        if ui.button("Save a screenshot").clicked() {
            self.want_shot = true;
            ui.close_menu();
        }
        if ui.button(if self.fullscreen { "Show the panels (F11)" } else { "Chart only (F11)" }).clicked() {
            self.fullscreen = !self.fullscreen;
            ui.close_menu();
        }
    }

    // ---------------------------------------------------------------- settings

    /// Everything that is set once and then left alone, in one window.
    fn ui_settings(&mut self, ctx: &egui::Context, sec: usize) {
        let p = *pal();
        let mut close = false;
        let mut go = sec;
        egui::Window::new("settings").title_bar(false).resizable(false).collapsible(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).frame(Self::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(720.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Settings").font(theme::display(18.0)).color(p.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, false, "Close (Esc)").clicked() {
                        close = true;
                    }
                });
            });
            ui.add_space(8.0);
            let tall = (ctx.screen_rect().height() - 170.0).clamp(300.0, 520.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(160.0);
                    for (k, name) in ["General", "Data sources", "Trading", "Notifications"].into_iter().enumerate() {
                        if menu_row(ui, None, name, k == sec).clicked() {
                            go = k;
                        }
                    }
                });
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.set_width(540.0);
                    egui::ScrollArea::vertical().id_salt(("settings", sec)).max_height(tall).auto_shrink([false, false]).show(ui, |ui| {
                        ui.set_width(522.0);
                        match sec {
                            0 => self.ui_settings_general(ui),
                            1 => self.ui_connect(ui),
                            2 => {
                                label_caps(ui, "Orders on the Exness account");
                                ui.add_space(4.0);
                                ui.checkbox(&mut self.ticket.confirm_orders, "Ask before a new order or a close").on_hover_text("Off: one click sends it. Moving a stop, a target or a waiting order on the chart never asks.");
                                ui.add_space(16.0);
                                label_caps(ui, "Risk limits");
                                ui.add_space(4.0);
                                self.ui_risk_settings(ui);
                                ui.add_space(16.0);
                                label_caps(ui, "Hotkeys");
                                ui.add_space(4.0);
                                self.ui_hotkey_settings(ui);
                                ui.add_space(16.0);
                                label_caps(ui, "Exit templates");
                                ui.add_space(4.0);
                                self.ui_exit_tpl_settings(ui);
                            }
                            _ => {
                                label_caps(ui, "Telegram");
                                ui.add_space(4.0);
                                self.ui_telegram(ui);
                                ui.add_space(10.0);
                                ui.label(egui::RichText::new("A fired alert always gives a sound, a note on the chart and a flash in the taskbar. Telegram is on top of that.").size(11.5).color(p.muted));
                            }
                        }
                    });
                });
            });
        });
        // (a button inside may have closed the window already)
        if self.settings.is_some() {
            self.settings = if close { None } else { Some(go) };
        }
    }

    fn ui_settings_general(&mut self, ui: &mut Ui) {
        let p = *pal();
        label_caps(ui, "Look");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Theme").color(p.muted));
            for (light, name) in [(false, "Dark"), (true, "Light")] {
                if ui.selectable_label(self.light == light, name).clicked() && self.light != light {
                    let ctx = ui.ctx().clone();
                    self.set_theme(&ctx, light);
                }
            }
        });
        ui.add_space(16.0);
        label_caps(ui, "Time zone");
        ui.add_space(4.0);
        let shown = if fmt::tz() == 0 { "UTC (exchange time)".to_string() } else if fmt::tz() == fmt::TZ_LOCAL { format!("This computer's clock · {}", fmt::tz_label()) } else { fmt::tz_name(fmt::tz()) };
        let mut pick = None;
        egui::ComboBox::from_id_salt("tz-set").selected_text(shown).width(280.0).show_ui(ui, |ui| {
            for v in [0, fmt::TZ_LOCAL] {
                let name = if v == 0 { "UTC (exchange time)".to_string() } else { "This computer's clock".to_string() };
                if ui.selectable_label(fmt::tz() == v, name).clicked() {
                    pick = Some(v);
                }
            }
            ui.separator();
            for m in [-600, -480, -420, -360, -300, -240, -180, 60, 120, 180, 210, 240, 300, 330, 360, 420, 480, 540, 600, 720] {
                if ui.selectable_label(fmt::tz() == m, fmt::tz_name(m)).clicked() {
                    pick = Some(m);
                }
            }
        });
        if let Some(v) = pick {
            fmt::set_tz(v);
            self.dirty = true;
        }
        ui.label(egui::RichText::new("Every time on screen is shown in it: the charts, the tape, the calendar, and the day of the risk limits. A click on the clock at the bottom right opens the same list.").size(11.5).color(p.muted));
        ui.add_space(16.0);
        label_caps(ui, "Trading sessions on the chart");
        ui.add_space(4.0);
        ui.checkbox(&mut self.opts.sessions, "Show the sessions as boxes on the active chart (up to 1 hour)");
        let now = chrono::Utc::now().timestamp();
        for k in 0..4 {
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                if ui.checkbox(&mut self.sess_on[k], crate::sessions::NAMES[k]).changed() && self.sess_on[k] {
                    self.opts.sessions = true;
                }
                let (open, close) = crate::sessions::hours_utc(k, now);
                ui.label(egui::RichText::new(format!("{} – {}", fmt::dt(open, "%H:%M"), fmt::dt(close, "%H:%M"))).font(theme::mono(11.0)).color(p.muted));
            });
        }
        ui.label(egui::RichText::new(format!("Each chart shows the sessions or not by itself (its list at the top left, or a right-click on it); which of the four are drawn is the same everywhere. Hours in {}: each centre's own 8–9 to 17–18, with its daylight saving.", fmt::tz_label())).size(11.5).color(p.muted));
        ui.add_space(16.0);
        label_caps(ui, "Economic calendar");
        ui.add_space(4.0);
        ui.checkbox(&mut self.news_marks, "Mark the news on the chart");
        ui.add_space(16.0);
        label_caps(ui, "Window");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Save a screenshot").clicked() {
                self.want_shot = true;
                self.settings = None;
            }
            if ui.button("Chart only (F11)").clicked() {
                self.fullscreen = true;
                self.settings = None;
            }
            if ui.button("About").clicked() {
                self.about = true;
            }
        });
    }

    // ---------------------------------------------------------------- left tool rail

    fn ui_tools(&mut self, ui: &mut Ui) {
        let p = *pal();
        // a low window scrolls the rail instead of cutting its last buttons off
        egui::ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            self.ui_tools_inner(ui, p);
        });
    }

    fn ui_tools_inner(&mut self, ui: &mut Ui, p: theme::Palette) {
        // one button a kind of drawing; a click opens the tools of that kind by name
        let groups: [(&str, &[(Tool, Icon, &str)]); 5] = [
            ("Lines", &[(Tool::Trend, Icon::Trend, "Trend line"), (Tool::Ray, Icon::Ray, "Ray"), (Tool::HLine, Icon::HLine, "Horizontal level"), (Tool::VLine, Icon::VLine, "Vertical line")]),
            ("Zones and measuring", &[(Tool::Rect, Icon::Rect, "Zone"), (Tool::Fib, Icon::Fib, "Fibonacci retracement"), (Tool::Measure, Icon::Measure, "Measure")]),
            ("Planned trade", &[(Tool::Long, Icon::Long, "Long position"), (Tool::Short, Icon::Short, "Short position")]),
            ("Volume", &[(Tool::VolRange, Icon::VolRange, "Volume profile of a range"), (Tool::Avwap, Icon::Avwap, "Anchored VWAP")]),
            ("Note", &[(Tool::Text, Icon::Text, "Note")]),
        ];
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(6.0);
            if icon_button(ui, Icon::Cursor, self.tool == Tool::Cursor, "Pointer: pan, select, move (Esc)").clicked() {
                self.tool = Tool::Cursor;
                self.drag_from = None;
            }
            for (g, (name, tools)) in groups.iter().enumerate() {
                // the button wears the tool of its kind that was used last
                let mem = egui::Id::new(("tool-last", g));
                let active = tools.iter().position(|t| t.0 == self.tool);
                let last: usize = active.unwrap_or_else(|| ui.data(|d| d.get_temp(mem)).unwrap_or(0)).min(tools.len() - 1);
                let resp = icon_button(ui, tools[last].1, active.is_some(), name);
                if tools.len() == 1 {
                    if resp.clicked() {
                        self.tool = tools[0].0;
                        self.drag_from = None;
                    }
                    continue;
                }
                // a small corner mark: there is a list behind the button
                let c = resp.rect.right_bottom() + vec2(-5.0, -5.0);
                ui.painter().add(egui::Shape::convex_polygon(vec![c, c + vec2(-4.0, 0.0), c + vec2(0.0, -4.0)], p.muted, Stroke::NONE));
                let id = egui::Id::new(("tool-group", g));
                if g == 0 && self.shot_open.as_deref() == Some("tools") {
                    ui.memory_mut(|m| m.open_popup(id));
                }
                if resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(id));
                }
                let mut pick = None;
                side_popup(ui, id, &resp, |ui| {
                    ui.set_width(220.0);
                    label_caps(ui, name);
                    for (k, t) in tools.iter().enumerate() {
                        if menu_row(ui, Some(t.1), t.2, self.tool == t.0).clicked() {
                            pick = Some(k);
                        }
                    }
                });
                if let Some(k) = pick {
                    self.tool = tools[k].0;
                    self.drag_from = None;
                    ui.data_mut(|d| d.insert_temp(mem, k));
                    ui.memory_mut(|m| m.close_popup());
                }
            }
            let (r, _) = ui.allocate_exact_size(vec2(28.0, 9.0), Sense::hover());
            ui.painter().line_segment([r.left_center(), r.right_center()], Stroke::new(1.0, p.line));
            // how drawings behave: three switches behind one button, lit while any of them is on
            let any = self.magnet || self.lock_draw || self.hide_draw;
            let resp = icon_button(ui, if self.hide_draw { Icon::EyeOff } else { Icon::Magnet }, any, "Drawings: magnet, lock, hide");
            let id = egui::Id::new("draw-options");
            if resp.clicked() {
                ui.memory_mut(|m| m.toggle_popup(id));
            }
            side_popup(ui, id, &resp, |ui| {
                ui.set_width(250.0);
                label_caps(ui, "Drawings");
                ui.checkbox(&mut self.magnet, "Magnet: snap to open, high, low, close");
                ui.checkbox(&mut self.lock_draw, "Lock: drawings cannot be moved");
                ui.checkbox(&mut self.hide_draw, "Hide all drawings");
            });
            let sym = self.inst().cfd;
            let count = self.drawings.iter().filter(|d| d.sym == sym).count();
            if icon_button(ui, Icon::Trash, false, &format!("Remove the {} drawings on {}", count, sym)).clicked() {
                if self.lock_draw {
                    self.toast("Drawings are locked", true);
                } else {
                    self.drawings.retain(|d| d.sym != sym);
                    // clears what every chart of the window had selected
                    self.delete_drawing(usize::MAX);
                }
            }
        });
    }

    // ---------------------------------------------------------------- right dock rail

    fn ui_dock_rail(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(6.0);
            for (d, icon, tip) in [(Dock::Watch, Icon::List, "Watchlist"), (Dock::Trade, Icon::Trade, "Trade"), (Dock::Options, Icon::Gamma, "Options: gamma and GEX")] {
                if icon_button(ui, icon, self.dock == Some(d), tip).clicked() {
                    self.dock = if self.dock == Some(d) { None } else { Some(d) };
                }
            }
            let (r, _) = ui.allocate_exact_size(vec2(28.0, 9.0), Sense::hover());
            ui.painter().line_segment([r.left_center(), r.right_center()], Stroke::new(1.0, pal().line));
            if icon_button(ui, Icon::Calendar, self.news_open, "Economic calendar: the events of the week that move this instrument").clicked() {
                self.news_open = !self.news_open;
            }
            if icon_button(ui, Icon::Journal, self.journal_open, "Journal: closed trades of the paper account and what they add up to").clicked() {
                self.journal_open = !self.journal_open;
            }
        });
    }

    // ---------------------------------------------------------------- status bar

    fn ui_status(&mut self, ui: &mut Ui) {
        let p = *pal();
        let inst = self.inst().clone();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let mono = |s: String, c: Color32| egui::RichText::new(s).font(theme::mono(11.0)).color(c);
            // what the future did in the bar that is forming, in plain numbers
            if let Some(f) = self.aligned.last().cloned().flatten().or_else(|| self.aligned.iter().rev().flatten().next().cloned()) {
                // a small bar of a fractional market (bitcoin) keeps its decimals instead of showing 0
                let dec = if f.v.abs() < 100.0 && f.v.fract() != 0.0 { 2 } else { 0 };
                ui.label(mono(format!("bar VOL {:.*}", dec, f.v), p.text)).on_hover_text("Contracts traded in the latest bar that has futures data.");
                ui.label(mono(format!("Δ {}", fmt::signed(f.delta, dec)), if f.delta >= 0.0 { p.buy } else { p.sell }));
            }
            // what the futures layer is mapped from, and by how much
            if let Some((_, now, used)) = self.basis_now() {
                let d = inst.digits;
                ui.label(mono(format!("{} on {}", self.md.fut_symbol, inst.cfd), p.text)).on_hover_text("Futures data is moved onto the CFD price scale by this basis (rolling median of futures − CFD).");
                ui.label(mono(format!("basis {}", fmt::signed(used, d)), p.accent));
                ui.label(mono(format!("now {}", fmt::signed(now, d)), p.muted));
                if inst.inverse {
                    ui.label(mono("1/x".into(), p.gold)).on_hover_text(format!("{} is quoted the other way round: prices are inverted and buy / sell volume swapped.", inst.fut_root));
                }
                if !self.md.fut_delta_real {
                    ui.label(mono("Δ est.".into(), p.gold)).on_hover_text("This futures feed has no bid / ask volume: delta is estimated from bar closes. Rithmic gives real delta.");
                }
            } else if let Some(e) = &self.fut_err {
                ui.label(mono(format!("futures: {}", e), p.sell));
            } else if self.fut_loading {
                ui.label(mono(format!("loading {} futures…", inst.fut_root), p.gold));
            }
            if self.md.cfd_estimated {
                ui.label(mono("CFD price estimated from futures".into(), p.gold)).on_hover_text(self.cfd_err.clone().unwrap_or_default());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let now = chrono::Utc::now();
                // the clock: click it to choose the time zone every time on screen is shown in
                let clock = ui.add(egui::Label::new(mono(format!("{} {}", fmt::dt(now.timestamp(), "%H:%M:%S"), fmt::tz_label()), p.text)).selectable(false).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Time zone of the charts, the tape and the calendar: click to change");
                let id = ui.make_persistent_id("tzmenu");
                if clock.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(id));
                }
                egui::popup::popup_above_or_below_widget(ui, id, &clock, egui::AboveOrBelow::Above, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                    ui.set_min_width(170.0);
                    label_caps(ui, "Time zone");
                    let mut pick = None;
                    for v in [0, fmt::TZ_LOCAL] {
                        let name = if v == 0 { "UTC (exchange time)".to_string() } else { "This computer's clock".to_string() };
                        if ui.selectable_label(fmt::tz() == v, name).clicked() {
                            pick = Some(v);
                        }
                    }
                    ui.separator();
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for m in [-600, -480, -420, -360, -300, -240, -180, 60, 120, 180, 210, 240, 300, 330, 360, 420, 480, 540, 600, 720] {
                            if ui.selectable_label(fmt::tz() == m, fmt::tz_name(m)).clicked() {
                                pick = Some(m);
                            }
                        }
                    });
                    if let Some(v) = pick {
                        fmt::set_tz(v);
                        self.dirty = true;
                        ui.memory_mut(|m| m.close_popup());
                    }
                });
                let open = crate::data::market_open_for(self.inst(), now.timestamp());
                ui.label(mono(if open { "market open".into() } else { "market closed".into() }, if open { p.accent } else { p.muted }));
                ui.label(mono(format!("{} bars", self.md.cfd.len()), p.muted));
            });
        });
    }

    fn ui_toast(&mut self, ctx: &egui::Context) {
        let Some((msg, at, bad)) = self.toast.clone() else { return };
        if at.elapsed().as_secs_f32() > 6.0 {
            self.toast = None;
            return;
        }
        let p = *pal();
        egui::Area::new(egui::Id::new("toast")).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -44.0)).order(egui::Order::Tooltip).show(ctx, |ui| {
            egui::Frame::none().fill(p.raised).stroke(Stroke::new(1.0, if bad { p.sell } else { p.line })).rounding(theme::R_MD).inner_margin(egui::Margin::symmetric(14.0, 8.0)).show(ui, |ui| {
                ui.set_max_width(560.0);
                ui.label(egui::RichText::new(msg).size(12.5).color(p.text));
            });
        });
    }

    // ---------------------------------------------------------------- dialogs

    fn dialog_frame(ctx: &egui::Context) -> egui::Frame {
        let p = pal();
        egui::Frame::window(&ctx.style()).fill(p.surface).stroke(Stroke::new(1.0, p.line)).rounding(theme::R_LG).inner_margin(theme::S4)
    }

    fn ui_search(&mut self, ctx: &egui::Context) {
        let p = *pal();
        let mut pick = None;
        let mut close = false;
        egui::Window::new("search").title_bar(false).resizable(false).collapsible(false).anchor(Align2::CENTER_TOP, vec2(0.0, 90.0)).frame(Self::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(440.0);
            let resp = ui.add(egui::TextEdit::singleline(&mut self.search_q).hint_text("Symbol or name").font(theme::mono(14.0)).desired_width(f32::INFINITY).margin(vec2(10.0, 8.0)));
            if self.search_focus {
                resp.request_focus();
                self.search_focus = false;
                // put the caret after what was already typed
                if let Some(mut st) = egui::TextEdit::load_state(ctx, resp.id) {
                    let n = self.search_q.chars().count();
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(n))));
                    st.store(ctx, resp.id);
                }
            }
            self.search_q = self.search_q.to_uppercase();
            let q = self.search_q.trim().to_string();
            let hits: Vec<usize> = (0..self.insts.len()).filter(|k| q.is_empty() || self.insts[*k].cfd.contains(&q) || self.insts[*k].name.to_uppercase().contains(&q) || self.insts[*k].fut_root.contains(&q)).collect();
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !q.is_empty() {
                pick = hits.first().cloned();
            }
            ui.add_space(6.0);
            let mut last_class = None;
            let room = (ctx.screen_rect().height() - 220.0).max(120.0);
            egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
            for k in hits.iter() {
                let i = &self.insts[*k];
                if last_class != Some(i.class) {
                    last_class = Some(i.class);
                    ui.add_space(4.0);
                    label_caps(ui, i.class.label());
                }
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                if r.hovered() || *k == self.sel {
                    ui.painter().rect_filled(rect, theme::R_SM, p.raised);
                }
                ui.painter().text(pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, i.cfd, theme::bold(13.0), p.text);
                ui.painter().text(pos2(rect.left() + 96.0, rect.center().y), Align2::LEFT_CENTER, i.name, theme::body(12.5), p.muted);
                ui.painter().text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, format!("{} · {}", i.fut_root, i.exchange), theme::mono(11.0), p.muted);
                if r.clicked() {
                    pick = Some(*k);
                }
            }
            });
            if hits.is_empty() {
                ui.label(egui::RichText::new("Nothing found. Available: FX majors, gold, silver, US indices, bitcoin.").color(p.muted));
            }
            if ui.input(|i| i.pointer.any_pressed()) && !ui.rect_contains_pointer(ui.min_rect().expand(20.0)) {
                close = true;
            }
        });
        if let Some(k) = pick {
            self.set_symbol(k);
            close = true;
        }
        if close {
            self.search_open = false;
        }
    }

    fn ui_ind_dialog(&mut self, ctx: &egui::Context) {
        let p = *pal();
        let mut toggle: Option<&'static str> = None;
        let mut add: Option<&'static str> = None;
        let mut close = false;
        let mut premium_set = false;
        egui::Window::new("indicators").title_bar(false).resizable(false).collapsible(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).frame(Self::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(640.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Indicators").font(theme::display(18.0)).color(p.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, false, "Close (Esc)").clicked() {
                        close = true;
                    }
                });
            });
            ui.add(egui::TextEdit::singleline(&mut self.ind_search).hint_text("Search").desired_width(f32::INFINITY).margin(vec2(10.0, 7.0)));
            ui.add_space(8.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(196.0);
                    let cat_row = |ui: &mut Ui, label: String, sel: bool| -> bool {
                        let (rect, r) = ui.allocate_exact_size(vec2(196.0, 28.0), Sense::click());
                        if sel {
                            ui.painter().rect_filled(rect, theme::R_SM, theme::mix(p.surface, p.accent, 0.18));
                        } else if r.hovered() {
                            ui.painter().rect_filled(rect, theme::R_SM, p.raised);
                        }
                        ui.painter().text(pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, label, theme::body(13.0), if sel { p.accent } else { p.text });
                        r.clicked()
                    };
                    if cat_row(ui, format!("All  {}", ind::DEFS.len()), self.ind_cat.is_none()) {
                        self.ind_cat = None;
                    }
                    for c in Category::ALL {
                        let cnt = ind::DEFS.iter().filter(|d| d.cat == c).count();
                        if cat_row(ui, format!("{}  {}", c.label(), cnt), self.ind_cat == Some(c)) {
                            self.ind_cat = Some(c);
                        }
                    }
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new("FUT marks indicators computed from the future's exchange volume and placed on the CFD price scale. The round mark keeps an indicator as a button on the toolbar.").size(11.5).color(p.muted));
                    ui.add_space(12.0);
                    label_caps(ui, "Ready sets");
                    ui.add_space(2.0);
                    let set_on = self.premium_set_on();
                    if ui.add_sized(vec2(196.0, 28.0), egui::Button::new(if set_on { "Premium indicators · all on" } else { "Premium indicators" }).selected(set_on)).on_hover_text("Spread, Volume Marks, Volume, Accumulation Day, Pin Bars, ATR Range, Liquidity Levels, Volume Levels (with prolonged ones), Previous Day Extremes, Level Reaction, Global Extreme and IVL in one click. Click again to take the whole set off. Best on a 1-hour chart.").clicked() {
                        premium_set = true;
                    }
                    ui.add_space(12.0);
                    label_caps(ui, "Saved sets");
                    ui.add_space(2.0);
                    self.ui_template_list(ui);
                });
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.set_width(420.0);
                    egui::ScrollArea::vertical().max_height(430.0).auto_shrink([false, false]).show(ui, |ui| {
                        let q = self.ind_search.to_lowercase();
                        // the session boxes are not computed like an indicator, but they are found here too
                        if self.ind_cat.is_none() && (q.is_empty() || "trading sessions".contains(&q)) {
                            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, 30.0), Sense::click());
                            if r.hovered() {
                                ui.painter().rect_filled(rect, theme::R_SM, p.raised);
                            }
                            ui.painter().text(pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, "Trading sessions", theme::body(13.0), p.text);
                            if self.opts.sessions {
                                ui.painter().text(pos2(rect.right() - 38.0, rect.center().y), Align2::RIGHT_CENTER, "on", theme::mono(10.5), p.accent);
                            }
                            if r.on_hover_text("Sydney, Tokyo, London and New York as boxes on charts up to 1 hour. Which of them are shown is chosen in Settings → General.").clicked() {
                                self.opts.sessions = !self.opts.sessions;
                                self.opts.sess_hidden = false;
                            }
                        }
                        for d in ind::DEFS.iter().filter(|d| self.ind_cat.map(|c| c == d.cat).unwrap_or(true)).filter(|d| q.is_empty() || d.name.to_lowercase().contains(&q) || d.id.contains(&q)) {
                            let on = self.actives.iter().filter(|a| a.id == d.id).count();
                            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, 30.0), Sense::click());
                            if r.hovered() {
                                ui.painter().rect_filled(rect, theme::R_SM, p.raised);
                            }
                            ui.painter().text(pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, d.name, theme::body(13.0), p.text);
                            let mut x = rect.right() - 10.0;
                            let pinned = self.ind_pins.iter().any(|x| x == d.id);
                            let pin = pin_mark(ui, Rect::from_center_size(pos2(x - 6.0, rect.center().y), vec2(22.0, 22.0)), ui.id().with(("indpin", d.id)), pinned).clicked();
                            if pin {
                                if pinned {
                                    self.ind_pins.retain(|x| x != d.id);
                                } else {
                                    self.ind_pins.push(d.id.to_string());
                                }
                            }
                            x -= 28.0;
                            if on > 0 {
                                ui.painter().text(pos2(x, rect.center().y), Align2::RIGHT_CENTER, if on > 1 { format!("on ×{}", on) } else { "on".into() }, theme::mono(10.5), p.accent);
                                x -= 44.0;
                            }
                            if d.futures {
                                ui.painter().text(pos2(x, rect.center().y), Align2::RIGHT_CENTER, "FUT", theme::mono(10.5), p.gold);
                                x -= 34.0;
                            }
                            if d.pane == Pane::Lower {
                                ui.painter().text(pos2(x, rect.center().y), Align2::RIGHT_CENTER, "PANE", theme::mono(10.5), p.muted);
                            }
                            let r = r.on_hover_text(if on > 0 { "Click to remove · Shift+click to add another" } else { "Click to add" });
                            if r.clicked() && !pin {
                                if on > 0 && !ui.input(|i| i.modifiers.shift) {
                                    toggle = Some(d.id);
                                } else {
                                    add = Some(d.id);
                                }
                            }
                        }
                    });
                });
            });
        });
        if let Some(id) = toggle {
            self.toggle_indicator(id);
        }
        if let Some(id) = add {
            self.add_indicator(id);
        }
        if premium_set {
            self.toggle_premium_set();
        }
        if close {
            self.ind_dialog = false;
        }
    }

    /// Indicator settings, laid out like TradingView's: inputs first, then the style of each plot.
    fn ui_ind_settings(&mut self, ctx: &egui::Context, k: usize) {
        if k >= self.actives.len() {
            self.edit_ind = None;
            return;
        }
        let p = *pal();
        let d = ind::def(self.actives[k].id);
        let mut close = false;
        let mut changed = false;
        let mut remove = false;
        egui::Window::new("indsettings").title_bar(false).resizable(false).collapsible(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).frame(Self::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(d.name).font(theme::bold(14.0)).color(p.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, false, "Close (Esc)").clicked() {
                        close = true;
                    }
                });
            });
            {
                // an alert on the indicator's own line
                let overlay = d.pane == Pane::Overlay;
                let out = &self.actives[k].out;
                if !out.lines.is_empty() && (overlay || !out.guides.is_empty()) {
                    let sym = self.inst().cfd.to_string();
                    let mut on = self.ind_alerts.iter().any(|x| x.0 == sym && x.1 == d.id);
                    if ui.checkbox(&mut on, if overlay { "Alert when the price crosses its first line" } else { "Alert when it crosses one of its levels" }).on_hover_text("At most once a bar, on this symbol: a sound, a note on the chart, and Telegram when it is set up.").changed() {
                        self.ind_alerts.retain(|x| !(x.0 == sym && x.1 == d.id));
                        if on {
                            self.ind_alerts.push((sym, d.id.to_string(), 0));
                        }
                    }
                }
            }
            let a = &mut self.actives[k];
            egui::ScrollArea::vertical().max_height(460.0).auto_shrink([false, true]).show(ui, |ui| {
                if !d.params.is_empty() || ind::has_source(d.id) {
                    label_caps(ui, "Inputs");
                    egui::Grid::new("params").num_columns(2).spacing(vec2(16.0, 8.0)).min_col_width(150.0).show(ui, |ui| {
                        for (j, (name, default)) in d.params.iter().enumerate() {
                            ui.label(egui::RichText::new(*name).color(p.muted));
                            // a choice from a list (or an on / off switch) instead of a number
                            if let Some(opts) = ind::choices(d.id, name) {
                                let cur = (a.params[j].round().max(0.0) as usize).min(opts.len() - 1);
                                if opts.len() == 2 && opts[0] == "Off" {
                                    let mut on = cur == 1;
                                    if ui.checkbox(&mut on, "").changed() {
                                        a.params[j] = if on { 1.0 } else { 0.0 };
                                        changed = true;
                                    }
                                } else {
                                    egui::ComboBox::from_id_salt(("ind-choice", j)).selected_text(opts[cur]).width(150.0).show_ui(ui, |ui| {
                                        for (i, o) in opts.iter().enumerate() {
                                            if ui.selectable_label(cur == i, *o).clicked() && cur != i {
                                                a.params[j] = i as f64;
                                                changed = true;
                                            }
                                        }
                                    });
                                }
                                ui.end_row();
                                continue;
                            }
                            let v = a.params[j];
                            // whole numbers step by one, fractional settings by a hundredth
                            let whole = default.fract() == 0.0 && (default.abs() >= 2.0 || name.contains("off"));
                            let speed = if whole { 0.2 } else if v.abs() < 1.0 { 0.01 } else { 0.05 };
                            let mut w = egui::DragValue::new(&mut a.params[j]).speed(speed).range(-100000.0..=100000.0);
                            if whole {
                                w = w.fixed_decimals(0);
                            }
                            if ui.add(w).changed() {
                                if whole {
                                    a.params[j] = a.params[j].round();
                                }
                                changed = true;
                            }
                            ui.end_row();
                        }
                        if ind::has_source(d.id) {
                            ui.label(egui::RichText::new("Source").color(p.muted));
                            egui::ComboBox::from_id_salt("ind-source").selected_text(ind::SOURCES[a.source.min(6) as usize]).width(110.0).show_ui(ui, |ui| {
                                for (i, name) in ind::SOURCES.iter().enumerate() {
                                    if ui.selectable_label(a.source as usize == i, *name).clicked() && a.source as usize != i {
                                        a.source = i as u8;
                                        changed = true;
                                    }
                                }
                            });
                            ui.end_row();
                        }
                    });
                    ui.add_space(10.0);
                }
                label_caps(ui, "Style");
                egui::Grid::new("style").num_columns(4).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
                    // offered only where the indicator draws with it
                    if ind::uses_main_colour(a.id) {
                        ui.label(egui::RichText::new("Main colour").color(p.muted));
                        if ui.color_edit_button_srgba(&mut a.color).changed() {
                            changed = true;
                        }
                        ui.label("");
                        ui.label("");
                        ui.end_row();
                    }
                    // one row per plot: show / hide, colour, thickness
                    for j in 0..a.styles.len().min(a.plot_names.len()) {
                        let name = a.plot_names[j].clone();
                        let mut shown = !a.styles[j].hidden;
                        if ui.checkbox(&mut shown, egui::RichText::new(name).color(p.text)).changed() {
                            a.styles[j].hidden = !shown;
                            changed = true;
                        }
                        let mut c = a.styles[j].color.or_else(|| a.out.lines.get(j).map(|l| l.color)).unwrap_or(a.color);
                        if ui.color_edit_button_srgba(&mut c).changed() {
                            a.styles[j].color = Some(c);
                            changed = true;
                        }
                        let mut w = a.styles[j].width.or_else(|| a.out.lines.get(j).map(|l| l.width)).unwrap_or(1.5);
                        if ui.add(egui::DragValue::new(&mut w).speed(0.1).range(0.5..=6.0).fixed_decimals(1).suffix(" px")).changed() {
                            a.styles[j].width = Some(w);
                            changed = true;
                        }
                        if a.styles[j] != LineStyle::default() {
                            if ui.small_button("Reset").clicked() {
                                a.styles[j] = LineStyle::default();
                                changed = true;
                            }
                        } else {
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
                if a.plot_names.is_empty() {
                    ui.label(egui::RichText::new("This layer has no separate lines to style.").size(11.5).color(p.muted));
                }
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Defaults").clicked() {
                    a.params = d.params.iter().map(|p| p.1).collect();
                    a.source = 0;
                    a.styles.iter_mut().for_each(|st| *st = LineStyle::default());
                    changed = true;
                }
                if ui.button("Remove").clicked() {
                    remove = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, "Done", p.accent, 80.0).clicked() {
                        close = true;
                    }
                });
            });
            if d.futures {
                ui.label(egui::RichText::new("Computed from the future's exchange volume.").size(11.0).color(p.muted));
            }
        });
        if changed {
            self.dirty = true;
        }
        if remove {
            self.actives.remove(k);
            self.edit_ind = None;
            self.dirty = true;
        } else if close {
            self.edit_ind = None;
        }
    }

    /// Quick bar over the chart for the selected drawing: colour, thickness, dashes, settings, delete.
    fn ui_draw_bar(&mut self, ctx: &egui::Context) {
        let Some(k) = self.sel_draw else { return };
        if k >= self.drawings.len() || self.hide_draw || self.drawings[k].sym != self.inst().cfd || self.text_edit.is_some() || !self.chart_rect.is_positive() {
            return;
        }
        let p = *pal();
        let swatches = [p.accent, p.sell, p.gold, p.text, p.muted, crate::theme::series_palette()[2]];
        let pos = pos2(self.chart_rect.center().x - 190.0, self.chart_rect.top() + 46.0);
        let (mut delete, mut settings) = (false, false);
        egui::Area::new(egui::Id::new("drawbar")).fixed_pos(pos).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::none().fill(p.surface).stroke(Stroke::new(1.0, p.line)).rounding(theme::R_MD).inner_margin(egui::Margin::symmetric(8.0, 4.0)).show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let d = &mut self.drawings[k];
                    let cur = d.color.unwrap_or(p.accent);
                    for c in swatches {
                        let (r, resp) = ui.allocate_exact_size(vec2(22.0, 26.0), Sense::click());
                        ui.painter().circle_filled(r.center(), 6.5, c);
                        if c == cur {
                            ui.painter().circle_stroke(r.center(), 9.5, Stroke::new(1.5, p.text));
                        } else if resp.hovered() {
                            ui.painter().circle_stroke(r.center(), 9.5, Stroke::new(1.0, p.muted));
                        }
                        if resp.clicked() {
                            d.color = Some(c);
                        }
                    }
                    vsep(ui);
                    for w in [1.5f32, 2.5, 4.0] {
                        let (r, resp) = ui.allocate_exact_size(vec2(28.0, 26.0), Sense::click());
                        let on = (d.width - w).abs() < 0.45;
                        if on {
                            ui.painter().rect_filled(r.shrink(1.0), theme::R_SM, theme::mix(p.surface, p.accent, 0.18));
                        } else if resp.hovered() {
                            ui.painter().rect_filled(r.shrink(1.0), theme::R_SM, p.raised);
                        }
                        ui.painter().line_segment([pos2(r.left() + 6.0, r.center().y), pos2(r.right() - 6.0, r.center().y)], Stroke::new(w, if on { p.accent } else { p.text }));
                        if resp.on_hover_text("Thickness").clicked() {
                            d.width = w;
                        }
                    }
                    let (r, resp) = ui.allocate_exact_size(vec2(30.0, 26.0), Sense::click());
                    if d.dashed {
                        ui.painter().rect_filled(r.shrink(1.0), theme::R_SM, theme::mix(p.surface, p.accent, 0.18));
                    } else if resp.hovered() {
                        ui.painter().rect_filled(r.shrink(1.0), theme::R_SM, p.raised);
                    }
                    ui.painter().extend(egui::Shape::dashed_line(&[pos2(r.left() + 5.0, r.center().y), pos2(r.right() - 5.0, r.center().y)], Stroke::new(1.5, if d.dashed { p.accent } else { p.text }), 4.0, 3.0));
                    if resp.on_hover_text("Dashed").clicked() {
                        d.dashed = !d.dashed;
                    }
                    vsep(ui);
                    if icon_button(ui, Icon::Settings, self.draw_edit == Some(k), "Settings (double-click the drawing)").clicked() {
                        settings = true;
                    }
                    if icon_button(ui, Icon::Trash, false, "Delete (Del)").clicked() {
                        delete = true;
                    }
                });
            });
        });
        if settings {
            self.draw_edit = if self.draw_edit == Some(k) { None } else { Some(k) };
        }
        if delete {
            self.delete_drawing(k);
        }
    }

    /// Settings window of one drawing: exact prices, colour, thickness, text, delete.
    fn ui_draw_edit(&mut self, ctx: &egui::Context, k: usize) {
        if k >= self.drawings.len() {
            self.draw_edit = None;
            return;
        }
        let p = *pal();
        let inst = self.inst().clone();
        let step = 10f64.powi(-(inst.digits as i32));
        let (mut close, mut delete) = (false, false);
        let mut save_style: Option<(String, (Option<Color32>, f32, bool))> = None;
        egui::Window::new("drawedit").title_bar(false).resizable(false).collapsible(false).default_pos(pos2(self.chart_rect.right() - 440.0, self.chart_rect.top() + 96.0)).frame(Self::dialog_frame(ctx)).show(ctx, |ui| {
            let d = &mut self.drawings[k];
            ui.set_width(if d.tool == Tool::Fib { 400.0 } else { 300.0 });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(d.tool_name()).font(theme::bold(14.0)).color(p.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, false, "Close (Esc)").clicked() {
                        close = true;
                    }
                });
            });
            egui::Grid::new("drawgrid").num_columns(2).spacing(vec2(16.0, 8.0)).show(ui, |ui| {
                let price = |ui: &mut Ui, v: &mut f64| ui.add(egui::DragValue::new(v).speed(step * 5.0).fixed_decimals(inst.digits).range(0.0..=1e9)).changed();
                match d.tool {
                    Tool::HLine => {
                        ui.label(egui::RichText::new("Price").color(p.muted));
                        if price(ui, &mut d.a.1) {
                            d.b.1 = d.a.1;
                        }
                        ui.end_row();
                    }
                    Tool::VLine | Tool::Text | Tool::VolRange | Tool::Avwap => {}
                    Tool::Long | Tool::Short => {
                        for (name, v) in [("Entry", &mut d.a.1), ("Target", &mut d.b.1), ("Stop", &mut d.c)] {
                            ui.label(egui::RichText::new(name).color(p.muted));
                            price(ui, v);
                            ui.end_row();
                        }
                    }
                    _ => {
                        ui.label(egui::RichText::new(if d.tool == Tool::Fib { "Level 1.000" } else { "Price 1" }).color(p.muted));
                        price(ui, &mut d.a.1);
                        ui.end_row();
                        ui.label(egui::RichText::new(if d.tool == Tool::Fib { "Level 0.000" } else { "Price 2" }).color(p.muted));
                        price(ui, &mut d.b.1);
                        ui.end_row();
                    }
                }
                if d.tool == Tool::Text {
                    ui.label(egui::RichText::new("Text").color(p.muted));
                    ui.add(egui::TextEdit::singleline(&mut d.text).desired_width(190.0));
                    ui.end_row();
                }
                ui.label(egui::RichText::new(if d.tool == Tool::Fib { "Colour (one colour)" } else { "Colour" }).color(p.muted));
                let mut c = d.color.unwrap_or(p.accent);
                if ui.color_edit_button_srgba(&mut c).changed() {
                    d.color = Some(c);
                }
                ui.end_row();
                if d.tool != Tool::Text {
                    ui.label(egui::RichText::new("Thickness").color(p.muted));
                    ui.add(egui::DragValue::new(&mut d.width).speed(0.1).range(0.5..=6.0).fixed_decimals(1));
                    ui.end_row();
                    ui.label(egui::RichText::new("Dashed").color(p.muted));
                    ui.checkbox(&mut d.dashed, "");
                    ui.end_row();
                }
                if matches!(d.tool, Tool::Trend | Tool::Ray | Tool::HLine) {
                    ui.label(egui::RichText::new("Alert").color(p.muted));
                    if ui.checkbox(&mut d.alert, "when the price crosses it").on_hover_text("Once: a sound, a note on the chart, and Telegram when it is set up. Works while a chart of this symbol is open.").changed() {
                        d.alert_side = None;
                    }
                    ui.end_row();
                }
            });
            if d.tool == Tool::Fib {
                let f = &mut d.fib;
                ui.add_space(8.0);
                label_caps(ui, "Levels");
                let mut remove = None;
                egui::Grid::new("fiblevels").num_columns(8).spacing(vec2(6.0, 6.0)).show(ui, |ui| {
                    for (j, l) in f.levels.iter_mut().enumerate() {
                        ui.checkbox(&mut l.on, "");
                        ui.add(egui::DragValue::new(&mut l.value).speed(0.001).fixed_decimals(3).range(-10.0..=20.0));
                        ui.color_edit_button_srgba(&mut l.color);
                        if ui.small_button("×").on_hover_text("Remove this level").clicked() {
                            remove = Some(j);
                        }
                        // two levels per row
                        if j % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
                if let Some(j) = remove {
                    f.levels.remove(j);
                }
                if f.levels.len() < crate::app::FIB_MAX_LEVELS && ui.button("+ Add level").clicked() {
                    let next = f.levels.iter().map(|l| l.value).fold(1.0, f64::max);
                    f.levels.push(crate::app::FibLevel { on: true, value: if next < 1.618 { 1.618 } else { next + 1.0 }, color: p.accent });
                }
                ui.add_space(8.0);
                label_caps(ui, "Look");
                egui::Grid::new("fiblook").num_columns(2).spacing(vec2(24.0, 6.0)).show(ui, |ui| {
                    ui.checkbox(&mut f.trend_line, "Trend line");
                    ui.checkbox(&mut f.reverse, "Reverse");
                    ui.end_row();
                    ui.checkbox(&mut f.extend_left, "Extend left");
                    ui.checkbox(&mut f.extend_right, "Extend right");
                    ui.end_row();
                    ui.checkbox(&mut f.show_levels, "Level names");
                    ui.checkbox(&mut f.show_prices, "Prices");
                    ui.end_row();
                    ui.checkbox(&mut f.percent, "Names as percent");
                    ui.checkbox(&mut f.labels_left, "Labels on the left");
                    ui.end_row();
                    ui.checkbox(&mut f.one_color, "One colour for all");
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut f.background, "Background");
                        let mut pct = f.opacity * 100.0;
                        if ui.add_enabled(f.background, egui::DragValue::new(&mut pct).speed(0.5).range(0.0..=100.0).fixed_decimals(0).suffix(" %")).changed() {
                            f.opacity = pct / 100.0;
                        }
                    });
                    ui.end_row();
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Save as default").on_hover_text("New Fibonacci retracements start with these settings").clicked() {
                        self.fib_default = f.clone();
                    }
                    if ui.button("Reset").on_hover_text("Back to the standard levels and look").clicked() {
                        *f = crate::app::FibCfg::default();
                    }
                });
            }
            ui.add_space(8.0);
            if ui.button("Save the look as default").on_hover_text("New drawings of this tool start with this colour, thickness and dashes").clicked() {
                save_style = Some((d.tool.key().to_string(), (d.color, d.width, d.dashed)));
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Delete").clicked() {
                    delete = true;
                }
                if ui.button("Done").clicked() {
                    close = true;
                }
            });
            ui.label(egui::RichText::new("Drag the drawing to move it; drag a round point to change one end.").size(11.0).color(p.muted));
        });
        if save_style.is_some() {
            self.pending_style = save_style;
        }
        if delete {
            self.delete_drawing(k);
        } else if close {
            self.draw_edit = None;
        }
    }

    fn ui_text_edit(&mut self, ctx: &egui::Context, k: usize) {
        if k >= self.drawings.len() {
            self.text_edit = None;
            return;
        }
        let mut done = false;
        egui::Window::new("note").title_bar(false).resizable(false).collapsible(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).frame(Self::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(300.0);
            label_caps(ui, "Note");
            let r = ui.add(egui::TextEdit::singleline(&mut self.drawings[k].text).desired_width(f32::INFINITY).margin(vec2(10.0, 7.0)));
            if !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            if r.lost_focus() {
                done = true;
            }
        });
        if done {
            if k < self.drawings.len() && self.drawings[k].text.trim().is_empty() {
                self.drawings.remove(k);
                self.delete_drawing(usize::MAX);
            }
            self.text_edit = None;
        }
    }

    fn ui_about(&mut self, ctx: &egui::Context) {
        let p = *pal();
        let mut close = false;
        egui::Window::new("about").title_bar(false).resizable(false).collapsible(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).frame(Self::dialog_frame(ctx).inner_margin(theme::S6)).show(ctx, |ui| {
            ui.set_width(460.0);
            let (r, _) = ui.allocate_exact_size(vec2(460.0, 56.0), Sense::hover());
            icons::logo(ui.painter(), pos2(r.left(), r.center().y), 40.0, p.text, true);
            ui.label(egui::RichText::new(format!("TERMINAL · {}", env!("CARGO_PKG_VERSION"))).font(theme::mono(11.0)).color(p.muted).extra_letter_spacing(1.4));
            ui.add_space(10.0);
            ui.label(egui::RichText::new("See what large money really does — volume, liquidity, options.").size(14.0).color(p.text));
            ui.add_space(6.0);
            ui.label(egui::RichText::new("CFD charts with the matching CME future's volume, delta, profiles and footprint laid onto the CFD price scale, plus options gamma levels.").size(12.5).color(p.muted));
            ui.add_space(12.0);
            ui.label(egui::RichText::new("rdrflow materials are educational and are not individual investment advice. Trading financial markets carries a high risk of losing money. Past results do not guarantee future ones.").size(11.5).color(p.muted));
            ui.add_space(12.0);
            if ui.button("Close").clicked() {
                close = true;
            }
        });
        if close {
            self.about = false;
        }
    }

    /// Heading row of a dock panel.
    pub fn panel_title(ui: &mut Ui, title: &str) {
        ui.add_space(12.0);
        ui.label(egui::RichText::new(title).font(theme::display(16.0)).color(pal().text));
        ui.add_space(8.0);
    }

    pub fn futures_label(&self) -> String {
        match self.fut_src {
            FutSource::Demo => format!("{} demo", self.inst().fut_root),
            _ if self.md.fut_symbol.is_empty() => self.inst().fut_root.to_string(),
            _ => self.md.fut_symbol.clone(),
        }
    }
}

/// Rect helper used by several painters: a rounded card.
pub fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let p = pal();
    egui::Frame::none().fill(p.bg).stroke(Stroke::new(1.0, p.line)).rounding(theme::R_MD).inner_margin(12.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

pub fn kv(ui: &mut Ui, k: &str, v: String, col: Color32) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(k).size(12.0).color(pal().muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(egui::RichText::new(v).font(theme::mono(12.0)).color(col)));
    });
}

// ---------------------------------------------------------------- split window

/// A small picture of a layout that works as a button.
fn layout_glyph(ui: &mut Ui, key: &str, selected: bool, tip: &str) -> egui::Response {
    let p = pal();
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 26.0), Sense::click());
    if selected || resp.hovered() {
        ui.painter().rect_filled(r, theme::R_SM, if selected { p.raised } else { theme::mix(p.surface, p.raised, 0.6) });
    }
    let g = r.shrink2(vec2(6.0, 5.0));
    let col = if selected { p.accent } else if resp.hovered() { p.text } else { p.muted };
    for c in crate::app::layout_cells(key, 0.5, 0.5) {
        let cell = Rect::from_min_max(pos2(g.left() + c[0] * g.width(), g.top() + c[1] * g.height()), pos2(g.left() + c[2] * g.width(), g.top() + c[3] * g.height()));
        ui.painter().rect_stroke(cell.shrink(0.6), 1.0, Stroke::new(1.1, col));
    }
    resp.on_hover_text(tip)
}

impl App {
    fn ui_view(&mut self, ui: &mut Ui) {
        match self.tab_kind {
            TabKind::Chart => self.ui_chart(ui),
            TabKind::Tape => self.ui_tape(ui),
            TabKind::Dom => self.ui_dom(ui),
        }
    }

    /// The layout button of the toolbar with its menu: arrangements by number of charts, and
    /// what the charts share.
    fn ui_layout_button(&mut self, ui: &mut Ui) {
        use crate::app::LAYOUTS;
        let key = LAYOUTS[self.layout.min(LAYOUTS.len() - 1)].0;
        let resp = layout_glyph(ui, key, false, "Layout: several charts in the window, and what they share");
        let id = ui.make_persistent_id("layoutmenu");
        if resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        let mut pick = None;
        egui::popup::popup_below_widget(ui, id, &resp, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
            ui.set_min_width(250.0);
            let p = *pal();
            for n in 1..=crate::app::MAX_PANES {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.add_sized(vec2(18.0, 26.0), egui::Label::new(egui::RichText::new(n.to_string()).font(theme::mono(12.0)).color(p.muted)));
                    for (k, (key, cnt, tip)) in LAYOUTS.iter().enumerate() {
                        if *cnt == n && layout_glyph(ui, key, k == self.layout, tip).clicked() {
                            pick = Some(k);
                        }
                    }
                });
            }
            ui.add_space(4.0);
            ui.separator();
            label_caps(ui, "The active place shows");
            ui.horizontal(|ui| {
                for (kind, name, tip) in [(TabKind::Chart, "Chart", "Price chart"), (TabKind::Tape, "Tape", "Time and sales of the future"), (TabKind::Dom, "DOM", "Depth of market ladder")] {
                    if text_button(ui, name, self.tab_kind == kind, false).on_hover_text(tip).clicked() {
                        self.tab_kind = kind;
                    }
                }
            });
            ui.add_space(4.0);
            ui.separator();
            label_caps(ui, "The same on all charts");
            ui.checkbox(&mut self.sync_symbol, "Symbol").on_hover_text("Every chart without a link colour takes the symbol of the active one. Charts with a link colour (the circle in their corner) follow only their own colour.");
            ui.checkbox(&mut self.sync_tf, "Interval");
            ui.checkbox(&mut self.sync_cross, "Crosshair");
            if ui.checkbox(&mut self.sync_time, "Time (scroll together)").on_hover_text("Charts scroll together. Charts with a link colour (the circle in their corner) scroll only with their own colour; the ones without a colour scroll with each other.").changed() {
                self.sync_edge_reset();
            }
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Click a chart to make it the active one. Alt+Enter shows it alone, Tab goes to the next chart, the lines between charts can be dragged.").size(11.0).color(p.muted));
        });
        if let Some(k) = pick {
            self.set_layout(k);
            ui.memory_mut(|m| m.close_popup());
        }
    }

    /// The middle of the window: one view, or the charts of the layout.
    fn ui_center(&mut self, ui: &mut Ui) {
        use crate::app::{layout_cells, layout_dividers, layout_drag, LAYOUTS};
        self.xhair_prev = self.xhair.take();
        self.fix_layout();
        self.sync_panes();
        let total = self.panes.len();
        // charts moved to windows of their own leave the layout; the rest share the main window
        self.detached.retain(|s| *s < total);
        self.detached.sort_unstable();
        self.detached.dedup();
        if self.detached.len() >= total {
            self.detached.clear();
        }
        if self.detached.contains(&self.focus) {
            self.pane_max = false;
        }
        let order: Vec<usize> = (0..total).filter(|s| !self.detached.contains(s)).collect();
        if total <= 1 || self.pane_max || order.len() == 1 {
            let s = if total <= 1 { 0 } else if self.pane_max { self.focus } else { order[0] };
            crate::chart::set_pane_slot(s);
            self.draw_slot(s, ui);
            crate::chart::set_pane_slot(0);
            if total > 1 && s != self.focus && ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None }).map(|q| ui.max_rect().contains(q) && ui.ctx().layer_id_at(q).map_or(true, |l| l == ui.layer_id())).unwrap_or(false) {
                self.focus_pane(s);
            }
            if total > 1 && self.pane_max {
                let r = ui.max_rect();
                ui.painter().text(pos2(r.center().x, r.top() + 6.0), egui::Align2::CENTER_TOP, format!("chart {} of {} · Alt+Enter: all charts", self.focus + 1, total), theme::mono(10.0), pal().muted);
            }
            return;
        }
        let full = ui.max_rect();
        let whole = order.len() == total;
        let key = if whole { LAYOUTS[self.layout].0 } else { LAYOUTS.iter().find(|l| l.1 == order.len()).map(|l| l.0).unwrap_or("1") };
        let (a, b) = if whole { self.split_ab } else { (0.5, 0.5) };
        let place = |c: [f32; 4]| Rect::from_min_max(pos2(full.left() + c[0] * full.width(), full.top() + c[1] * full.height()), pos2(full.left() + c[2] * full.width(), full.top() + c[3] * full.height()));
        let rects: Vec<Rect> = layout_cells(key, a, b).into_iter().map(|c| place(c).shrink(1.0)).collect();
        let bars: Vec<(bool, bool, Rect)> = layout_dividers(key, a, b).into_iter().map(|(ma, up, c)| (ma, up, place(c).expand(3.0))).collect();
        let bars = if whole { bars } else { Vec::new() };
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let on_bar = pointer.map(|q| bars.iter().any(|d| d.2.contains(q))).unwrap_or(false);
        let pressed = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None }).filter(|_| !on_bar).filter(|q| ui.ctx().layer_id_at(*q).map_or(true, |l| l == ui.layer_id()));
        let mut focus_to = None;
        let mut moved = None;
        for (r, &s) in rects.iter().zip(order.iter()) {
            crate::chart::set_pane_slot(s);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(*r).id_salt(("pane", s)));
            child.set_clip_rect(*r);
            if s == self.focus {
                self.ui_view(&mut child);
            } else {
                // the other chart's state is put in place while it is drawn and takes its input
                self.swap_slot(s);
                self.recompute();
                let before = self.right_edge;
                self.ui_view(&mut child);
                if self.right_edge != before && r.contains(pointer.unwrap_or(pos2(-1.0, -1.0))) && !self.md.cfd.is_empty() {
                    moved = Some((self.edge_time(), s));
                }
                self.swap_slot(s);
                if pressed.map(|q| r.contains(q)).unwrap_or(false) {
                    focus_to = Some(s);
                }
            }
        }
        crate::chart::set_pane_slot(0);
        // the chart the toolbar and the panels act on
        if let Some(k) = order.iter().position(|s| *s == self.focus).filter(|k| *k < rects.len()) {
            ui.painter().rect_stroke(rects[k].shrink(0.5), 0.0, Stroke::new(1.0, pal().accent));
        }
        // the lines between the charts: drag to resize, double-click for equal parts
        for (k, (moves_a, upright, r)) in bars.into_iter().enumerate() {
            let resp = ui.interact(r, ui.id().with(("divider", k)), Sense::click_and_drag());
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(if upright { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical });
                ui.painter().rect_filled(r.shrink(2.0), 0.0, pal().accent);
            }
            if resp.double_clicked() {
                self.split_ab = (0.5, 0.5);
            } else if resp.dragged() {
                if let Some(q) = pointer {
                    self.split_ab = layout_drag(key, moves_a, upright, self.split_ab, (q.x - full.left()) / full.width().max(1.0), (q.y - full.top()) / full.height().max(1.0));
                }
            }
        }
        if let Some(((t, over), s)) = moved.filter(|_| self.sync_time) {
            self.scroll_others_to(t, over, s);
        }
        // a cross in the corner of each chart closes that chart
        let mut close = None;
        let mut detach = None;
        for (r, &s) in rects.iter().zip(order.iter()) {
            // the link group of the chart: charts of one colour change symbol together
            {
                let link = self.link_of(s);
                let lr = Rect::from_min_size(pos2(r.right() - 60.0, r.top() + 2.0), vec2(18.0, 18.0));
                let lresp = ui.interact(lr, ui.id().with(("panelink", s)), Sense::click()).on_hover_text("Link: charts with a mark of the same colour change symbol together, and scroll together when \"Time\" is on in the layout menu. Click for the next colour; after the third the link is off.");
                let p = pal();
                ui.painter().rect_filled(lr, theme::R_SM, if lresp.hovered() { p.raised } else { theme::alpha(p.bg, 200) });
                let cols = [p.muted, p.accent, p.gold, egui::Color32::from_rgb(178, 148, 255)];
                if link == 0 {
                    ui.painter().circle_stroke(lr.center(), 4.0, Stroke::new(1.3, if lresp.hovered() { p.text } else { p.muted }));
                } else {
                    ui.painter().circle_filled(lr.center(), 4.5, cols[link.min(3) as usize]);
                }
                if lresp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
                }
                if lresp.clicked() {
                    let next = (link + 1) % 4;
                    if s == self.focus {
                        self.opts.link = next;
                    } else if let Some(c) = self.panes[s].as_mut() {
                        c.opts.link = next;
                    }
                }
            }
            // next to the cross: this chart to a window of its own
            let d = Rect::from_min_size(pos2(r.right() - 40.0, r.top() + 2.0), vec2(18.0, 18.0));
            let dresp = ui.interact(d, ui.id().with(("panedetach", s)), Sense::click()).on_hover_text("Open this chart in its own window (for another monitor). Closing that window brings it back.");
            {
                let p = pal();
                ui.painter().rect_filled(d, theme::R_SM, if dresp.hovered() { p.raised } else { theme::alpha(p.bg, 200) });
                let st = Stroke::new(1.3, if dresp.hovered() { p.text } else { p.muted });
                let c = d.center();
                ui.painter().rect_stroke(Rect::from_min_max(pos2(c.x - 4.5, c.y - 1.5), pos2(c.x + 1.5, c.y + 4.5)), 0.0, st);
                ui.painter().line_segment([pos2(c.x - 0.5, c.y + 0.5), pos2(c.x + 4.5, c.y - 4.5)], st);
                ui.painter().line_segment([pos2(c.x + 1.0, c.y - 4.5), pos2(c.x + 4.5, c.y - 4.5)], st);
                ui.painter().line_segment([pos2(c.x + 4.5, c.y - 4.5), pos2(c.x + 4.5, c.y - 1.0)], st);
            }
            // the buttons lie over the price scale: its resize cursor must not show on them
            if dresp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
            }
            if dresp.clicked() {
                detach = Some(s);
            }
            let b = Rect::from_min_size(pos2(r.right() - 20.0, r.top() + 2.0), vec2(18.0, 18.0));
            let resp = ui.interact(b, ui.id().with(("paneclose", s)), Sense::click()).on_hover_text("Close this chart");
            let p = pal();
            ui.painter().rect_filled(b, theme::R_SM, if resp.hovered() { p.raised } else { theme::alpha(p.bg, 200) });
            let (c, k) = (b.center(), 3.5);
            let st = Stroke::new(1.3, if resp.hovered() { p.text } else { p.muted });
            ui.painter().line_segment([pos2(c.x - k, c.y - k), pos2(c.x + k, c.y + k)], st);
            ui.painter().line_segment([pos2(c.x - k, c.y + k), pos2(c.x + k, c.y - k)], st);
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
            }
            if resp.clicked() {
                close = Some(s);
            }
        }
        if let Some(s) = close {
            self.focus_pane(s);
            self.close_pane();
            return;
        }
        if let Some(s) = detach {
            self.detached.push(s);
            return;
        }
        // Alt+click on any chart shows it alone
        let alt_click = pressed.filter(|_| ui.input(|i| i.modifiers.alt)).and_then(|q| rects.iter().position(|r| r.contains(q)));
        if let Some(s) = focus_to {
            self.focus_pane(s);
        }
        if alt_click.is_some() {
            self.pane_max = true;
        }
    }

    fn sync_edge_reset(&mut self) {
        // lined up again on the next frame
        self.sync_edge = f64::NAN;
    }
}

// ---------------------------------------------------------------- footprint settings

impl App {
    fn ui_fp_settings(&mut self, ctx: &egui::Context) {
        let p = *pal();
        let (mut close, mut regrid) = (false, false);
        egui::Window::new("fpset").title_bar(false).resizable(false).collapsible(false).default_pos(pos2(self.chart_rect.right() - 400.0, self.chart_rect.top() + 60.0)).frame(Self::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(340.0);
            let f = &mut self.fp;
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Footprint").font(theme::bold(14.0)).color(p.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, false, "Close").clicked() {
                        close = true;
                    }
                });
            });
            let name = |ui: &mut Ui, t: &str| {
                ui.label(egui::RichText::new(t).color(p.muted));
            };
            label_caps(ui, "Cells");
            egui::Grid::new("fpcells").num_columns(2).spacing(vec2(16.0, 8.0)).show(ui, |ui| {
                name(ui, "Mode");
                egui::ComboBox::from_id_salt("fpmode").width(170.0).selected_text(crate::app::FP_MODES[f.mode]).show_ui(ui, |ui| {
                    for (k, m) in crate::app::FP_MODES.iter().enumerate() {
                        ui.selectable_value(&mut f.mode, k, *m);
                    }
                });
                ui.end_row();
                name(ui, "Colours");
                egui::ComboBox::from_id_salt("fpcol").width(170.0).selected_text(crate::app::FP_COLOURS[f.colour]).show_ui(ui, |ui| {
                    for (k, m) in crate::app::FP_COLOURS.iter().enumerate() {
                        ui.selectable_value(&mut f.colour, k, *m);
                    }
                });
                ui.end_row();
                name(ui, "Rows per bar (automatic)");
                regrid |= ui.add_enabled(f.ticks == 0, egui::DragValue::new(&mut f.rows).speed(0.2).range(4.0..=60.0).fixed_decimals(0)).changed();
                ui.end_row();
                name(ui, "Ticks per row (0 = automatic)");
                regrid |= ui.add(egui::DragValue::new(&mut f.ticks).speed(0.1).range(0..=1000)).changed();
                ui.end_row();
                name(ui, "Largest font");
                ui.add(egui::DragValue::new(&mut f.font).speed(0.1).range(8.0..=16.0).fixed_decimals(0));
                ui.end_row();
                name(ui, "Hide numbers below");
                ui.add(egui::DragValue::new(&mut f.min_size).speed(1.0).range(0.0..=1e9).fixed_decimals(0));
                ui.end_row();
            });
            ui.add_space(6.0);
            label_caps(ui, "Imbalance (Bid x Ask modes)");
            egui::Grid::new("fpimb").num_columns(2).spacing(vec2(16.0, 8.0)).show(ui, |ui| {
                ui.checkbox(&mut f.imbalance, "Highlight");
                ui.add(egui::DragValue::new(&mut f.ratio).speed(5.0).range(100.0..=2000.0).fixed_decimals(0).suffix(" %"));
                ui.end_row();
                name(ui, "Smallest volume");
                ui.add(egui::DragValue::new(&mut f.imb_min).speed(1.0).range(0.0..=1e9).fixed_decimals(0));
                ui.end_row();
                name(ui, "Stacked: rows in a row (0 = off)");
                ui.add(egui::DragValue::new(&mut f.stacked).speed(0.05).range(0..=20));
                ui.end_row();
            });
            ui.add_space(6.0);
            label_caps(ui, "Bar");
            egui::Grid::new("fpbar").num_columns(2).spacing(vec2(24.0, 6.0)).show(ui, |ui| {
                ui.checkbox(&mut f.candle, "Candle");
                ui.checkbox(&mut f.poc, "POC");
                ui.end_row();
                ui.checkbox(&mut f.totals, "Delta and volume under the bar");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut f.value_area, "Value area");
                    ui.add_enabled(f.value_area, egui::DragValue::new(&mut f.va_pct).speed(0.5).range(10.0..=100.0).fixed_decimals(0).suffix(" %"));
                });
                ui.end_row();
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Reset").clicked() {
                    *f = crate::app::FpCfg::default();
                    regrid = true;
                }
                if ui.button("Done").clicked() {
                    close = true;
                }
            });
            ui.label(egui::RichText::new("Numbers appear when the bars are wide enough: zoom in with the mouse wheel.").size(11.0).color(p.muted));
        });
        if regrid {
            self.regrid_all();
        }
        if close {
            self.fp_open = false;
        }
    }
}

// ---------------------------------------------------------------- bars not made by time

impl App {
    /// The button beside the timeframes: what closes a bar, and its size.
    /// The choice of what closes a bar, as a part of the timeframe list.
    fn bar_mode_body(&mut self, ui: &mut Ui) -> Option<crate::data::BarMode> {
        use crate::data::BarMode;
        let kind = self.bar_mode.kind();
        let p = *pal();
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (k, (name, what)) in [("Time", "the timeframe as it is"), ("Range", "a bar closes after a move of this size"), ("Volume", "a bar closes after this many contracts of the future"), ("Tick", "a bar closes after this many price changes"), ("Renko", "bricks of one size, no time (made from the bars of the chosen timeframe: the smaller it is, the more exact)")].iter().enumerate() {
                if ui.selectable_label(k == kind, *name).on_hover_text(*what).clicked() {
                    pick = Some(BarMode::make(k, if k == kind { self.bar_mode.size() } else { 0.0 }));
                }
            }
        });
        if kind != 0 {
            let mut size = self.bar_mode.size();
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Size (0 = automatic)").color(p.muted));
                let digits = if kind == 1 || kind == 4 { self.inst().digits } else { 0 };
                let step = if kind == 1 || kind == 4 { 10f64.powi(-(digits as i32)) * 5.0 } else { 5.0 };
                if ui.add(egui::DragValue::new(&mut size).speed(step).range(0.0..=1e9).fixed_decimals(digits)).changed() {
                    pick = Some(BarMode::make(kind, size));
                }
            });
            if self.bar_mode.size() == 0.0 {
                ui.label(egui::RichText::new(format!("in use: {}", crate::chart::short_num(self.bar_size_used))).size(11.0).color(p.muted));
            }
        }
        pick
    }
}

// ---------------------------------------------------------------- economic calendar

impl App {
    fn ui_news(&mut self, ctx: &egui::Context) {
        let p = *pal();
        let inst = self.inst().clone();
        let cur = crate::calendar::currencies(inst.cfd);
        let now = chrono::Utc::now().timestamp();
        let mut close = false;
        egui::Window::new("news").title_bar(false).resizable(false).collapsible(false).default_pos(pos2(self.chart_rect.right() - 500.0, self.chart_rect.top() + 60.0)).frame(Self::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("Calendar · {}", inst.cfd)).font(theme::bold(14.0)).color(p.text));
                ui.label(egui::RichText::new(cur.join(" + ")).font(theme::mono(11.0)).color(p.muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, false, "Close").clicked() {
                        close = true;
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Impact from").color(p.muted));
                for (k, name) in [(1u8, "Low"), (2, "Medium"), (3, "High")] {
                    if text_button(ui, name, self.news_min == k, false).clicked() {
                        self.news_min = k;
                    }
                }
                ui.add_space(8.0);
                ui.checkbox(&mut self.news_marks, "Marks on the chart");
            });
            ui.add_space(4.0);
            let list: Vec<&crate::calendar::Event> = self.cal.events.iter().filter(|e| e.matches(&cur) && (e.impact >= self.news_min || e.impact == 0)).collect();
            if list.is_empty() {
                let msg = if self.cal.loading() {
                    "Loading the calendar…".to_string()
                } else if let Some(e) = &self.cal.err {
                    format!("The calendar did not load: {}", e)
                } else {
                    "No events of this impact for this instrument this week.".to_string()
                };
                ui.label(egui::RichText::new(msg).color(p.muted));
            }
            let next = list.iter().position(|e| e.t >= now);
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                let mut day = String::new();
                for (k, e) in list.iter().enumerate() {
                    let d = fmt::dt(e.t, "%A %d %b");
                    if d != day {
                        ui.add_space(4.0);
                        label_caps(ui, &d);
                        day = d;
                    }
                    let past = e.t < now;
                    let col = if past { p.muted } else { p.text };
                    let row = ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(egui::RichText::new(fmt::dt(e.t, "%H:%M")).font(theme::mono(11.5)).color(col));
                        let (r, _) = ui.allocate_exact_size(vec2(6.0, 12.0), Sense::hover());
                        ui.painter().rect_filled(r, 1.5, crate::chart::news_colour(e.impact));
                        ui.label(egui::RichText::new(&e.cur).font(theme::mono(11.5)).color(col));
                        ui.label(egui::RichText::new(&e.title).size(12.5).color(col));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if Some(k) == next {
                                let left = e.t - now;
                                let txt = if left >= 86_400 { format!("in {}d {}h", left / 86_400, left % 86_400 / 3600) } else if left >= 3600 { format!("in {}h {}m", left / 3600, left % 3600 / 60) } else { format!("in {}m", (left / 60).max(1)) };
                                ui.label(egui::RichText::new(txt).font(theme::mono(11.0)).color(p.accent));
                            } else if !e.forecast.is_empty() || !e.previous.is_empty() {
                                ui.label(egui::RichText::new(format!("f {}  p {}", if e.forecast.is_empty() { "-" } else { &e.forecast }, if e.previous.is_empty() { "-" } else { &e.previous })).font(theme::mono(10.5)).color(p.muted));
                            }
                        });
                    });
                    if Some(k) == next {
                        ui.painter().rect_stroke(row.response.rect.expand2(vec2(4.0, 1.0)), theme::R_SM, Stroke::new(1.0, theme::alpha(p.accent, 120)));
                    }
                }
            });
            ui.add_space(6.0);
            let note = if self.cal.stale { "an older copy: the feed did not answer" } else { "updated at most once an hour" };
            ui.label(egui::RichText::new(format!("Times are {}. Source: ForexFactory weekly feed, {}. It gives forecast (f) and previous (p) values; actual values are not in it.", fmt::tz_label(), note)).size(11.0).color(p.muted));
        });
        if close {
            self.news_open = false;
        }
    }
}

// ---------------------------------------------------------------- indicator templates

impl App {
    /// Saved sets of indicators, inside the Indicators window.
    fn ui_template_list(&mut self, ui: &mut Ui) {
        let p = *pal();
        let (mut apply, mut remove, mut save) = (None, None, false);
        if self.templates.is_empty() {
            ui.label(egui::RichText::new("None yet. Set up the indicators of a chart, give the set a name and save it.").size(11.5).color(p.muted));
        }
        for (k, (name, layers)) in self.templates.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.selectable_label(false, format!("{}  ({})", name, layers.len())).on_hover_text("Put these indicators on the active chart").clicked() {
                    apply = Some(k);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text("Delete this set").clicked() {
                        remove = Some(k);
                    }
                });
            });
        }
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.tpl_name).hint_text("name").desired_width(120.0));
            if ui.button("Save").on_hover_text("Save the indicators of the active chart under this name").clicked() {
                save = true;
            }
        });
        if let Some(k) = apply {
            self.apply_template(k);
        }
        if let Some(k) = remove {
            self.templates.remove(k);
        }
        if save {
            self.save_template();
        }
    }
}

// ---------------------------------------------------------------- trade journal

impl App {
    fn ui_journal(&mut self, ctx: &egui::Context) {
        let p = *pal();
        let s = crate::trade::stats(&self.paper.history);
        let (mut close, mut export) = (false, false);
        egui::Window::new("journal").title_bar(false).resizable(false).collapsible(false).default_pos(pos2(self.chart_rect.left() + 60.0, self.chart_rect.top() + 60.0)).frame(Self::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(600.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Journal · paper account").font(theme::bold(14.0)).color(p.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, false, "Close").clicked() {
                        close = true;
                    }
                });
            });
            let money = |v: f64| fmt::signed(v, 2);
            let tone = |v: f64| if v > 0.0 { p.buy } else if v < 0.0 { p.sell } else { p.text };
            egui::Grid::new("jstats").num_columns(4).spacing(vec2(22.0, 6.0)).show(ui, |ui| {
                let cell = |ui: &mut Ui, k: &str, v: String, c: Color32| {
                    ui.label(egui::RichText::new(k).size(12.0).color(p.muted));
                    ui.label(egui::RichText::new(v).font(theme::mono(12.0)).color(c));
                };
                cell(ui, "Closed trades", s.trades.to_string(), p.text);
                cell(ui, "Net result, USD", money(s.net), tone(s.net));
                ui.end_row();
                cell(ui, "Winning", format!("{} ({:.0} %)", s.wins, s.win_rate()), p.text);
                cell(ui, "Profit factor", if s.profit_factor().is_finite() { format!("{:.2}", s.profit_factor()) } else { "-".into() }, p.text);
                ui.end_row();
                cell(ui, "Average win", money(s.avg_win()), tone(s.avg_win()));
                cell(ui, "Average loss", money(s.avg_loss()), tone(s.avg_loss()));
                ui.end_row();
                cell(ui, "Best trade", money(s.best), tone(s.best));
                cell(ui, "Worst trade", money(s.worst), tone(s.worst));
                ui.end_row();
                cell(ui, "Largest drawdown", money(-s.drawdown), tone(-s.drawdown));
                cell(ui, "Balance", fmt::price(self.paper.balance, 2), p.text);
                ui.end_row();
                cell(ui, "Average trade", money(s.expectancy()), tone(s.expectancy()));
                cell(ui, "Losses in a row, most", s.losing_run.to_string(), p.text);
                ui.end_row();
            });
            // ---- the running result, trade by trade
            let curve = crate::trade::equity_curve(&self.paper.history);
            if curve.len() > 2 {
                ui.add_space(6.0);
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 110.0), Sense::hover());
                let pt = ui.painter_at(r);
                pt.rect(r, theme::R_MD, p.surface, Stroke::new(1.0, p.line));
                let (lo, hi) = curve.iter().fold((0.0f64, 0.0f64), |a, v| (a.0.min(*v), a.1.max(*v)));
                let span = (hi - lo).max(1e-9);
                let inner = r.shrink2(vec2(8.0, 10.0));
                let at = |k: usize, v: f64| pos2(inner.left() + inner.width() * k as f32 / (curve.len() - 1) as f32, inner.bottom() - inner.height() * ((v - lo) / span) as f32);
                let zero = at(0, 0.0).y;
                pt.line_segment([pos2(inner.left(), zero), pos2(inner.right(), zero)], Stroke::new(1.0, p.grid));
                for k in 1..curve.len() {
                    pt.line_segment([at(k - 1, curve[k - 1]), at(k, curve[k])], Stroke::new(1.6, if curve[k] >= 0.0 { p.buy } else { p.sell }));
                }
                pt.text(pos2(r.left() + 8.0, r.top() + 4.0), Align2::LEFT_TOP, "RESULT AFTER EACH TRADE, USD", theme::mono(9.5), p.muted);
                pt.text(pos2(r.right() - 8.0, r.top() + 4.0), Align2::RIGHT_TOP, format!("high {}  low {}", money(hi), money(lo)), theme::mono(9.5), p.muted);
                // the trade under the mouse
                if let Some(m) = resp.hover_pos() {
                    let k = (((m.x - inner.left()) / inner.width()) * (curve.len() - 1) as f32).round().clamp(0.0, (curve.len() - 1) as f32) as usize;
                    let c = at(k, curve[k]);
                    pt.circle_filled(c, 3.0, p.text);
                    pt.text(pos2(c.x.clamp(r.left() + 60.0, r.right() - 60.0), r.bottom() - 4.0), Align2::CENTER_BOTTOM, format!("after trade {}: {}", k, money(curve[k])), theme::mono(10.0), p.text);
                }
            }
            // ---- the same figures in groups
            ui.add_space(8.0);
            let view_id = ui.make_persistent_id("journal-view");
            let mut view: usize = ui.data(|d| d.get_temp(view_id)).unwrap_or(0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (k, name) in ["Trades", "By symbol", "By day", "Long / short", "By exit"].into_iter().enumerate() {
                    if ui.selectable_label(view == k, name).clicked() {
                        view = k;
                    }
                }
            });
            ui.data_mut(|d| d.insert_temp(view_id, view));
            ui.add_space(4.0);
            if view > 0 {
                let groups = match view {
                    1 => crate::trade::breakdown(&self.paper.history, |c| c.symbol.clone()),
                    2 => {
                        let mut g = crate::trade::breakdown(&self.paper.history, |c| fmt::dt(c.closed, "%Y-%m-%d %a"));
                        g.reverse();
                        g
                    }
                    3 => crate::trade::breakdown(&self.paper.history, |c| c.side.label().to_string()),
                    _ => crate::trade::breakdown(&self.paper.history, |c| c.reason.to_string()),
                };
                egui::ScrollArea::vertical().id_salt("jgroups").max_height(300.0).show(ui, |ui| {
                    egui::Grid::new("jgroups-grid").num_columns(7).striped(true).spacing(vec2(16.0, 4.0)).show(ui, |ui| {
                        for h in ["", "Trades", "Winning", "Net, USD", "Average", "Profit factor", "Worst"] {
                            ui.label(egui::RichText::new(h).size(11.0).color(p.muted));
                        }
                        ui.end_row();
                        for (name, g) in &groups {
                            let m = |t: String, c: Color32| egui::RichText::new(t).font(theme::mono(11.0)).color(c);
                            ui.label(m(name.clone(), p.text));
                            ui.label(m(g.trades.to_string(), p.text));
                            ui.label(m(format!("{:.0} %", g.win_rate()), p.text));
                            ui.label(m(money(g.net), tone(g.net)));
                            ui.label(m(money(g.expectancy()), tone(g.expectancy())));
                            ui.label(m(if g.profit_factor().is_finite() { format!("{:.2}", g.profit_factor()) } else { "-".into() }, p.text));
                            ui.label(m(money(g.worst), tone(g.worst)));
                            ui.end_row();
                        }
                    });
                });
            }
            if view == 0 {
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                egui::Grid::new("jrows").num_columns(7).striped(true).spacing(vec2(14.0, 4.0)).show(ui, |ui| {
                    let closed_head = format!("Closed, {}", fmt::tz_label());
                    for h in [closed_head.as_str(), "Symbol", "Side", "Lots", "Entry", "Exit", "Result"] {
                        ui.label(egui::RichText::new(h).size(11.0).color(p.muted));
                    }
                    ui.end_row();
                    for c in self.paper.history.iter().rev() {
                        let digits = self.insts.iter().find(|i| i.cfd == c.symbol).map(|i| i.digits).unwrap_or(2);
                        let m = |t: String| egui::RichText::new(t).font(theme::mono(11.0)).color(p.text);
                        ui.label(m(fmt::dt(c.closed, "%d %b %H:%M")));
                        ui.label(m(c.symbol.clone()));
                        ui.label(m(c.side.label().to_string()));
                        ui.label(m(format!("{:.2}", c.lots)));
                        ui.label(m(fmt::price(c.entry, digits)));
                        ui.label(m(fmt::price(c.exit, digits)));
                        ui.label(egui::RichText::new(format!("{}  {}", money(c.pnl), c.reason)).font(theme::mono(11.0)).color(tone(c.pnl)));
                        ui.end_row();
                    }
                });
            });
            }
            if self.paper.history.is_empty() {
                ui.label(egui::RichText::new("No closed trades yet.").color(p.muted));
            }
            ui.add_space(8.0);
            if ui.add_enabled(!self.paper.history.is_empty(), egui::Button::new("Save as CSV")).on_hover_text("Writes the table to a file for a spreadsheet").clicked() {
                export = true;
            }
        });
        if export {
            let path = crate::feeds::app_dir().join("journal.csv");
            match std::fs::write(&path, crate::trade::journal_csv(&self.paper.history)) {
                Ok(_) => self.toast(format!("Saved to {}", path.display()), false),
                Err(e) => self.toast(format!("Could not save the journal: {}", e), true),
            }
        }
        if close {
            self.journal_open = false;
        }
    }
}

// ---------------------------------------------------------------- charts in windows of their own

impl App {
    /// Draws the view at place `s` of the layout, putting its state in place for the time.
    fn draw_slot(&mut self, s: usize, ui: &mut Ui) {
        if s == self.focus || self.panes.len() <= 1 {
            self.ui_view(ui);
        } else {
            self.swap_slot(s);
            self.recompute();
            self.ui_view(ui);
            self.swap_slot(s);
        }
    }

    /// The charts that were moved out of the layout, each in a system window that can be put
    /// on another monitor. Closing such a window returns the chart to the layout.
    pub fn ui_detached(&mut self, ctx: &egui::Context, gl: Option<&std::sync::Arc<eframe::glow::Context>>) {
        let total = self.panes.len();
        if total <= 1 || self.detached.is_empty() {
            return;
        }
        let list: Vec<usize> = self.detached.iter().cloned().filter(|s| *s < total).collect();
        let keep_rect = self.chart_rect;
        let (mut back, mut focus_to) = (None, None);
        for s in list {
            let title = format!("Chart {} — {}", s + 1, crate::brand::APP_NAME);
            let builder = egui::ViewportBuilder::default().with_title(title.clone()).with_inner_size([960.0, 620.0]).with_min_inner_size([420.0, 300.0]);
            ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(("detached-chart", s)), builder, |ctx, class| {
                let mut closed = false;
                if class == egui::ViewportClass::Embedded {
                    // the system gives one window only: the chart floats inside the main one
                    let mut open = true;
                    egui::Window::new(title.clone()).open(&mut open).default_size([640.0, 420.0]).show(ctx, |ui| {
                        crate::chart::set_pane_slot(s);
                        self.draw_slot(s, ui);
                        crate::chart::set_pane_slot(0);
                    });
                    closed = !open;
                } else {
                    egui::CentralPanel::default().frame(egui::Frame::none().fill(pal().bg)).show(ctx, |ui| {
                        crate::chart::set_pane_slot(s);
                        self.draw_slot(s, ui);
                        crate::chart::set_pane_slot(0);
                    });
                    if s != self.focus && ctx.input(|i| i.pointer.any_pressed()) {
                        focus_to = Some(s);
                    }
                    if ctx.input(|i| i.viewport().close_requested()) {
                        closed = true;
                    }
                }
                if closed {
                    back = Some(s);
                }
            });
            // checking pictures: what was just drawn into that window is read back and saved
            if let (Some(path), Some(gl)) = (self.detach_shot.clone(), gl) {
                ctx.request_repaint();
                if self.frame == 12 {
                    use eframe::glow::HasContext;
                    let (w, h) = ((960.0 * ctx.pixels_per_point()) as usize, (620.0 * ctx.pixels_per_point()) as usize);
                    let mut buf = vec![0u8; w * h * 4];
                    unsafe {
                        gl.read_buffer(eframe::glow::FRONT);
                        gl.read_pixels(0, 0, w as i32, h as i32, eframe::glow::RGBA, eframe::glow::UNSIGNED_BYTE, eframe::glow::PixelPackData::Slice(&mut buf));
                        gl.read_buffer(eframe::glow::BACK);
                    }
                    let flipped: Vec<u8> = buf.chunks(w * 4).rev().flat_map(|row| row.chunks(4).flat_map(|p| [p[0], p[1], p[2], 255])).collect();
                    if let Some(im) = image::RgbaImage::from_raw(w as u32, h as u32, flipped) {
                        let _ = im.save(&path);
                    }
                    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
                }
            }
        }
        self.chart_rect = keep_rect;
        if let Some(s) = back {
            self.detached.retain(|x| *x != s);
        } else if let Some(s) = focus_to {
            self.focus_pane(s);
        }
    }
}
