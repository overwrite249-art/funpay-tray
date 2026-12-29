use super::kit::{self, Icon, bold, c, regular};
use super::*;

impl App {
    pub(super) fn reload_money(&mut self) {
        self.ask_money(false);
    }

    fn ask_money(&mut self, more: bool) {
        self.money.loading = true;
        self.money.asked = true;
        tell(&FromUi::Finances { kind: self.money.kind, more });
    }

    pub(super) fn finances_page(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        if !self.money.asked && self.conn == Conn::Online {
            self.ask_money(false);
        }
        egui::Frame::NONE.inner_margin(egui::Margin { left: 24, right: 20, top: 18, bottom: 8 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                kit::heading(ui, &th, t("Finances", "Фінанси"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if kit::icon_button(ui, &th, Icon::Refresh, t("Refresh", "Оновити")).clicked() && !self.money.loading {
                        self.ask_money(false);
                    }
                    if self.money.loading {
                        kit::spinner(ui, &th);
                    }
                });
            });
            ui.add_space(6.0);
            self.balances(ui);
            ui.add_space(12.0);
            let mut kind = self.money.kind;
            let items = [
                (MoneyKind::All, t("All", "Усі")),
                (MoneyKind::Orders, t("Orders", "Замовлення")),
                (MoneyKind::Withdrawals, t("Withdrawals", "Виведення")),
                (MoneyKind::TopUps, t("Top-ups", "Поповнення")),
                (MoneyKind::Other, t("Other", "Інше")),
            ];
            if kit::choices(ui, &th, &mut kind, &items) {
                self.money.kind = kind;
                self.money.items.clear();
                self.money.more = false;
                self.ask_money(false);
            }
        });
        self.money_table(ui);
    }

    /// Every currency with its total and what can be withdrawn right now.
    fn balances(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 34.0;
            if self.money.balances.is_empty() {
                for b in &self.me.balances {
                    ui.label(egui::RichText::new(b).font(bold(20.0)).color(c(th.text)));
                }
            }
            for (cur, total, free) in &self.money.balances {
                let sum = ui.painter().layout_no_wrap(format!("{}\u{a0}{cur}", money(*total)), bold(20.0), c(th.text));
                let note = match free {
                    Some(f) if (f - total).abs() > 0.004 => format!("{} {}\u{a0}{cur}", t("available", "доступно"), money(*f)),
                    _ => t("all available", "усе доступно").to_owned(),
                };
                let note = ui.painter().layout_no_wrap(note, regular(13.0), c(th.muted));
                let (rect, _) = ui.allocate_exact_size(vec2(sum.size().x.max(note.size().x), 46.0), Sense::hover());
                ui.painter().galley(rect.min, sum, c(th.text));
                ui.painter().galley(pos2(rect.left(), rect.top() + 27.0), note, c(th.muted));
            }
            if kit::button(ui, &th, t("Withdraw", "Вивести"), false).clicked() {
                self.open_withdrawal();
            }
        });
    }

    fn money_table(&mut self, ui: &mut Ui) {
        const ROW: f32 = 46.0;
        let th = self.theme.clone();
        if self.money.items.is_empty() {
            if let Some(why) = self.money.error.clone() {
                empty(ui, &th, t("Couldn't load finances", "Не вдалося завантажити фінанси"), &why);
            } else if !self.money.loading && self.money.asked {
                empty(ui, &th, t("Nothing here yet", "Тут поки порожньо"), "");
            }
            return;
        }
        let cols = |rect: Rect| (rect.left() + 24.0, rect.left() + 190.0, rect.right() - 250.0, rect.right() - 24.0);
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        {
            let (date, title, state, sum) = cols(head);
            let p = ui.painter();
            let put = |x: f32, side, text: &str| p.text(pos2(x, head.center().y), side, text, regular(13.0), c(th.muted));
            let l = egui::Align2::LEFT_CENTER;
            put(date, l, t("Date", "Дата"));
            put(title, l, t("Description", "Опис"));
            put(state, l, t("Status", "Статус"));
            put(sum, egui::Align2::RIGHT_CENTER, t("Amount", "Сума"));
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let rows = self.money.items.len();
        let count = rows + usize::from(self.money.more);
        let mut ask = false;
        let mut details = None;
        egui::ScrollArea::vertical().id_salt(("money", self.money.kind as u8)).auto_shrink([false, false]).show_rows(
            ui,
            ROW,
            count,
            |ui, range| {
                for i in range {
                    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                    let Some(m) = self.money.items.get(i) else {
                        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(24.0, 7.0))), |ui| {
                            ui.horizontal(|ui| {
                                ui.add_enabled_ui(!self.money.loading, |ui| {
                                    ask |= kit::button(ui, &th, t("Show more", "Показати ще"), false).clicked();
                                });
                                if let Some(e) = &self.money.error {
                                    kit::muted(ui, &th, e);
                                }
                            });
                        });
                        continue;
                    };
                    let (date, title, state, sum) = cols(rect);
                    let p = ui.painter();
                    let inner = rect.left() + 24.0..=rect.right() - 24.0;
                    if (r.hovered() || r.has_focus()) && !m.id.is_empty() {
                        p.rect_filled(rect.shrink2(vec2(14.0, 0.0)), CornerRadius::ZERO, c(th.raised));
                    }
                    if r.clicked() && !m.id.is_empty() {
                        details = Some((m.id.clone(), crate::api::order_of(&m.title)));
                    }
                    p.hline(inner, rect.top(), Stroke::new(1.0, c(th.line)));
                    let mid = rect.center().y;
                    let put = |x: f32, g: std::sync::Arc<egui::Galley>| p.galley(pos2(x, mid - g.size().y / 2.0), g, c(th.text));
                    let gone = m.state == MoneyState::Cancelled;
                    put(date, kit::one_line(p, &m.date_text, regular(13.0), c(th.muted), title - date - 12.0));
                    let g =
                        kit::one_line(p, &m.title, regular(14.0), c(if gone { th.muted } else { th.text }), state - title - 16.0);
                    let end = title + g.size().x + 12.0;
                    put(title, g);
                    if !m.note.is_empty() && state - end > 50.0 {
                        put(end, kit::one_line(p, &m.note, regular(13.0), c(th.muted), state - end - 14.0));
                    }
                    let color = match m.state {
                        MoneyState::Done => c(th.muted),
                        MoneyState::Waiting => c(th.accent),
                        MoneyState::Cancelled => kit::bad(&th),
                    };
                    let word = if m.state_text.is_empty() { "" } else { m.state_text.as_str() };
                    put(state, kit::one_line(p, word, regular(13.0), color, 116.0));
                    let sign = if m.amount > 0.0 { "+" } else { "" };
                    let ink = if gone {
                        c(th.muted)
                    } else if m.amount > 0.0 {
                        kit::good(&th)
                    } else {
                        c(th.text)
                    };
                    let text = format!("{sign}{}\u{a0}{}", money(m.amount).replace('-', "\u{2212}"), m.currency);
                    let g = p.layout_no_wrap(text, bold(14.0), ink);
                    put(sum - g.size().x, g);
                }
            },
        );
        if ask {
            self.ask_money(true);
        }
        match details {
            Some((_, Some(order))) => self.open_order(&order),
            Some((id, None)) => self.go(&format!("users/transaction?id={}", crate::api::encode(&id))),
            None => {}
        }
    }
}
