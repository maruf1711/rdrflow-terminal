//! Dock panels: watchlist, trade ticket, options / gamma, chart layers, data connections.

use crate::app::*;
use crate::data::*;
use crate::feeds::{CfdSource, FutSource};
use crate::fmt;
use crate::icons::Icon;
use crate::options;
use crate::theme::{self, pal};
use crate::trade::{self, Side};
use crate::ui::{card, icon_button, kv, label_caps, primary_button, status_dot};
use egui::{pos2, vec2, Align2, Rect, Sense, Stroke, Ui};

impl App {
    pub fn ui_dock(&mut self, ui: &mut Ui) {
        let Some(d) = self.dock else { return };
        egui::Frame::none().inner_margin(egui::Margin { left: 14.0, right: 12.0, top: 0.0, bottom: 8.0 }).show(ui, |ui| match d {
            Dock::Watch => self.ui_watch(ui),
            Dock::Trade => self.ui_trade(ui),
            Dock::Options => self.ui_options(ui),
        });
    }

    // ---------------------------------------------------------------- watchlist

    fn ui_watch(&mut self, ui: &mut Ui) {
        let p = *pal();
        Self::panel_title(ui, "Watchlist");
        let mut pick = None;
        let mut last_class = None;
        egui::ScrollArea::vertical().id_salt("watch").max_height((ui.available_height() - 230.0).max(160.0)).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (k, inst) in self.insts.iter().enumerate() {
                if last_class != Some(inst.class) {
                    last_class = Some(inst.class);
                    ui.add_space(8.0);
                    label_caps(ui, inst.class.label());
                    ui.add_space(4.0);
                }
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                let sel = k == self.sel;
                if sel {
                    ui.painter().rect_filled(row, theme::R_SM, theme::mix(p.surface, p.accent, 0.14));
                } else if resp.hovered() {
                    ui.painter().rect_filled(row, theme::R_SM, p.raised);
                }
                let cy = row.center().y;
                ui.painter().text(pos2(row.left() + 8.0, cy), Align2::LEFT_CENTER, inst.cfd, theme::bold(12.5), p.text);
                match self.quotes.get(inst.cfd) {
                    Some((last, prev)) if *prev > 0.0 => {
                        let ch = 100.0 * (last - prev) / prev;
                        let col = if ch >= 0.0 { p.buy } else { p.sell };
                        ui.painter().text(pos2(row.right() - 76.0, cy), Align2::RIGHT_CENTER, fmt::price(*last, inst.digits), theme::mono(12.0), p.text);
                        ui.painter().text(pos2(row.right() - 8.0, cy), Align2::RIGHT_CENTER, fmt::pct(ch), theme::mono(12.0), col);
                    }
                    _ => {
                        ui.painter().text(pos2(row.right() - 8.0, cy), Align2::RIGHT_CENTER, "—", theme::mono(12.0), p.muted);
                    }
                }
                if resp.on_hover_text(format!("{} · volume from {} ({})", inst.name, inst.fut_root, inst.exchange)).clicked() {
                    pick = Some(k);
                }
            }
        });
        if let Some(k) = pick {
            self.set_symbol(k);
        }
        ui.add_space(10.0);
        self.ui_details(ui);
    }

    fn ui_details(&mut self, ui: &mut Ui) {
        let p = *pal();
        let inst = self.inst().clone();
        let (last, chg, chg_pct) = self.last_change();
        let col = if chg >= 0.0 { p.buy } else { p.sell };
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(inst.cfd).font(theme::display(15.0)).color(p.text));
                ui.label(egui::RichText::new(inst.name).size(11.5).color(p.muted));
            });
            if self.md.cfd.is_empty() {
                ui.label(egui::RichText::new(if self.cfd_loading { "Loading…" } else { "No data" }).color(p.muted));
                return;
            }
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(fmt::price(last, inst.digits)).font(theme::mono_bold(24.0)).color(p.text));
                ui.label(egui::RichText::new(format!("{}  {}", fmt::signed(chg, inst.digits), fmt::pct(chg_pct))).font(theme::mono(12.0)).color(col));
            });
            ui.add_space(4.0);
            // exchange volume of the last 24 hours and the buy / sell split
            let n = self.md.cfd.len();
            let t_last = self.md.cfd[n - 1].t;
            let (mut vol, mut delta) = (0.0, 0.0);
            for i in (0..n).rev() {
                if self.md.cfd[i].t <= t_last - 86400 {
                    break;
                }
                if let Some(f) = self.aligned[i] {
                    vol += f.v;
                    delta += f.delta;
                }
            }
            kv(ui, &format!("{} volume, 24h", self.futures_label()), fmt::compact(vol), p.text);
            kv(ui, if self.md.fut_delta_real { "Delta, 24h" } else { "Delta, 24h (est.)" }, fmt::signed(delta, 0), if delta >= 0.0 { p.buy } else { p.sell });
            if vol > 0.0 {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
                let buy = (((vol + delta) / 2.0) / vol).clamp(0.0, 1.0) as f32;
                let mid = r.left() + r.width() * buy;
                ui.painter().rect_filled(Rect::from_min_max(r.min, pos2((mid - 1.0).max(r.left()), r.bottom())), theme::R_SM, p.buy);
                ui.painter().rect_filled(Rect::from_min_max(pos2((mid + 1.0).min(r.right()), r.top()), r.max), theme::R_SM, p.sell);
            }
        });
    }

    // ---------------------------------------------------------------- trade

    /// The trade panel: the paper account, or the connected Exness account.
    fn ui_trade(&mut self, ui: &mut Ui) {
        use trade::{is_stop_order, level_price, order_label, LevelUnit};
        let p = *pal();
        let inst = self.inst().clone();
        Self::panel_title(ui, "Trade");
        ui.horizontal(|ui| {
            if ui.selectable_label(!self.ticket.live, "Paper").on_hover_text("Practice account inside the terminal: nothing leaves this computer").clicked() && self.ticket.live {
                self.ticket.live = false;
                self.ticket.confirm = None;
                self.ticket.close_confirm = None;
                self.ticket.part = None;
            }
            if ui.selectable_label(self.ticket.live, "Exness").on_hover_text("The Exness account connected in Settings: orders go to the broker").clicked() && !self.ticket.live {
                self.ticket.live = true;
                self.ticket.part = None;
                // the first order on a broker account starts from the smallest size
                self.ticket.lots = 0.01;
            }
        });
        ui.add_space(6.0);
        let live = self.ticket.live;
        let account = self.exness.creds.as_ref().filter(|_| self.exness.access_point.is_some()).map(|c| c.account.clone());
        let symbol = if live { self.exness.symbols.iter().find(|m| m.0 == inst.cfd).map(|m| m.1.clone()) } else { Some(inst.cfd.to_string()) };
        // real orders are priced only from the broker's own live quote
        let quote = if live {
            if self.cfd_src == CfdSource::Exness {
                self.source_quote(inst.cfd, CfdSource::Exness)
            } else {
                None
            }
        } else if self.md.cfd.is_empty() {
            None
        } else {
            Some(self.bid_ask())
        };
        egui::ScrollArea::vertical().id_salt("trade").auto_shrink([false, false]).show(ui, |ui| {
            if live && account.is_none() {
                card(ui, |ui| {
                    ui.label(egui::RichText::new("Exness is not connected.").color(p.text));
                    ui.label(egui::RichText::new("Choose Exness as the price source in Settings → Data sources and connect; then this panel trades on that account.").size(11.5).color(p.muted));
                    if ui.button("Open the data sources").clicked() {
                        self.settings = Some(1);
                    }
                });
                return;
            }
            let account = account.unwrap_or_default();
            card(ui, |ui| {
                if live {
                    ui.horizontal(|ui| {
                        label_caps(ui, &format!("Exness · account {}", account));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| status_dot(ui, if self.exness.snap_err.is_some() { p.sell } else if self.exness.snap.is_some() { p.accent } else { p.gold }));
                    });
                    match &self.exness.snap {
                        Some(sn) => {
                            let open = sn.equity - sn.balance;
                            kv(ui, "Balance", fmt::price(sn.balance, 2), p.text);
                            kv(ui, "Equity", fmt::price(sn.equity, 2), p.text);
                            kv(ui, "Free margin", fmt::price(sn.equity - sn.used_margin, 2), p.text);
                            kv(ui, "Open P/L", fmt::signed(open, 2), if open >= 0.0 { p.buy } else { p.sell });
                        }
                        None => {
                            ui.label(egui::RichText::new("Reading the account…").color(p.muted));
                        }
                    }
                    if let Some(e) = &self.exness.snap_err {
                        ui.label(egui::RichText::new(format!("Account not read: {}", e)).size(11.5).color(p.sell));
                    }
                    ui.label(egui::RichText::new("Orders from this panel and from the chart go to the broker account above.").size(11.0).color(p.gold));
                } else {
                    ui.horizontal(|ui| {
                        label_caps(ui, "Paper account");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Reset").on_hover_text("Close everything and return to the starting balance").clicked() {
                                self.paper = Default::default();
                                self.risk_days.remove("paper");
                            }
                        });
                    });
                    let open = quote.map(|(b, a)| self.paper.open_pnl(&inst, b, a)).unwrap_or(0.0);
                    kv(ui, "Balance", format!("{} USD", fmt::price(self.paper.balance, 2)), p.text);
                    kv(ui, &format!("Open P/L, {}", inst.cfd), format!("{} USD", fmt::signed(open, 2)), if open >= 0.0 { p.buy } else { p.sell });
                }
            });
            // ---- what the risk limits say right now (they are set in Settings → Trading)
            {
                let day = self.risk_days.get(&self.risk_key()).cloned().unwrap_or_default();
                if let (true, Some(why)) = (self.risk.on, &day.locked) {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(format!("New orders are blocked until tomorrow: {}", why)).size(11.5).color(p.gold));
                } else if self.risk.on && self.risk.day_loss > 0.0 && day.day != 0 {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(format!("Today {} USD · blocked at -{}", fmt::signed(day.now - day.start, 2), fmt::price(self.risk.day_loss, 2))).font(theme::mono(11.5)).color(p.muted));
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(inst.cfd).font(theme::display(15.0)).color(p.text));
                match (&symbol, quote) {
                    (Some(sym), Some((b, a))) => ui.label(egui::RichText::new(format!("{}spread {}", if live { format!("{} · ", sym) } else { String::new() }, fmt::price(a - b, inst.digits))).font(theme::mono(11.0)).color(p.muted)),
                    (Some(_), None) => ui.label(egui::RichText::new(if !live { "no price yet" } else if self.cfd_src != CfdSource::Exness { "choose Exness as the chart price source to trade this account" } else if self.replay.is_some() { "stop the replay to trade this account" } else { "waiting for the live Exness price" }).size(11.0).color(p.gold)),
                    (None, _) => ui.label(egui::RichText::new("not offered through the Exness API").size(11.0).color(p.gold)),
                };
            });
            ui.add_space(4.0);
            let editing = self.ticket.confirm.is_none();
            let unit = self.ticket.unit;
            ui.add_enabled_ui(editing, |ui| {
                egui::Grid::new("ticket").num_columns(2).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
                    ui.label(egui::RichText::new("Volume, lots").color(p.muted));
                    ui.add(egui::DragValue::new(&mut self.ticket.lots).speed(0.01).range(0.01..=100.0).fixed_decimals(2));
                    ui.end_row();
                    ui.label(egui::RichText::new("Price").color(p.muted)).on_hover_text("Empty: at market now. A price makes a limit or a stop order that waits; the + button on the chart fills it in.");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.ticket.price).hint_text("market").font(theme::mono(12.5)).desired_width(104.0));
                        if !self.ticket.price.is_empty() && ui.small_button("×").on_hover_text("Back to a market order").clicked() {
                            self.ticket.price.clear();
                        }
                    });
                    ui.end_row();
                    ui.label(egui::RichText::new("Stop / target in").color(p.muted));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (u, name, tip) in [(LevelUnit::Price, "Price", "The price itself"), (LevelUnit::Points, "Points", "Smallest price steps away from the entry"), (LevelUnit::Money, "$", "Dollars lost at the stop, made at the target")] {
                            if ui.selectable_label(unit == u, name).on_hover_text(tip).clicked() && unit != u {
                                self.ticket.unit = u;
                                self.ticket.sl.clear();
                                self.ticket.tp.clear();
                            }
                        }
                    });
                    ui.end_row();
                    let hint = match unit {
                        LevelUnit::Price => "price, optional",
                        LevelUnit::Points => "points, optional",
                        LevelUnit::Money => "USD, optional",
                    };
                    ui.label(egui::RichText::new("Stop").color(p.sell));
                    ui.add(egui::TextEdit::singleline(&mut self.ticket.sl).hint_text(hint).font(theme::mono(12.5)).desired_width(130.0));
                    ui.end_row();
                    ui.label(egui::RichText::new("Target").color(p.buy));
                    ui.add(egui::TextEdit::singleline(&mut self.ticket.tp).hint_text(hint).font(theme::mono(12.5)).desired_width(130.0));
                    ui.end_row();
                });
            });
            // ---- exit template: stop, target, breakeven and trailing for every new order
            let point = 10f64.powi(-(inst.digits as i32));
            ui.add_space(6.0);
            ui.add_enabled_ui(editing, |ui| {
                let cur = self.ticket.tpl.filter(|k| *k < self.exit_tpls.len());
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Exit template").color(p.muted)).on_hover_text("A ready set of exits for every new order: stop and target in points from the entry, the stop moved to the entry after some profit, and a stop that follows the price. A stop or target typed above wins over the template.");
                    let shown = cur.map(|k| self.exit_tpls[k].name.clone()).unwrap_or_else(|| "none".into());
                    egui::ComboBox::from_id_salt("exit-tpl").selected_text(shown).width(104.0).show_ui(ui, |ui| {
                        if ui.selectable_label(cur.is_none(), "none").clicked() {
                            self.ticket.tpl = None;
                            self.ticket.tpl_edit = false;
                        }
                        for k in 0..self.exit_tpls.len() {
                            if ui.selectable_label(cur == Some(k), self.exit_tpls[k].name.as_str()).clicked() {
                                self.ticket.tpl = Some(k);
                            }
                        }
                    });
                    if ui.small_button(if self.exit_tpls.is_empty() { "Create" } else { "Edit" }).on_hover_text("Exit templates are made and changed in Settings → Trading").clicked() {
                        self.settings = Some(2);
                    }
                });
                let cur = self.ticket.tpl.filter(|k| *k < self.exit_tpls.len());
                if let Some(k) = cur {
                    let t = &self.exit_tpls[k];
                    ui.label(egui::RichText::new(format!("On {}: {}", inst.cfd, t.describe(point, inst.digits))).size(11.0).color(p.muted));
                    if live && t.rule(point).is_some() {
                        ui.label(egui::RichText::new("On the Exness account the terminal moves the stop at the broker itself. That works only while the terminal is open, connected, and Exness prices are streaming; closed, the stop stays where it was last put.").size(11.0).color(p.gold));
                    }
                }
            });
            let (px_in, sl_in, tp_in) = (parse_px(&self.ticket.price), parse_px(&self.ticket.sl), parse_px(&self.ticket.tp));
            let balance = if live { self.exness.snap.as_ref().map(|x| x.balance).unwrap_or(0.0) } else { self.paper.balance };
            // risk is always shown, in gold (brand rule)
            if px_in.is_err() {
                ui.label(egui::RichText::new("Price is not a number").size(11.5).color(p.sell));
            } else if sl_in.is_err() {
                ui.label(egui::RichText::new("Stop is not a number").size(11.5).color(p.sell));
            } else if tp_in.is_err() {
                ui.label(egui::RichText::new("Target is not a number").size(11.5).color(p.sell));
            } else if let (Ok(Some(v)), Some((b, a))) = (sl_in, quote) {
                let at = px_in.ok().flatten();
                let side = if unit == LevelUnit::Price && v > at.unwrap_or(b) { Side::Sell } else { Side::Buy };
                let entry = at.unwrap_or(if side == Side::Buy { a } else { b });
                let s = level_price(&inst, side, self.ticket.lots, entry, v, unit, true);
                let r = trade::risk_pct(&inst, side, self.ticket.lots, entry, s, balance);
                let stop_at = if unit == LevelUnit::Price { String::new() } else { format!(", stop {} away", fmt::price((s - entry).abs(), inst.digits)) };
                ui.label(egui::RichText::new(format!("Risk {:.2}% of balance{}", r, stop_at)).font(theme::mono(11.5)).color(p.gold));
            } else if sl_in == Ok(None) {
                let tpl_sl = self.ticket.tpl.and_then(|k| self.exit_tpls.get(k)).map(|t| t.sl * point).filter(|d| *d > 0.0);
                match (tpl_sl, quote) {
                    (Some(d), Some((_, a))) => {
                        let entry = px_in.clone().ok().flatten().unwrap_or(a);
                        let r = trade::risk_pct(&inst, Side::Buy, self.ticket.lots, entry, entry - d, balance);
                        ui.label(egui::RichText::new(format!("Risk {:.2}% of balance, template stop {} away", r, fmt::price(d, inst.digits))).font(theme::mono(11.5)).color(p.gold));
                    }
                    _ => {
                        ui.label(egui::RichText::new("No stop: risk is not limited").font(theme::mono(11.5)).color(p.gold));
                    }
                }
            }
            if self.replay.is_none() {
                if let Some(opens) = crate::data::closed_note(&inst, chrono::Utc::now().timestamp()) {
                    ui.label(egui::RichText::new(format!("Market closed · opens {}", opens)).font(theme::mono(11.5)).color(p.sell));
                }
            }
            ui.add_space(6.0);
            let ready = quote.is_some() && symbol.is_some() && editing && !(live && self.exness.order_busy);
            let (bid, ask) = quote.unwrap_or((0.0, 0.0));
            let at = px_in.ok().flatten();
            let w = (ui.available_width() - 8.0) / 2.0;
            let mut go = None;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (side, market, col) in [(Side::Sell, bid, p.sell), (Side::Buy, ask, p.buy)] {
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 46.0), if ready { Sense::click() } else { Sense::hover() });
                    let col = if ready { col } else { p.muted };
                    let fill = if resp.hovered() && ready { theme::mix(p.surface, col, 0.22) } else { theme::mix(p.surface, col, 0.10) };
                    ui.painter().rect(r, theme::R_MD, fill, Stroke::new(1.0, col));
                    // with a price in the ticket the button says which waiting order it will be
                    let (title, px) = match (at, quote) {
                        (Some(x), Some(_)) => (order_label(side, is_stop_order(side, x, bid, ask)), x),
                        _ => (side.label(), market),
                    };
                    ui.painter().text(pos2(r.center().x, r.top() + 14.0), Align2::CENTER_CENTER, title, theme::mono(10.5), col);
                    ui.painter().text(pos2(r.center().x, r.bottom() - 14.0), Align2::CENTER_CENTER, if quote.is_some() { fmt::price(px, inst.digits) } else { "—".into() }, theme::mono_bold(13.5), col);
                    if ready && resp.clicked() {
                        go = Some(side);
                    }
                }
            });
            if let (Some(side), Some(sym)) = (go, symbol.clone()) {
                match self.ticket_order(side, bid, ask) {
                    Err(e) => self.toast(e, true),
                    Ok(mut o) => {
                        o.symbol = sym;
                        if live && self.ticket.confirm_orders {
                            self.ticket.confirm = Some(o);
                        } else {
                            self.submit_order(o, bid, ask);
                        }
                    }
                }
            }
            // with confirmations on, nothing is sent before this card is answered
            if let Some(o) = self.ticket.confirm.clone() {
                let col = if o.side == Side::Buy { p.buy } else { p.sell };
                let entry = o.price.unwrap_or(if o.side == Side::Buy { ask } else { bid });
                let mut answer = None;
                ui.add_space(8.0);
                egui::Frame::none().fill(p.surface).stroke(Stroke::new(1.0, p.gold)).rounding(theme::R_MD).inner_margin(egui::Margin::same(10.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    label_caps(ui, "Confirm the order");
                    let title = if o.price.is_some() { order_label(o.side, o.stop) } else { o.side.label() };
                    ui.label(egui::RichText::new(format!("{} {:.2} {}", title, o.lots, o.symbol)).font(theme::mono_bold(13.5)).color(col));
                    kv(ui, if o.price.is_some() { "Waits for the price" } else { "At market, now about" }, if quote.is_some() { fmt::price(entry, inst.digits) } else { "—".into() }, p.text);
                    kv(ui, "Stop", o.sl.map(|x| fmt::price(x, inst.digits)).unwrap_or_else(|| "none".into()), p.text);
                    kv(ui, "Target", o.tp.map(|x| fmt::price(x, inst.digits)).unwrap_or_else(|| "none".into()), p.text);
                    match o.sl {
                        Some(s) if balance > 0.0 && quote.is_some() => kv(ui, "Risk to the stop", format!("about {:.2}% of balance", trade::risk_pct(&inst, o.side, o.lots, entry, s, balance)), p.gold),
                        Some(_) => {}
                        None => kv(ui, "Risk", "not limited".to_string(), p.gold),
                    }
                    kv(ui, "Account", format!("Exness {}", account), p.text);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled_ui(quote.is_some() && !self.exness.order_busy, |ui| primary_button(ui, "Send order", col, 110.0)).inner.clicked() {
                            answer = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            answer = Some(false);
                        }
                    });
                });
                match answer {
                    Some(true) => {
                        self.ticket.confirm = None;
                        self.submit_order(o, bid, ask);
                    }
                    Some(false) => self.ticket.confirm = None,
                    None => {}
                }
            }
            if live {
                if self.exness.order_busy {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(egui::RichText::new("Waiting for the broker…").color(p.muted));
                    });
                } else if let Some((text, bad)) = &self.exness.last_result {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(text.as_str()).size(11.5).color(if *bad { p.sell } else { p.muted }));
                }
            }

            // ---- open positions
            ui.add_space(12.0);
            label_caps(ui, "Open positions");
            // (key, position with the name to show, our instrument if it is in the list)
            let rows: Vec<(PosKey, trade::Position, Option<Instrument>)> = if live {
                self.exness.snap.iter().flat_map(|s| s.positions.iter()).map(|x| {
                    let ours = self.exness.symbols.iter().find(|m| m.1 == x.instrument).and_then(|m| self.insts.iter().find(|i| i.cfd == m.0)).cloned();
                    (PosKey::Exness(x.id.clone()), trade::Position { id: 0, symbol: x.instrument.clone(), side: if x.buy { Side::Buy } else { Side::Sell }, lots: x.volume, entry: x.open_price, sl: x.sl, tp: x.tp, opened: 0, rule: self.exness.auto.pos.get(&x.id).copied() }, ours)
                }).collect()
            } else {
                self.paper.positions.iter().map(|x| (PosKey::Paper(x.id), x.clone(), self.insts.iter().find(|i| i.cfd == x.symbol).cloned())).collect()
            };
            if rows.is_empty() {
                ui.label(egui::RichText::new(if live && self.exness.snap.is_none() { "—" } else { "None" }).color(p.muted));
            }
            let busy = live && self.exness.order_busy;
            let mut close: Option<(PosKey, Option<f64>)> = None;
            for (key, pos, pi) in rows.iter() {
                let digits = pi.as_ref().map(|i| i.digits).unwrap_or(5);
                let col = if pos.side == Side::Buy { p.buy } else { p.sell };
                // from the last known quote; on a broker account the exact figure is the account's Open P/L
                let pnl = pi.as_ref().and_then(|i| self.quote_for(i.cfd).map(|q| trade::pnl_usd(i, pos.side, pos.lots, pos.entry, if pos.side == Side::Buy { q.0 } else { q.1 })));
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(pos.side.label()).font(theme::mono(10.5)).color(col));
                    ui.label(egui::RichText::new(format!("{} {:.2}", pos.symbol, pos.lots)).font(theme::bold(12.5)).color(p.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !busy {
                            if icon_button(ui, Icon::Close, false, "Close at market").clicked() {
                                if live && self.ticket.confirm_orders {
                                    self.ticket.close_confirm = Some(key.clone());
                                } else {
                                    close = Some((key.clone(), None));
                                }
                            }
                        }
                        if let Some(x) = pnl {
                            ui.label(egui::RichText::new(format!("{}{}", if live { "≈ " } else { "" }, fmt::signed(x, 2))).font(theme::mono(12.0)).color(if x >= 0.0 { p.buy } else { p.sell }));
                        }
                    });
                });
                let mut line = format!("entry {}", fmt::price(pos.entry, digits));
                if let Some(s) = pos.sl {
                    line += &format!("  stop {}", fmt::price(s, digits));
                }
                if let Some(t) = pos.tp {
                    line += &format!("  target {}", fmt::price(t, digits));
                }
                ui.label(egui::RichText::new(line).font(theme::mono(11.0)).color(p.muted));
                if !busy {
                    ui.horizontal(|ui| {
                        if pos.lots > 0.0100001 && ui.small_button("Close a part").clicked() {
                            let half = ((pos.lots / 2.0) * 100.0).floor() / 100.0;
                            self.ticket.part = Some((key.clone(), half.max(0.01)));
                        }
                        if ui.small_button(if pos.rule.is_some() { "Auto stop: on" } else { "Auto stop: off" }).on_hover_text("The stop moves by itself (breakeven, following stop) by the chosen exit template. Click to switch it on or off for this position.").clicked() {
                            self.toggle_auto(key.clone());
                        }
                    });
                }
                if let Some(r) = &pos.rule {
                    ui.label(egui::RichText::new(format!("stop moves itself: {}", r.describe(digits))).font(theme::mono(10.5)).color(p.accent));
                }
                ui.add_space(4.0);
                if self.ticket.close_confirm.as_ref() == Some(key) {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Close this position at market?").size(11.5).color(p.gold));
                        if ui.button("Close it").clicked() {
                            close = Some((key.clone(), None));
                            self.ticket.close_confirm = None;
                        }
                        if ui.button("Keep").clicked() {
                            self.ticket.close_confirm = None;
                        }
                    });
                }
                if self.ticket.part.as_ref().map(|x| &x.0) == Some(key) {
                    let mut keep = true;
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Close").size(11.5).color(p.muted));
                        if let Some((_, lots)) = self.ticket.part.as_mut() {
                            ui.add(egui::DragValue::new(lots).speed(0.01).range(0.01..=pos.lots).fixed_decimals(2));
                            ui.label(egui::RichText::new(format!("of {:.2} lots", pos.lots)).size(11.5).color(p.muted));
                            if ui.button("Close part").clicked() {
                                close = Some((key.clone(), Some(*lots)));
                                keep = false;
                            }
                        }
                        if ui.small_button("×").clicked() {
                            keep = false;
                        }
                    });
                    if !keep {
                        self.ticket.part = None;
                    }
                }
            }
            if let Some((key, lots)) = close {
                self.close_now(&key, lots);
            }

            // ---- waiting orders
            let orders: Vec<(PosKey, trade::Pending, usize)> = if live {
                self.exness.snap.iter().flat_map(|s| s.orders.iter()).map(|x| {
                    let digits = self.exness.symbols.iter().find(|m| m.1 == x.instrument).and_then(|m| self.insts.iter().find(|i| i.cfd == m.0)).map(|i| i.digits).unwrap_or(5);
                    (PosKey::Exness(x.id.clone()), trade::Pending { id: 0, symbol: x.instrument.clone(), side: if x.buy { Side::Buy } else { Side::Sell }, stop: x.stop, lots: x.volume, price: x.price, sl: x.sl, tp: x.tp, rule: self.exness.auto.ord.get(&x.id).map(|r| r.2) }, digits)
                }).collect()
            } else {
                self.paper.orders.iter().map(|x| (PosKey::Paper(x.id), x.clone(), self.insts.iter().find(|i| i.cfd == x.symbol).map(|i| i.digits).unwrap_or(5))).collect()
            };
            if !orders.is_empty() {
                ui.add_space(12.0);
                label_caps(ui, "Waiting orders");
                let mut cancel = None;
                for (key, o, digits) in orders.iter() {
                    let col = if o.side == Side::Buy { p.buy } else { p.sell };
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(order_label(o.side, o.stop)).font(theme::mono(10.5)).color(col));
                        ui.label(egui::RichText::new(format!("{} {:.2}", o.symbol, o.lots)).font(theme::bold(12.5)).color(p.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !busy && icon_button(ui, Icon::Close, false, "Cancel the order").clicked() {
                                cancel = Some(key.clone());
                            }
                            ui.label(egui::RichText::new(fmt::price(o.price, *digits)).font(theme::mono(12.0)).color(p.text));
                        });
                    });
                    if o.sl.is_some() || o.tp.is_some() {
                        let mut line = String::new();
                        if let Some(s) = o.sl {
                            line += &format!("stop {}  ", fmt::price(s, *digits));
                        }
                        if let Some(t) = o.tp {
                            line += &format!("target {}", fmt::price(t, *digits));
                        }
                        ui.label(egui::RichText::new(line).font(theme::mono(11.0)).color(p.muted));
                    }
                }
                if let Some(key) = cancel {
                    self.trade_cancel(key);
                }
            }
            if !live && !self.paper.history.is_empty() {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    label_caps(ui, "Closed");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Journal").on_hover_text("All closed trades and what they add up to").clicked() {
                            self.journal_open = !self.journal_open;
                        }
                    });
                });
                for c in self.paper.history.iter().rev().take(12) {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(format!("{} {} {:.2}", c.side.label(), c.symbol, c.lots)).font(theme::mono(11.0)).color(p.muted));
                        ui.label(egui::RichText::new(c.reason).font(theme::mono(10.5)).color(p.muted));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(egui::RichText::new(fmt::signed(c.pnl, 2)).font(theme::mono(11.5)).color(if c.pnl >= 0.0 { p.buy } else { p.sell })));
                    });
                }
            }
            ui.add_space(12.0);
            ui.label(egui::RichText::new(if live { "Orders on your Exness account. Not individual investment advice; trading carries a high risk of losing money." } else { "Paper trading on chart prices. Not individual investment advice; trading carries a high risk of losing money." }).size(11.0).color(p.muted));
        });
    }

    // ---------------------------------------------------------------- options

    fn ui_options(&mut self, ui: &mut Ui) {
        let p = *pal();
        let inst = self.inst().clone();
        Self::panel_title(ui, "Options · gamma");
        ui.horizontal(|ui| {
            for (s, label) in [(OptSource::Delayed, "Free delayed"), (OptSource::Demo, "Demo")] {
                if ui.selectable_label(self.opt_src == s, label).clicked() && self.opt_src != s {
                    self.opt_src = s;
                    self.load_chain();
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Refresh, false, "Reload the chain").clicked() {
                    self.load_chain();
                }
            });
        });
        ui.horizontal(|ui| {
            status_dot(ui, if self.chain_loading { p.gold } else if self.expo.is_some() { p.accent } else { p.sell });
            ui.add(egui::Label::new(egui::RichText::new(&self.chain_status).size(11.5).color(p.muted)).truncate()).on_hover_text(&self.chain_status);
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            label_caps(ui, "Expiries");
            for (lbl, d) in [("0DTE", 0.5), ("7d", 7.0), ("30d", 30.0), ("All", 3650.0)] {
                if ui.selectable_label((self.gex_days - d).abs() < 1e-9, lbl).clicked() {
                    self.gex_days = d;
                    self.update_expo();
                }
            }
        });
        ui.add_space(6.0);
        let (Some(c), Some(e)) = (self.chain.clone(), self.expo.clone()) else {
            ui.label(egui::RichText::new(if inst.options_root.is_empty() { "No listed options product is mapped to this symbol." } else { "No chain loaded. The free delayed sources (CBOE, Nasdaq) are not reachable from every region — Demo shows the layout with simulated numbers." }).color(p.muted));
            return;
        };
        let last = self.md.cfd.last().map(|b| b.c).unwrap_or(0.0);
        let _ = last;
        let r = self.gex_ratio_now().unwrap_or(1.0);
        let d = inst.digits;
        card(ui, |ui| {
            kv(ui, &format!("{} spot", c.root), fmt::price(c.spot, 2), p.text);
            kv(ui, "Net GEX per 1%", fmt::compact(e.total_gex), if e.total_gex >= 0.0 { p.buy } else { p.sell });
            kv(ui, &format!("Call wall on {}", inst.cfd), format!("{} = {}", fmt::price(e.call_wall, 2), fmt::price(e.call_wall * r, d)), p.sell);
            kv(ui, &format!("Put wall on {}", inst.cfd), format!("{} = {}", fmt::price(e.put_wall, 2), fmt::price(e.put_wall * r, d)), p.buy);
            kv(ui, "Zero gamma", e.zero_gamma.map(|z| format!("{} = {}", fmt::price(z, 2), fmt::price(z * r, d))).unwrap_or("—".into()), p.gold);
            kv(ui, "Max pain", fmt::price(e.max_pain, 2), p.text);
            kv(ui, "Net DEX", fmt::compact(e.total_dex), p.text);
            kv(ui, "Put / call OI", format!("{:.2}", e.put_call_oi), p.text);
        });
        ui.add_space(4.0);
        ui.label(egui::RichText::new(if e.total_gex >= 0.0 { "Positive gamma: dealers dampen moves." } else { "Negative gamma: dealers amplify moves." }).size(12.0).color(p.text));
        ui.add_space(6.0);
        // exposure by strike
        let avail = ui.available_size();
        let (rect, _) = ui.allocate_exact_size(vec2(avail.x, (avail.y - 4.0).max(120.0)), Sense::hover());
        let pt = ui.painter_at(rect);
        pt.rect(rect, theme::R_MD, p.bg, Stroke::new(1.0, p.line));
        let near: Vec<&options::StrikeExposure> = e.strikes.iter().filter(|s| (s.strike / c.spot - 1.0).abs() < 0.06).collect();
        if near.len() < 2 {
            return;
        }
        let maxg = near.iter().map(|s| s.call_gex.abs().max(s.put_gex.abs())).fold(1e-9, f64::max);
        let rh = ((rect.height() - 34.0) / near.len() as f32).max(1.5);
        let mid = rect.center().x + 22.0;
        let half = rect.width() / 2.0 - 34.0;
        pt.text(pos2(mid - 8.0, rect.top() + 12.0), Align2::RIGHT_CENTER, "PUTS", theme::mono(10.0), p.buy);
        pt.text(pos2(mid + 8.0, rect.top() + 12.0), Align2::LEFT_CENTER, "CALLS", theme::mono(10.0), p.sell);
        let spot_k = near.iter().enumerate().min_by(|a, b| (a.1.strike - c.spot).abs().partial_cmp(&(b.1.strike - c.spot).abs()).unwrap()).map(|x| x.0).unwrap_or(0);
        let label_every = ((13.0 / rh).ceil() as usize).max(1);
        for (k, s) in near.iter().enumerate().rev() {
            let y = rect.top() + 24.0 + (near.len() - 1 - k) as f32 * rh;
            let cw = (s.call_gex / maxg) as f32 * half;
            let pw = (s.put_gex.abs() / maxg) as f32 * half;
            let h = (rh - 1.0).max(1.0);
            // calls cap the upside (sell colour), puts support (buy colour) — same as the wall lines on the chart
            pt.rect_filled(Rect::from_min_size(pos2(mid, y), vec2(cw, h)), 1.0, p.sell);
            pt.rect_filled(Rect::from_min_size(pos2(mid - pw, y), vec2(pw, h)), 1.0, p.buy);
            if k % label_every == 0 {
                pt.text(pos2(rect.left() + 8.0, y + rh / 2.0), Align2::LEFT_CENTER, fmt::price(s.strike, if near.iter().any(|x| x.strike.fract() != 0.0) { 1 } else { 0 }), theme::mono(10.0), if k == spot_k { p.text } else { p.muted });
            }
            if k == spot_k {
                pt.line_segment([pos2(rect.left() + 44.0, y + rh / 2.0), pos2(rect.right() - 6.0, y + rh / 2.0)], Stroke::new(1.0, p.text));
            }
        }
        pt.line_segment([pos2(mid, rect.top() + 22.0), pos2(mid, rect.bottom() - 8.0)], Stroke::new(1.0, p.line));
    }

    // ---------------------------------------------------------------- connections

    /// Connections: one drop-down per kind of data, and under it only the chosen provider's
    /// own login and status.
    pub fn ui_connect(&mut self, ui: &mut Ui) {
        let p = *pal();
        let inst = self.inst().clone();
        let link_dot = |ui: &mut Ui, l: &Link| {
            status_dot(
                ui,
                match l {
                    Link::On(_) => p.accent,
                    Link::Connecting(_) => p.gold,
                    Link::Failed(_) => p.sell,
                    Link::Off => p.muted,
                },
            );
        };
        let link_line = |ui: &mut Ui, l: &Link| {
            ui.add(egui::Label::new(egui::RichText::new(l.text()).size(11.5).color(if matches!(l, Link::Failed(_)) { p.sell } else { p.muted })).wrap());
        };
        ui.scope(|ui| {
            let width = (ui.available_width() - 4.0).min(360.0);

            // ------------------------------------------------ chart prices
            label_caps(ui, "Chart prices · CFD");
            let mut src = self.cfd_src;
            egui::ComboBox::from_id_salt("cfd-source").selected_text(src.label()).width(width).show_ui(ui, |ui| {
                for s in CfdSource::ALL {
                    ui.selectable_value(&mut src, s, s.label());
                }
            });
            if src != self.cfd_src {
                self.cfd_src = src;
                self.each_chart(|a| a.load_data(true));
            }
            ui.horizontal_wrapped(|ui| {
                status_dot(ui, if self.cfd_loading { p.gold } else if self.md.cfd.is_empty() || self.md.cfd_estimated { p.sell } else { p.accent });
                let txt = if self.cfd_loading { "Loading…".to_string() } else if self.md.cfd.is_empty() { self.cfd_err.clone().unwrap_or_else(|| "No data".into()) } else { self.md.cfd_note.clone() };
                ui.label(egui::RichText::new(txt).size(11.5).color(p.muted));
            });
            if self.cfd_tail > 0 {
                ui.label(egui::RichText::new(format!("This source has no live price for {}: the last {} candle(s) follow the live {} future, moved by the current basis.", inst.cfd, self.cfd_tail, self.md.fut_symbol)).size(11.0).color(p.gold));
            }
            match self.cfd_src {
                CfdSource::Exness => {
                    ui.add_space(6.0);
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Exness").font(theme::bold(13.5)).color(p.text));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| link_dot(ui, &self.exness.link));
                        });
                        let locked = self.exness.stop.is_some();
                        ui.add_enabled_ui(!locked, |ui| {
                            egui::Grid::new("exness").num_columns(2).spacing(vec2(10.0, 8.0)).show(ui, |ui| {
                                ui.label(egui::RichText::new("API key").color(p.muted));
                                ui.add(egui::TextEdit::singleline(&mut self.exness.key_id).hint_text("exnsk-…").font(theme::mono(11.0)).desired_width(190.0));
                                ui.end_row();
                                ui.label(egui::RichText::new("Private key").color(p.muted));
                                ui.add(egui::TextEdit::singleline(&mut self.exness.private_key).password(true).desired_width(190.0));
                                ui.end_row();
                                ui.label(egui::RichText::new("Account").color(p.muted));
                                ui.add(egui::TextEdit::singleline(&mut self.exness.account).hint_text("trading account number").font(theme::mono(11.0)).desired_width(190.0));
                                ui.end_row();
                                ui.label(egui::RichText::new("Gateway").color(p.muted));
                                ui.add(egui::TextEdit::singleline(&mut self.exness.gateway).hint_text("https://….exness.com").font(theme::mono(11.0)).desired_width(190.0));
                                ui.end_row();
                            });
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if locked {
                                if ui.button("Disconnect").clicked() {
                                    self.exness_disconnect();
                                }
                            } else if primary_button(ui, "Connect", p.accent, 96.0).clicked() {
                                self.store_logins();
                                self.exness_connect();
                                self.load_data(true);
                            }
                            if crate::secrets::available() && ui.checkbox(&mut self.remember.exness, "Remember").on_hover_text("The private key is stored encrypted for your Windows account; connects by itself at start.").changed() {
                                self.store_logins();
                            }
                        });
                        link_line(ui, &self.exness.link);
                        ui.label(egui::RichText::new("All four values are in your Exness Personal Area → Settings → API management (the gateway is in its DNS box). Orders go to Exness from the Trade panel, the chart and the DOM. A new order or a close asks first unless you switch that off in Settings → Trading; moving a stop, a target or a waiting order, and cancelling one, is sent at once.").size(11.0).color(p.muted));
                    });
                }
                CfdSource::AllTick => {
                    ui.add_space(6.0);
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("AllTick").font(theme::bold(13.5)).color(p.text));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| link_dot(ui, &self.alltick.link));
                        });
                        let locked = self.alltick.stop.is_some();
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Token").color(p.muted));
                            ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.alltick.token).password(true).desired_width(210.0));
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if locked {
                                if ui.button("Disconnect").clicked() {
                                    self.alltick_disconnect();
                                }
                            } else if primary_button(ui, "Connect", p.accent, 96.0).clicked() {
                                self.store_logins();
                                self.alltick_connect();
                                self.load_data(true);
                            }
                            if crate::secrets::available() && ui.checkbox(&mut self.remember.alltick, "Remember").on_hover_text("Stored encrypted for your Windows account; connects by itself at start.").changed() {
                                self.store_logins();
                            }
                        });
                        link_line(ui, &self.alltick.link);
                        ui.label(egui::RichText::new("Free plan: live quotes for 5 symbols at a time, one history request per 10 s, 500 bars per chart.").size(11.0).color(p.muted));
                    });
                }
                CfdSource::Oanda => {
                    ui.add_space(6.0);
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("OANDA v20").font(theme::bold(13.5)).color(p.text));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| link_dot(ui, &self.oanda.link));
                        });
                        let locked = self.oanda.stop.is_some();
                        ui.add_enabled_ui(!locked, |ui| {
                            ui.horizontal(|ui| {
                                ui.radio_value(&mut self.oanda.live, false, "Practice");
                                ui.radio_value(&mut self.oanda.live, true, "Live");
                            });
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("Token").color(p.muted));
                                ui.add(egui::TextEdit::singleline(&mut self.oanda.token).password(true).desired_width(210.0));
                            });
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if locked {
                                if ui.button("Disconnect").clicked() {
                                    self.oanda_disconnect();
                                }
                            } else if primary_button(ui, "Connect", p.accent, 96.0).clicked() {
                                self.store_logins();
                                self.oanda_connect();
                                self.load_data(true);
                            }
                            if crate::secrets::available() && ui.checkbox(&mut self.remember.oanda, "Remember").on_hover_text("Stored encrypted for your Windows account; connects by itself at start.").changed() {
                                self.store_logins();
                            }
                        });
                        link_line(ui, &self.oanda.link);
                        ui.label(egui::RichText::new("Create the token in your OANDA account under Manage API Access.").size(11.0).color(p.muted));
                    });
                }
                CfdSource::Dukascopy => {
                    ui.label(egui::RichText::new("History only: the last candle can be an hour behind, and bursts of requests get blocked for a few minutes.").size(11.0).color(p.muted));
                }
                CfdSource::Demo => {}
            }
            ui.add_space(16.0);

            // ------------------------------------------------ volume and order flow
            label_caps(ui, &format!("Volume & order flow · {} {}", inst.fut_root, inst.exchange));
            let mut src = self.fut_src;
            egui::ComboBox::from_id_salt("fut-source").selected_text(src.label()).width(width).show_ui(ui, |ui| {
                for s in FutSource::ALL {
                    ui.selectable_value(&mut src, s, s.label());
                }
            });
            if src != self.fut_src {
                self.fut_src = src;
                self.each_chart(|a| a.load_data(true));
            }
            if crate::binance::symbol_for(&inst).is_some() && self.fut_src != FutSource::Demo {
                let mut on = self.crypto_binance;
                ui.checkbox(&mut on, "Bitcoin volume from Binance (24/7)").on_hover_text("The CME future is shut from Friday evening to Sunday evening. Binance never closes and needs no account; untick to use the source above for bitcoin too.");
                if on != self.crypto_binance {
                    self.crypto_binance = on;
                    self.each_chart(|a| {
                        if crate::binance::symbol_for(a.inst()).is_some() {
                            a.md.fut.clear();
                            a.md.fine.clear();
                            a.md.trades.clear();
                            a.load_data(true);
                        }
                    });
                }
            }
            ui.horizontal_wrapped(|ui| {
                status_dot(ui, if self.fut_loading { p.gold } else if self.fut_err.is_some() || self.md.fut.is_empty() { p.sell } else { p.accent });
                let txt = if self.fut_loading {
                    "Loading…".to_string()
                } else {
                    self.fut_err.clone().unwrap_or_else(|| {
                        if !self.md.fut.is_empty() {
                            format!("{} · {}", self.md.fut_symbol, self.md.fut_note)
                        } else if self.fut_src == FutSource::Rithmic && self.rith.link.is_on() && !self.md.fut_symbol.is_empty() {
                            format!("Connected — no history for {} on this system, waiting for the first live trade", self.md.fut_symbol)
                        } else {
                            "No data".into()
                        }
                    })
                };
                ui.label(egui::RichText::new(txt).size(11.5).color(p.muted));
            });
            if self.binance_here() {
                link_line(ui, &self.bin_link);
                ui.label(egui::RichText::new("Free, no account: real volume and delta in BTC, every print and the best 20 levels of the book, live.").size(11.0).color(p.muted));
            }
            if self.fut_src == FutSource::Rithmic {
                ui.add_space(6.0);
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Rithmic").font(theme::bold(13.5)).color(p.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| link_dot(ui, &self.rith.link));
                    });
                    let locked = self.rith.client.is_some();
                    egui::Grid::new("rith").num_columns(2).spacing(vec2(10.0, 8.0)).show(ui, |ui| {
                        ui.label(egui::RichText::new("User").color(p.muted));
                        ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.rith.user).desired_width(190.0));
                        ui.end_row();
                        ui.label(egui::RichText::new("Password").color(p.muted));
                        ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.rith.password).password(true).desired_width(190.0));
                        ui.end_row();
                    });
                    // the gateway address and system rarely change: kept out of the way
                    egui::CollapsingHeader::new(egui::RichText::new(format!("Server · {}", self.rith.system)).size(11.5).color(p.muted)).id_salt("rith-server").show(ui, |ui| {
                        egui::Grid::new("rith-server-grid").num_columns(2).spacing(vec2(10.0, 8.0)).show(ui, |ui| {
                            ui.label(egui::RichText::new("Gateway").color(p.muted));
                            ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.rith.url).font(theme::mono(11.0)).desired_width(180.0));
                            ui.end_row();
                            ui.label(egui::RichText::new("System").color(p.muted));
                            ui.horizontal(|ui| {
                                ui.add_enabled_ui(!locked, |ui| {
                                    egui::ComboBox::from_id_salt("rsys").selected_text(self.rith.system.clone()).width(140.0).show_ui(ui, |ui| {
                                        for s in self.rith.systems.clone() {
                                            ui.selectable_value(&mut self.rith.system, s.clone(), s);
                                        }
                                    });
                                });
                                if icon_button(ui, Icon::Refresh, self.rith.systems_rx.is_some(), "Ask the gateway for its systems (no login needed)").clicked() && self.rith.systems_rx.is_none() {
                                    self.rithmic_fetch_systems();
                                }
                            });
                            ui.end_row();
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if locked {
                            if ui.button("Disconnect").clicked() {
                                self.rithmic_disconnect();
                            }
                        } else if primary_button(ui, "Connect", p.accent, 96.0).clicked() {
                            self.store_logins();
                            self.rithmic_connect();
                        }
                        if crate::secrets::available() && ui.checkbox(&mut self.remember.rithmic, "Remember").on_hover_text("The password is stored encrypted for your Windows account and reconnects by itself at start.").changed() {
                            self.store_logins();
                        }
                    });
                    link_line(ui, &self.rith.link);
                });
            } else if self.fut_src == FutSource::Delayed && !self.binance_here() {
                ui.label(egui::RichText::new("Free, about 10–15 minutes late; delta is estimated. Real delta, the tape and the order book need Rithmic.").size(11.0).color(p.muted));
            }
            ui.add_space(16.0);

            // ------------------------------------------------ options
            label_caps(ui, "Options · gamma");
            let mut s = self.opt_src;
            egui::ComboBox::from_id_salt("opt-source").selected_text(if s == OptSource::Demo { "Demo (simulated)" } else { "Free delayed (CBOE / Nasdaq)" }).width(width).show_ui(ui, |ui| {
                ui.selectable_value(&mut s, OptSource::Delayed, "Free delayed (CBOE / Nasdaq)");
                ui.selectable_value(&mut s, OptSource::Demo, "Demo (simulated)");
            });
            if s != self.opt_src {
                self.opt_src = s;
                self.load_chain();
            }
            ui.horizontal_wrapped(|ui| {
                status_dot(ui, if self.chain_loading { p.gold } else if self.expo.is_some() { p.accent } else { p.sell });
                ui.label(egui::RichText::new(&self.chain_status).size(11.5).color(p.muted));
            });
            ui.add_space(16.0);
            egui::CollapsingHeader::new(egui::RichText::new("How the mapping works").size(11.5).color(p.muted)).id_salt("mapping-help").show(ui, |ui| {
                ui.label(egui::RichText::new(format!("{} is charted from CFD prices. Volume, delta, profiles and the tape come from {} ({}) and are moved onto the CFD scale by the rolling median of their difference{}.", inst.cfd, inst.fut_root, inst.exchange, if inst.inverse { "; this future is quoted the other way round, so its prices are inverted and buy / sell swapped" } else { "" })).size(11.5).color(p.muted));
            });
        });
    }

    // ---------------------------------------------------------------- settings: trading

    /// The limits that block new orders once a day went badly.
    pub fn ui_risk_settings(&mut self, ui: &mut Ui) {
        let p = *pal();
        let day = self.risk_days.get(&self.risk_key()).cloned().unwrap_or_default();
        let locked = self.risk.on && day.locked.is_some();
        ui.add_enabled_ui(!locked, |ui| {
            ui.checkbox(&mut self.risk.on, "Block new orders past these limits");
            let num = |ui: &mut Ui, v: &mut f64, speed: f64, dec: usize, tip: &str| {
                ui.add(egui::DragValue::new(v).speed(speed).range(0.0..=1e9).fixed_decimals(dec)).on_hover_text(tip);
            };
            egui::Grid::new("risk-grid").num_columns(2).spacing(vec2(12.0, 6.0)).show(ui, |ui| {
                ui.label(egui::RichText::new("Loss in a day, USD").color(p.muted));
                num(ui, &mut self.risk.day_loss, 1.0, 0, "Closed and open result together. Once the day is down this much, new orders are blocked until the next day.");
                ui.end_row();
                ui.label(egui::RichText::new("Losing trades in a day").color(p.muted));
                num(ui, &mut self.risk.max_losses, 1.0, 0, "Counted on the paper account only: the Exness API does not list closed trades.");
                ui.end_row();
                ui.label(egui::RichText::new("Lots in one order").color(p.muted));
                num(ui, &mut self.risk.max_lots, 0.01, 2, "A larger order is refused.");
                ui.end_row();
                ui.label(egui::RichText::new("Positions and orders").color(p.muted));
                num(ui, &mut self.risk.max_open, 1.0, 0, "With this many open positions and waiting orders, a new one is refused.");
                ui.end_row();
            });
        });
        if let (true, Some(why)) = (self.risk.on, &day.locked) {
            ui.label(egui::RichText::new(format!("New orders are blocked until tomorrow: {}", why)).size(11.5).color(p.gold));
        }
        ui.label(egui::RichText::new(format!("0 switches a limit off. Closing a position and moving a stop are never blocked. A day runs by the chosen time zone ({}). After a limit is hit the limits cannot be changed until the next day.", fmt::tz_label())).size(11.5).color(p.muted));
    }

    /// Keys for buying, selling, closing and cancelling.
    pub fn ui_hotkey_settings(&mut self, ui: &mut Ui) {
        let p = *pal();
        egui::Grid::new("hotkey-grid").num_columns(2).spacing(vec2(12.0, 6.0)).show(ui, |ui| {
            for (k, name) in HOTKEY_ACTIONS.iter().enumerate() {
                ui.label(egui::RichText::new(*name).color(p.muted));
                let text = if self.hotkey_capture == Some(k) { "press a key…".to_string() } else { self.hotkeys[k].map(|h| h.label()).unwrap_or_else(|| "not set".into()) };
                if ui.button(egui::RichText::new(text).font(theme::mono(11.5))).on_hover_text("Click, then press the key (with Ctrl, Shift or Alt if you like). Esc leaves it as it is, Delete clears it.").clicked() {
                    self.hotkey_capture = if self.hotkey_capture == Some(k) { None } else { Some(k) };
                }
                ui.end_row();
            }
        });
        ui.label(egui::RichText::new("Buy and sell use the volume, stop, target and exit template of the Trade panel, on the account chosen there. A bound key no longer starts the symbol search. Keys do nothing while you type or a window is open.").size(11.5).color(p.muted));
        ui.label(egui::RichText::new(if self.ticket.confirm_orders { "On the Exness account a buy or sell key only fills in the confirmation card; closing by a key is off while confirmations are on." } else { "On the Exness account, with confirmations off, a key sends the order to the broker at once." }).size(11.5).color(p.gold));
    }

    /// Ready sets of exits: stop, target, breakeven and a following stop, in points.
    pub fn ui_exit_tpl_settings(&mut self, ui: &mut Ui) {
        let p = *pal();
        let inst = self.inst().clone();
        let point = 10f64.powi(-(inst.digits as i32));
        let mut delete = None;
        for k in 0..self.exit_tpls.len() {
            let chosen = self.ticket.tpl == Some(k);
            let t = &mut self.exit_tpls[k];
            card(ui, |ui| {
                ui.push_id(("exit-tpl", k), |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut t.name).desired_width(160.0));
                        if chosen {
                            ui.label(egui::RichText::new("in use").font(theme::mono(10.5)).color(p.accent));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Delete").clicked() {
                                delete = Some(k);
                            }
                        });
                    });
                    let num = |ui: &mut Ui, v: &mut f64, most: f64, tip: &str| {
                        ui.add(egui::DragValue::new(v).speed(1.0).range(0.0..=most).fixed_decimals(0)).on_hover_text(tip);
                    };
                    egui::Grid::new("exit-tpl-grid").num_columns(4).spacing(vec2(12.0, 6.0)).show(ui, |ui| {
                        ui.label(egui::RichText::new("Stop, points").color(p.sell));
                        num(ui, &mut t.sl, 1e7, "Distance of the stop from the entry. 0: no stop from the template.");
                        ui.label(egui::RichText::new("Target, points").color(p.buy));
                        num(ui, &mut t.tp, 1e7, "Distance of the target from the entry. 0: no target from the template.");
                        ui.end_row();
                        ui.label(egui::RichText::new("Breakeven after").color(p.muted));
                        num(ui, &mut t.be_after, 1e7, "Once the position is this many points in profit, the stop goes to the entry. 0: off.");
                        ui.label(egui::RichText::new("and lock in").color(p.muted));
                        let most = (t.be_after - 1.0).max(0.0);
                        t.be_plus = t.be_plus.min(most);
                        num(ui, &mut t.be_plus, most, "Points of profit kept when the stop goes to the entry (covers the spread and commission).");
                        ui.end_row();
                        ui.label(egui::RichText::new("Trail by").color(p.muted));
                        num(ui, &mut t.trail_by, 1e7, "The stop follows the price this many points behind and never goes back. 0: off.");
                        ui.label(egui::RichText::new("starting after").color(p.muted));
                        num(ui, &mut t.trail_after, 1e7, "Points of profit after which the stop begins to follow. 0: from the entry.");
                        ui.end_row();
                    });
                    ui.label(egui::RichText::new(format!("On {}: {}", inst.cfd, t.describe(point, inst.digits))).size(11.5).color(p.muted));
                });
            });
            ui.add_space(6.0);
        }
        if ui.button("New template").clicked() {
            self.exit_tpls.push(trade::ExitTemplate::new(format!("Template {}", self.exit_tpls.len() + 1)));
        }
        if let Some(k) = delete {
            self.exit_tpls.remove(k);
            self.ticket.tpl = match self.ticket.tpl {
                Some(c) if c == k => None,
                Some(c) if c > k => Some(c - 1),
                other => other,
            };
        }
        ui.label(egui::RichText::new("A template is chosen in the Trade panel and applies to every new order. A stop or target typed there wins over the template. On the Exness account the terminal moves the stop at the broker itself, which works only while the terminal is open, connected, and Exness prices are streaming.").size(11.5).color(p.muted));
    }

    /// Telegram for fired alerts.
    pub fn ui_telegram(&mut self, ui: &mut Ui) {
        let p = *pal();
        card(ui, |ui| {
            ui.checkbox(&mut self.tg.on, "Send fired alerts to Telegram").on_hover_text("When the price reaches an alert, your bot writes it to the chat below.");
            let busy = self.tg.busy;
            let mut token_left = false;
            egui::Grid::new("tg").num_columns(2).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
                ui.label(egui::RichText::new("Bot token").color(p.muted));
                // a token typed after "Remember" was ticked is kept as soon as the field is left
                token_left = ui.add(egui::TextEdit::singleline(&mut self.tg.token).password(true).desired_width(210.0)).lost_focus();
                ui.end_row();
                ui.label(egui::RichText::new("Chat id").color(p.muted));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.tg.chat).desired_width(120.0));
                    if ui.add_enabled(!busy && crate::telegram::valid_token(self.tg.token.trim()), egui::Button::new("Find")).on_hover_text("Write any message to your bot in Telegram first; this reads the chat it came from.").clicked() {
                        self.tg.find();
                    }
                });
                ui.end_row();
            });
            if token_left && self.tg.remember {
                self.store_logins();
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(!busy && self.tg.ready(), egui::Button::new("Send a test")).clicked() {
                    self.tg.test();
                    // a token typed after "Remember" was ticked is kept too
                    if self.tg.remember {
                        self.store_logins();
                    }
                }
                if crate::secrets::available() && ui.checkbox(&mut self.tg.remember, "Remember").on_hover_text("The token is stored encrypted for your Windows account. Without this it is forgotten when the terminal closes.").changed() {
                    self.store_logins();
                }
            });
            ui.label(egui::RichText::new("Make a bot with @BotFather in Telegram and paste its token here; it is sent only to api.telegram.org.").size(11.0).color(p.muted));
        });
    }
}
