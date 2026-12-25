use super::kit::{self, Icon, bold, c, regular};
use super::*;

fn state_name(s: OrderState) -> &'static str {
    match s {
        OrderState::Closed => t("Closed", "Закрито"),
        OrderState::Paid => t("In progress", "Виконується"),
        OrderState::Refunded => t("Refunded", "Повернення"),
    }
}

fn csv_cell(s: &str) -> String {
    // A leading =, +, - or @ would run as a formula in Excel.
    let s = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s.to_owned() };
    if s.contains([';', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

impl App {
    pub(super) fn orders_page(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let slot = self.side as usize;
        if !self.orders[slot].asked && self.conn == Conn::Online {
            self.orders[slot].asked = true;
            self.orders[slot].loading = true;
            tell(&FromUi::Orders { side: self.side, more: false });
        }
        egui::Frame::NONE.inner_margin(egui::Margin { left: 24, right: 20, top: 18, bottom: 8 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                let title = if self.side == Side::Sales {
                    t("My sales", "Мої продажі")
                } else {
                    t("My purchases", "Мої покупки")
                };
                kit::heading(ui, &th, title);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let list = &mut self.orders[slot];
                    if kit::icon_button(ui, &th, Icon::Refresh, t("Refresh", "Оновити")).clicked() && !list.loading {
                        list.loading = true;
                        tell(&FromUi::Orders { side: self.side, more: false });
                    }
                    let has = !self.orders[slot].items.is_empty();
                    if has && kit::icon_button(ui, &th, Icon::Download, t("Export as CSV", "Зберегти як CSV")).clicked()
                    {
                        self.pick(Pick::Csv);
                    }
                    if self.orders[slot].loading {
                        ui.add_space(6.0);
                        kit::spinner(ui, &th);
                    }
                });
            });
            if !self.orders[slot].items.is_empty() {
                ui.add_space(6.0);
                self.summary(ui);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let hint = t("Item, buyer or number", "Товар, покупець або номер");
                    kit::field(ui, &th, &mut self.order_search, hint, 210.0);
                    kit::choices(
                        ui,
                        &th,
                        &mut self.order_state,
                        &[
                            (None, t("All", "Усі")),
                            (Some(OrderState::Paid), state_name(OrderState::Paid)),
                            (Some(OrderState::Closed), state_name(OrderState::Closed)),
                            (Some(OrderState::Refunded), state_name(OrderState::Refunded)),
                        ],
                    );
                });
            }
        });
        self.order_table(ui);
    }

    /// A small table of sums, with the last two weeks drawn next to it.
    fn summary(&mut self, ui: &mut Ui) {
        const COL: f32 = 112.0;
        let th = self.theme.clone();
        let list = &self.orders[self.side as usize];
        let today = funpay_today();
        let since = |days: i64| list.items.iter().filter(move |o| o.day.is_some_and(|d| d > today - days));
        let spans = [(t("Today", "Сьогодні"), 1), (t("7 days", "7 днів"), 7), (t("30 days", "30 днів"), 30)];
        // One row per currency that occurs in the last 30 days.
        let currencies: Vec<String> = totals(since(30)).into_iter().map(|x| x.0).take(2).collect();
        let first = 86.0;
        let h = 22.0 * (2 + currencies.len().max(1)) as f32;
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(first + COL * 3.0, h), Sense::hover());
            let p = ui.painter();
            let cell = |col: usize, row: usize, text: &str, font: egui::FontId, color: Color32| {
                let x = if col == 0 { rect.left() } else { rect.left() + first + COL * col as f32 };
                let side = if col == 0 { egui::Align2::LEFT_TOP } else { egui::Align2::RIGHT_TOP };
                p.text(pos2(x, rect.top() + 22.0 * row as f32), side, text, font, color);
            };
            for (i, (name, days)) in spans.iter().enumerate() {
                cell(i + 1, 0, name, regular(13.0), c(th.muted));
                let sums = totals(since(*days));
                for (r, cur) in currencies.iter().enumerate() {
                    let v = sums.iter().find(|x| x.0 == *cur).map_or(0.0, |x| x.1);
                    let ink = c(if v > 0.0 { th.text } else { th.muted });
                    cell(i + 1, r + 1, &format!("{}\u{a0}{cur}", money(v)), bold(14.5), ink);
                }
                let row = 1 + currencies.len().max(1);
                cell(i + 1, row, &since(*days).count().to_string(), regular(14.0), c(th.text));
            }
            cell(0, 1, t("Sum", "Сума"), regular(13.0), c(th.muted));
            cell(0, 1 + currencies.len().max(1), t("Orders", "Замовлення"), regular(13.0), c(th.muted));
            ui.add_space(28.0);
            let w = ui.available_width().min(420.0);
            if w > 170.0 {
                let (plot, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                self.bars(ui, plot, today, currencies.first());
            }
        });
        if list.more {
            let note = format!("{} {}", t("Counted from the latest", "Пораховано з останніх"), list.items.len());
            kit::muted(ui, &th, &note);
        }
    }

    /// Fourteen days, one series, one color; exact values on hover.
    fn bars(&self, ui: &Ui, rect: Rect, today: i64, cur: Option<&String>) {
        const DAYS: i64 = 14;
        let th = &self.theme;
        let Some(cur) = cur else { return };
        let items = &self.orders[self.side as usize].items;
        let sums: Vec<(i64, f64, usize)> = (0..DAYS)
            .map(|i| {
                let d = today - DAYS + 1 + i;
                let mine =
                    || items.iter().filter(move |o| o.day == Some(d) && o.currency == *cur && o.state != OrderState::Refunded);
                (d, mine().map(|o| o.price).sum(), mine().count())
            })
            .collect();
        let max = sums.iter().map(|s| s.1).fold(0.0, f64::max);
        if max <= 0.0 {
            return;
        }
        let plot = Rect::from_min_max(rect.min + vec2(0.0, 17.0), rect.max - vec2(0.0, 19.0));
        let p = ui.painter();
        p.hline(plot.x_range(), plot.bottom(), Stroke::new(1.0, c(th.line)));
        let step = plot.width() / DAYS as f32;
        let best = sums.iter().position(|s| s.1 == max).unwrap_or(0);
        for (i, (day, sum, count)) in sums.iter().enumerate() {
            let x = plot.left() + step * (i as f32 + 0.5);
            let slot = Rect::from_center_size(pos2(x, rect.center().y), vec2(step, rect.height()));
            let r = ui.interact(slot, ui.scope_id().with(("bar", i)), Sense::hover());
            let h = (*sum / max) as f32 * plot.height();
            if h > 0.0 {
                let half = (step * 0.36).min(9.0);
                let bar = Rect::from_min_max(pos2(x - half, plot.bottom() - h.max(2.0)), pos2(x + half, plot.bottom()));
                let top = th.radius.min(4.0) as u8;
                let color = if r.hovered() { th.text } else { th.accent };
                p.rect_filled(bar, CornerRadius { nw: top, ne: top, sw: 0, se: 0 }, c(color));
                if i == best {
                    let g = p.layout_no_wrap(money(*sum), regular(12.0), c(th.text));
                    let x = (x - g.size().x / 2.0).clamp(plot.left(), plot.right() - g.size().x);
                    p.galley(pos2(x, bar.top() - 16.0), g, c(th.text));
                }
            }
            let (_, m, d) = civil_from_days(*day);
            let label = format!("{d:02}.{m:02}");
            let at = |x: f32, a| p.text(pos2(x, plot.bottom() + 3.0), a, &label, regular(12.0), c(th.muted));
            if i == 0 {
                at(plot.left(), egui::Align2::LEFT_TOP);
            } else if i as i64 == DAYS - 1 {
                at(plot.right(), egui::Align2::RIGHT_TOP);
            }
            r.on_hover_text_at_pointer(format!("{label}\n{}\u{a0}{cur}\n{}", money(*sum), crate::i18n::orders(*count)));
        }
    }

    fn filtered(&self) -> Vec<usize> {
        let q = self.order_search.trim().to_lowercase();
        let list = &self.orders[self.side as usize].items;
        (0..list.len())
            .filter(|&i| {
                let o = &list[i];
                self.order_state.is_none_or(|s| s == o.state)
                    && (q.is_empty() || [&o.title, &o.who, &o.id, &o.section].iter().any(|f| f.to_lowercase().contains(&q)))
            })
            .collect()
    }

    fn order_table(&mut self, ui: &mut Ui) {
        const ROW: f32 = 54.0;
        let th = self.theme.clone();
        let rows = self.filtered();
        let list = &mut self.orders[self.side as usize];
        if list.items.is_empty() {
            if let Some(why) = list.error.clone() {
                empty(ui, &th, t("Couldn't load orders", "Не вдалося завантажити замовлення"), &why);
            } else if !list.loading && list.asked {
                empty(ui, &th, t("No orders yet", "Поки немає замовлень"), "");
            }
            return;
        }
        let more = list.more;
        let count = rows.len() + usize::from(more || rows.is_empty());
        ui.spacing_mut().item_spacing.y = 0.0;
        // The site's columns: date and number, description, person, status, price.
        let cols = |rect: Rect| {
            let r = rect.right() - 24.0;
            (rect.left() + 24.0, rect.left() + 160.0, r - 366.0, r - 196.0, r)
        };
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        {
            let (date, item, who, state, price) = cols(head);
            let p = ui.painter();
            let put = |x: f32, side, text: &str| p.text(pos2(x, head.center().y), side, text, regular(13.0), c(th.muted));
            let l = egui::Align2::LEFT_CENTER;
            put(date, l, t("Date", "Дата"));
            put(item, l, t("Description", "Опис"));
            put(who, l, if self.side == Side::Sales { t("Buyer", "Покупець") } else { t("Seller", "Продавець") });
            put(state, l, t("Status", "Статус"));
            put(price, egui::Align2::RIGHT_CENTER, t("Price", "Ціна"));
        }
        let area = egui::ScrollArea::vertical().id_salt(("orders", self.side as u8)).auto_shrink([false, false]);
        area.show_rows(ui, ROW, count, |ui, range| {
            for i in range {
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                let Some(&idx) = rows.get(i) else {
                    self.table_foot(ui, rect, more, rows.is_empty());
                    continue;
                };
                let o = &self.orders[self.side as usize].items[idx];
                let p = ui.painter();
                let inner = Rect::from_min_max(rect.min + vec2(14.0, 0.0), rect.max - vec2(14.0, 0.0));
                if r.hovered() || r.has_focus() {
                    p.rect_filled(inner, CornerRadius::ZERO, c(th.raised));
                } else if o.state == OrderState::Paid {
                    // Orders that wait for me are tinted, as on the site.
                    p.rect_filled(inner, CornerRadius::ZERO, c(th.panel.mix(th.accent, 0.1)));
                }
                p.hline(rect.left() + 24.0..=rect.right() - 24.0, rect.top(), Stroke::new(1.0, c(th.line)));
                let (date, item, who, state, price) = cols(rect);
                let (up, down) = (rect.top() + 9.0, rect.top() + 29.0);
                let ink = c(if o.state == OrderState::Refunded { th.muted } else { th.text });
                let put = |x: f32, y: f32, g: std::sync::Arc<egui::Galley>| p.galley(pos2(x, y), g, ink);
                put(date, up, kit::one_line(p, &o.date_text, regular(13.0), c(th.text), 130.0));
                put(date, down, kit::one_line(p, &format!("#{}", o.id), regular(12.0), c(th.muted), 130.0));
                let title = if o.title.is_empty() { &o.section } else { &o.title };
                put(item, up, kit::one_line(p, title, regular(14.0), ink, who - item - 18.0));
                put(item, down, kit::one_line(p, &o.section, regular(12.0), c(th.muted), who - item - 18.0));
                let rank = if self.side == Side::Sales { self.rank(Some(o.who_id)) } else { None };
                let g = kit::one_line(p, &o.who, bold(14.0), c(rank.unwrap_or(th.text)), state - who - 14.0);
                put(who, rect.center().y - g.size().y / 2.0, g);
                let color = match o.state {
                    OrderState::Closed => kit::good(&th),
                    OrderState::Paid => c(th.accent),
                    OrderState::Refunded => kit::bad(&th),
                };
                let g = kit::one_line(p, state_name(o.state), regular(13.0), color, 104.0);
                put(state, rect.center().y - g.size().y / 2.0, g);
                let g = p.layout_no_wrap(format!("{}\u{a0}{}", money(o.price), o.currency), bold(14.0), ink);
                put(price - g.size().x, rect.center().y - g.size().y / 2.0, g);
                if r.on_hover_text(t("Open on funpay.com", "Відкрити на funpay.com")).clicked() {
                    platform::open_url(&format!("https://funpay.com/orders/{}/", crate::api::encode(&o.id)));
                }
            }
        });
    }

    fn table_foot(&mut self, ui: &mut Ui, rect: Rect, more: bool, nothing: bool) {
        let th = self.theme.clone();
        let side = self.side;
        let list = &mut self.orders[side as usize];
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(24.0, 11.0))), |ui| {
            ui.horizontal(|ui| {
                if nothing {
                    kit::muted(ui, &th, t("Nothing matches.", "Нічого не знайдено."));
                }
                if more {
                    ui.add_enabled_ui(!list.loading, |ui| {
                        if kit::button(ui, &th, t("Load older orders", "Завантажити старіші"), false).clicked()
                        {
                            list.loading = true;
                            tell(&FromUi::Orders { side, more: true });
                        }
                    });
                }
                if let Some(e) = &list.error {
                    kit::muted(ui, &th, e);
                }
            });
        });
    }

    pub(super) fn orders_csv(&self) -> String {
        // The byte order mark and `;` make Excel open it correctly in Ukraine.
        let mut out = String::from("\u{feff}");
        out.push_str(t(
            "Order;Date;Status;Title;Section;User;Price;Currency",
            "Замовлення;Дата;Статус;Опис;Розділ;Користувач;Ціна;Валюта",
        ));
        out.push_str("\r\n");
        for i in self.filtered() {
            let o = &self.orders[self.side as usize].items[i];
            let date = o.day.map_or_else(
                || o.date_text.clone(),
                |d| {
                    let (y, m, d) = civil_from_days(d);
                    format!("{y}-{m:02}-{d:02} {:02}:{:02}", o.minute / 60, o.minute % 60)
                },
            );
            let cells =
                [&*o.id, &date, state_name(o.state), &o.title, &o.section, &o.who, &format!("{:.2}", o.price), &o.currency];
            out.push_str(&cells.map(csv_cell).join(";"));
            out.push_str("\r\n");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_is_safe_to_open() {
        assert_eq!(csv_cell("=1+1"), "'=1+1");
        assert_eq!(csv_cell("a;b\"c"), "\"a;b\"\"c\"");
        assert_eq!(csv_cell("plain"), "plain");
    }
}
