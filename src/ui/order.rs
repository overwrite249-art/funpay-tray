//! One order: what was bought, what was handed over, and what can be done.
use super::kit::{self, Icon, bold, c, regular};
use super::orders::{state_color, state_name};
use super::reviews::row_of_stars;
use super::*;
use crate::api::encode;
use crate::order::{Action, Deed, Feedback, OrderPage, Param};
use crate::site::{Field, FieldKind, Posted, local};

#[derive(Default)]
pub(super) struct OrderView {
    id: String,
    /// Where the back button leads.
    from: Option<Page>,
    page: Option<OrderPage>,
    loading: bool,
    error: Option<String>,
    ask: Option<Ask>,
    edit: Option<Edit>,
    sent: Option<Sent>,
    /// Why FunPay refused the last action.
    refused: String,
    /// The newest chat message that names this order.
    news: i64,
}

/// A question before something is done that can't be taken back.
struct Ask {
    title: String,
    text: String,
    /// FunPay's own explanation.
    note: String,
    button: String,
    path: String,
    fields: Vec<Field>,
    done: &'static str,
}

/// A review or an answer being written.
struct Edit {
    stars: u8,
    text: String,
    /// Just opened, so it has to come into view.
    fresh: bool,
}

/// An action FunPay has not answered yet.
struct Sent {
    ticket: u32,
    id: String,
    done: &'static str,
}

/// The number in an address like `https://funpay.com/orders/ABCD1234/`.
pub(super) fn order_at(url: &str) -> Option<String> {
    let path = local(url)?;
    let id = path.strip_prefix("orders/")?.split(['/', '?']).next()?;
    (id.len() == 8 && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| id.to_owned())
}

fn hidden(name: &str, value: &str) -> Field {
    Field { name: name.into(), value: value.into(), kind: FieldKind::Hidden, ..Field::default() }
}

/// What a browser would send for these fields.
fn pairs(fields: &[Field]) -> Vec<(String, String)> {
    let sent = fields.iter().filter(|f| f.kind != FieldKind::Check || f.on);
    sent.map(|f| {
        let bare = f.kind == FieldKind::Check && f.value.is_empty();
        (f.name.clone(), if bare { "on".into() } else { f.value.clone() })
    })
    .collect()
}

/// Text of up to `width`. Laid out here, as labels in a row don't wrap.
fn laid_out(ui: &Ui, text: &str, ink: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), regular(14.0), ink, width);
    for s in &mut job.sections {
        s.format.line_height = Some(20.0);
    }
    ui.painter().layout_job(job)
}

/// Text to read, select and copy.
fn passage(ui: &mut Ui, text: &str, ink: Color32, width: f32) {
    let g = laid_out(ui, text, ink, width);
    let label = ui.add(egui::Label::new(g).selectable(true).sense(Sense::click()));
    label.context_menu(|ui| {
        if ui.button(t("Copy text", "Копіювати текст")).clicked() {
            ui.ctx().copy_text(text.to_owned());
            ui.close();
        }
    });
}

/// Five stars to choose from.
fn star_picker(ui: &mut Ui, th: &Theme, stars: &mut u8) {
    const SIDE: f32 = 30.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let left = ui.cursor().left();
        let row = Rect::from_min_size(ui.cursor().min, vec2(SIDE * 5.0, SIDE));
        // The row fills up to the star under the pointer.
        let over = ui.rect_contains_pointer(row).then(|| ui.input(|i| i.pointer.hover_pos())).flatten();
        let shown = over.map_or(*stars, |p| ((p.x - left) / SIDE).ceil().clamp(1.0, 5.0) as u8);
        for n in 1..=5 {
            let (rect, r) = ui.allocate_exact_size(Vec2::splat(SIDE), Sense::click());
            let ink = if n <= shown { kit::star(th) } else { c(th.panel.mix(th.text, 0.25)) };
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "★", regular(26.0), ink);
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, n == *stars, n.to_string()));
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *stars = n;
            }
        }
    });
}

impl App {
    /// Opens an order inside the app, from anywhere.
    pub(super) fn open_order(&mut self, id: &str) {
        if self.page != Page::Order {
            self.order.from = Some(self.page);
        }
        if self.order.id != id {
            // An answer still on its way is reported wherever the user is.
            let sent = self.order.sent.take();
            self.order = OrderView { id: id.to_owned(), from: self.order.from, sent, ..OrderView::default() };
        }
        self.page = Page::Order;
        self.load_order();
    }

    fn load_order(&mut self) {
        self.order.loading = true;
        self.order.news = self.order_news();
        tell(&FromUi::Order(self.order.id.clone()));
    }

    fn order_news(&self) -> i64 {
        self.chats.iter().filter(|ch| ch.last.contains(&self.order.id)).map(|ch| ch.last_id).max().unwrap_or(0)
    }

    pub(super) fn got_order(&mut self, _ctx: &egui::Context, id: String, answer: Result<OrderPage, String>) {
        if id != self.order.id {
            return;
        }
        self.order.loading = false;
        match answer {
            Ok(page) => {
                // The lists behind this page show the same order.
                for o in self.orders.iter_mut().flat_map(|l| &mut l.items).filter(|o| o.id == id) {
                    o.state = page.state;
                }
                if let Some(r) = &page.review {
                    self.reviews.learned(&id, r);
                }
                self.order.error = None;
                self.order.page = Some(page);
            }
            Err(e) => self.order.error = Some(e),
        }
    }

    fn send_order(&mut self, path: &str, mut fields: Vec<(String, String)>, done: &'static str) {
        if !fields.iter().any(|f| f.0 == "csrf_token") {
            fields.push(("csrf_token".into(), String::new()));
        }
        self.order.refused.clear();
        let ticket = self.post(Page::Order, path, fields);
        self.order.sent = Some(Sent { ticket, id: self.order.id.clone(), done });
    }

    /// The answer to a form this page sent with `post`.
    pub(super) fn order_posted(&mut self, ctx: &egui::Context, ticket: u32, answer: Result<Posted, String>) {
        let Some(sent) = self.order.sent.take_if(|s| s.ticket == ticket) else { return };
        let here = sent.id == self.order.id;
        let refused = match &answer {
            Ok(p) if p.error.is_empty() && p.errors.is_empty() => None,
            Ok(p) => {
                let all = std::iter::once(&p.error).chain(p.errors.iter().map(|e| &e.1)).filter(|e| !e.is_empty());
                Some(all.cloned().collect::<Vec<_>>().join("\n"))
            }
            Err(e) => Some(e.clone()),
        };
        if let Some(why) = refused {
            self.say(ctx, format!("#{}: {why}", sent.id));
            if here {
                self.order.refused = why;
            }
        } else {
            let answer = answer.unwrap_or_default();
            self.say(ctx, if answer.message.is_empty() { sent.done.to_owned() } else { answer.message });
            for l in &mut self.orders {
                l.asked = false;
            }
            self.money.asked = false;
            if here {
                self.order.edit = None;
            }
            let own = local(&answer.to).is_some_and(|p| p.is_empty() || p.starts_with("orders/"));
            if here && self.page == Page::Order && !answer.to.is_empty() && !own {
                self.go(&answer.to);
            }
        }
        // Even after an error the action may have gone through.
        if here {
            self.load_order();
        }
    }

    pub(super) fn order_page(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        if !self.order.loading && self.order.page.is_some() && self.order_news() > self.order.news {
            self.load_order();
        }
        let free =
            self.order.ask.is_none() && self.order.edit.is_none() && self.link.is_none() && !ui.ctx().egui_wants_keyboard_input();
        let mut back = free && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        egui::Frame::NONE.inner_margin(egui::Margin { left: 18, right: 20, top: 18, bottom: 6 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                back |= kit::icon_button(ui, &th, Icon::Back, t("Back", "Назад")).clicked();
                let id = self.order.id.clone();
                kit::heading(ui, &th, &format!("{} #{id}", t("Order", "Замовлення")));
                if kit::icon_button(ui, &th, Icon::Copy, t("Copy the number", "Копіювати номер")).clicked() {
                    self.copy(ui.ctx(), format!("#{id}"));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if kit::icon_button(ui, &th, Icon::Globe, t("Open on funpay.com", "Відкрити на funpay.com")).clicked()
                    {
                        self.order_outside();
                    }
                    let again = kit::icon_button(ui, &th, Icon::Refresh, t("Refresh", "Оновити")).clicked();
                    if again && !self.order.loading {
                        self.load_order();
                    }
                    if self.order.loading || self.order.sent.is_some() {
                        ui.add_space(6.0);
                        kit::spinner(ui, &th);
                    }
                });
            });
            let trouble = self.order.error.as_ref().filter(|_| self.order.page.is_some());
            for why in trouble.into_iter().chain(Some(&self.order.refused).filter(|r| !r.is_empty())) {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(why).font(bold(14.0)).color(kit::bad(&th)));
                });
            }
        });
        if back {
            self.page = self.order.from.unwrap_or(Page::Sales);
        }
        let Some(o) = self.order.page.take() else {
            if let Some(why) = self.order.error.clone().filter(|_| !self.order.loading) {
                empty(ui, &th, t("Couldn't load the order", "Не вдалося завантажити замовлення"), &why);
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    if kit::button(ui, &th, t("Try again", "Спробувати ще раз"), true).clicked() {
                        self.load_order();
                    }
                });
            }
            return;
        };
        egui::ScrollArea::vertical().id_salt(("order", &o.id)).auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::NONE.inner_margin(egui::Margin { left: 24, right: 24, top: 6, bottom: 26 }).show(ui, |ui| {
                ui.set_width(ui.available_width().min(760.0));
                self.order_body(ui, &th, &o);
            });
        });
        self.order.page = Some(o);
        self.order_ask(ui.ctx());
    }

    fn copy(&mut self, ctx: &egui::Context, text: String) {
        ctx.copy_text(text);
        self.say(ctx, t("Copied", "Скопійовано"));
    }

    fn order_outside(&self) {
        platform::open_url(&format!("https://funpay.com/orders/{}/", encode(&self.order.id)));
    }

    /// Whether it is my sale. If the page doesn't tell, the lists may.
    fn is_sale(&self, o: &OrderPage) -> bool {
        o.selling.unwrap_or_else(|| {
            let bought = self.orders[Side::Purchases as usize].items.iter().any(|x| x.id == o.id);
            !bought && self.order.from != Some(Page::Purchases)
        })
    }

    fn order_body(&mut self, ui: &mut Ui, th: &Theme, o: &OrderPage) {
        let sale = self.is_sale(o);
        if !o.title.is_empty() {
            let title = egui::RichText::new(&o.title).font(bold(16.0)).color(c(th.text));
            ui.add(egui::Label::new(title).wrap().selectable(true));
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            if !o.sum.is_empty() {
                ui.label(egui::RichText::new(&o.sum).font(bold(30.0)).color(c(th.text)));
            }
            let word = |ui: &mut Ui, s, text: &str| {
                ui.label(egui::RichText::new(text).font(bold(15.0)).color(state_color(th, s)));
            };
            for (s, text) in &o.words {
                word(ui, *s, text);
            }
            if o.words.is_empty() {
                word(ui, o.state, state_name(o.state));
            }
        });
        ui.add_space(8.0);
        self.order_person(ui, th, o, sale);
        self.order_deeds(ui, th, o, sale);
        if !o.params.is_empty() {
            kit::section(ui, th, "", |ui| {
                for p in o.params.iter().filter(|p| p.value != o.title) {
                    self.order_param(ui, th, p);
                }
            });
        }
        if !o.goods.is_empty() {
            let name = if o.goods_name.is_empty() { t("Delivered goods", "Виданий товар") } else { &o.goods_name };
            kit::section(ui, th, name, |ui| {
                let all = o.goods.join("\n");
                let block = egui::Frame::NONE.fill(c(th.base)).stroke(Stroke::new(1.0, c(th.line))).corner_radius(kit::round(th));
                block.inner_margin(12.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    passage(ui, &all, c(th.text), ui.available_width());
                });
                ui.add_space(2.0);
                if kit::button(ui, th, t("Copy", "Копіювати"), false).clicked() {
                    self.copy(ui.ctx(), all);
                }
            });
        }
        if !o.pictures.is_empty() {
            kit::section(ui, th, t("Pictures", "Зображення"), |ui| self.order_pictures(ui, th, o));
        }
        if let Some(r) = &o.review {
            kit::section(ui, th, t("Review", "Відгук"), |ui| self.order_review(ui, th, o, r, sale));
        }
        self.order_rest(ui, th, o, sale);
    }

    fn order_person(&mut self, ui: &mut Ui, th: &Theme, o: &OrderPage, sale: bool) {
        let who = &o.who;
        if who.name.is_empty() && o.node.is_empty() {
            return;
        }
        let me = self.me.id;
        let chat = self
            .chats
            .iter()
            .find(|ch| (!o.node.is_empty() && ch.node == o.node) || (who.id != 0 && peer_of(&ch.node, me) == Some(who.id)));
        let chat = chat.map(|ch| ch.id);
        let rank = self.rank(Some(who.id)).filter(|_| sale);
        let mut about = vec![if sale { t("Buyer", "Покупець") } else { t("Seller", "Продавець") }.to_owned()];
        if let Some(b) = self.buyers.get(&who.id).filter(|b| sale && b.orders > 0) {
            let spent = if b.spent.is_empty() { String::new() } else { format!(" ({})", b.spent) };
            about.push(crate::i18n::orders(b.orders as usize) + &spent);
        }
        if !who.seen.is_empty() {
            about.push(who.seen.clone());
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (face, _) = ui.allocate_exact_size(Vec2::splat(42.0), Sense::hover());
            kit::face(ui, th, &mut self.images, &who.avatar, &who.name, face.shrink(1.0), rank);
            if who.online {
                kit::dot(ui.painter(), face.right_bottom() - Vec2::splat(6.0), 4.5, kit::good(th), c(th.panel));
            }
            let room = (ui.available_width() - 190.0).max(120.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.set_width(room);
                ui.add_space(2.0);
                let g = kit::one_line(ui.painter(), &who.name, bold(15.0), c(rank.unwrap_or(th.text)), room);
                let name = ui.add(egui::Label::new(g).selectable(false).sense(Sense::click()));
                let name = name.on_hover_cursor(egui::CursorIcon::PointingHand);
                if who.id != 0 && name.on_hover_text(t("Open the profile", "Відкрити профіль")).clicked() {
                    self.go(&format!("users/{}/", who.id));
                }
                let g = kit::one_line(ui.painter(), &about.join(", "), regular(13.0), c(th.muted), room);
                ui.add(egui::Label::new(g).selectable(false)).on_hover_text(about.join(", "));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let r = kit::button(ui, th, t("Open the chat", "Відкрити чат"), false);
                if r.clicked() {
                    if chat.is_some() {
                        self.page = Page::Chats;
                        self.open_chat(chat);
                    } else {
                        let node = if o.node.is_empty() {
                            format!("users-{}-{}", me.min(who.id), me.max(who.id))
                        } else {
                            o.node.clone()
                        };
                        self.talk(&node, &who.name);
                    }
                }
            });
        });
    }

    /// Refunding, confirming and whatever else FunPay offers for an order.
    fn order_deeds(&mut self, ui: &mut Ui, th: &Theme, o: &OrderPage, sale: bool) {
        // Confirming always exists for an open purchase, so never leave it out.
        let elsewhere = !sale && o.state == OrderState::Paid && !o.actions.iter().any(|a| a.deed == Deed::Confirm);
        let list: Vec<&Action> = o.actions.iter().filter(|a| a.path.starts_with("orders/")).collect();
        if list.is_empty() && !elsewhere {
            return;
        }
        ui.add_space(10.0);
        ui.add_enabled_ui(self.order.sent.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                for a in list {
                    let label = match a.deed {
                        Deed::Refund => t("Refund the buyer", "Повернути гроші"),
                        Deed::Confirm => t("Confirm receipt", "Підтвердити виконання"),
                        Deed::Other => &a.label,
                    };
                    if kit::button(ui, th, label, a.deed == Deed::Confirm).clicked() {
                        self.order.ask = Some(question(o, a, sale));
                    }
                }
                if elsewhere && kit::button(ui, th, t("Confirm on funpay.com", "Підтвердити на funpay.com"), true).clicked()
                {
                    self.order_outside();
                }
            });
        });
    }

    fn order_param(&mut self, ui: &mut Ui, th: &Theme, p: &Param) {
        const NAME: f32 = 190.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let g = ui.painter().layout(p.name.clone(), regular(14.0), c(th.muted), NAME - 16.0);
            let (rect, _) = ui.allocate_exact_size(vec2(NAME, g.size().y.max(20.0)), Sense::hover());
            ui.painter().galley(rect.min + vec2(0.0, 1.0), g, c(th.muted));
            let width = ui.available_width();
            let bare = p.value.starts_with("http") && !p.value.contains(char::is_whitespace);
            let to = if p.link.is_empty() && bare { &p.value } else { &p.link };
            if to.is_empty() || p.value.contains('\n') {
                passage(ui, &p.value, c(th.text), width);
                return;
            }
            let accent = c(if th.accent.contrast(th.panel) >= 3.0 { th.accent } else { th.text });
            let text = laid_out(ui, &p.value, accent, width);
            let r = ui.add(egui::Label::new(text).selectable(false).sense(Sense::click()));
            r.context_menu(|ui| {
                if ui.button(t("Copy text", "Копіювати текст")).clicked() {
                    ui.ctx().copy_text(p.value.clone());
                    ui.close();
                }
            });
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.go(to);
            }
        });
    }

    fn order_pictures(&mut self, ui: &mut Ui, th: &Theme, o: &OrderPage) {
        ui.horizontal_wrapped(|ui| {
            for (small, large) in &o.pictures {
                let tex = self.images.get(ui.ctx(), small, 320);
                let size = tex.as_ref().map_or(vec2(96.0, 96.0), |x| {
                    let s = x.resolution_vec2();
                    s * (96.0 / s.y).min(220.0 / s.x)
                });
                let (rect, r) = ui.allocate_exact_size(size, Sense::click());
                match tex {
                    Some(x) => egui::Image::new((x.id(), size)).corner_radius(kit::round(th)).paint_at(ui, rect),
                    None => drop(ui.painter().rect_filled(rect, kit::round(th), c(th.raised))),
                }
                let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.clicked() && kit::trusted_host(large) {
                    platform::open_url(large);
                }
            }
        });
    }

    fn order_review(&mut self, ui: &mut Ui, th: &Theme, o: &OrderPage, r: &Feedback, sale: bool) {
        let width = ui.available_width().min(660.0);
        let muted = |s: &str| egui::RichText::new(s).font(regular(13.0)).color(c(th.muted));
        let written = r.stars > 0 || !r.text.is_empty();
        if written || !r.remark.is_empty() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if r.stars > 0 {
                    ui.label(row_of_stars(th, r.stars, 18.0)).on_hover_text(format!("{} {}", r.stars, t("out of 5", "з 5")));
                }
                ui.label(muted(&r.date));
                if !r.remark.is_empty() {
                    ui.label(egui::RichText::new(&r.remark).font(bold(13.0)).color(kit::bad(th)));
                }
            });
        }
        match (r.text.is_empty(), written) {
            (false, _) => passage(ui, &r.text, c(th.text), width),
            (_, true) => passage(ui, t("Only stars, no text", "Лише оцінка, без тексту"), c(th.muted), width),
            _ => passage(ui, t("No review yet", "Відгуку поки немає"), c(th.muted), width),
        }
        // While a text is being written, its editor stands in its place.
        if !sale {
            self.order_text(ui, th, o, r, sale);
        }
        if !r.reply.is_empty() && !(sale && self.order.edit.is_some()) {
            ui.add_space(4.0);
            let top = ui.cursor().min;
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.label(muted(if sale {
                        t("Your answer", "Ваша відповідь")
                    } else {
                        t("The seller's answer", "Відповідь продавця")
                    }));
                    passage(ui, &r.reply, c(th.text), width - 14.0);
                });
            });
            let bar = Rect::from_min_max(top, pos2(top.x + 2.0, ui.min_rect().bottom()));
            ui.painter().rect_filled(bar, CornerRadius::ZERO, c(th.line));
        }
        if sale {
            self.order_text(ui, th, o, r, sale);
        }
        if let Some((hide, label)) = &r.hide {
            let label = if label.is_empty() { t("Hide the review", "Приховати відгук") } else { label };
            ui.add_enabled_ui(self.order.sent.is_none(), |ui| {
                if kit::button(ui, th, label, false).clicked() {
                    self.order.ask = Some(Ask {
                        title: format!("{label}?"),
                        text: t("FunPay will do this right away.", "FunPay зробить це одразу.").into(),
                        note: String::new(),
                        button: label.to_owned(),
                        path: "orders/reviewHide".into(),
                        fields: vec![hidden("hide", hide), hidden("orderId", &o.id)],
                        done: t("Done", "Готово"),
                    });
                }
            });
        }
    }

    /// My own review or answer: the editor, or the buttons that lead to it.
    fn order_text(&mut self, ui: &mut Ui, th: &Theme, o: &OrderPage, r: &Feedback, sale: bool) {
        let written = r.stars > 0 || !r.text.is_empty();
        let (rights, exists) = if sale { (&r.on_reply, !r.reply.is_empty()) } else { (&r.on_review, written) };
        let author = [rights.author, o.me, self.me.id].into_iter().find(|&id| id != 0).unwrap_or(0).to_string();
        let idle = self.order.sent.is_none();
        if !rights.write && !(rights.delete && exists) {
            return;
        }
        let Some(mut edit) = self.order.edit.take() else {
            ui.add_enabled_ui(idle, |ui| {
                ui.horizontal(|ui| {
                    let waits = !sale && o.actions.iter().any(|a| a.deed == Deed::Confirm);
                    let label = match (exists, sale) {
                        (true, _) => t("Edit", "Змінити"),
                        (_, true) => t("Answer the review", "Відповісти на відгук"),
                        _ => t("Write a review", "Написати відгук"),
                    };
                    if rights.write && kit::button(ui, th, label, !exists && !waits).clicked() {
                        let text = if sale { &r.reply } else { &r.text };
                        self.order.edit = Some(Edit { stars: r.stars, text: text.clone(), fresh: true });
                    }
                    if rights.delete && exists && kit::button(ui, th, t("Delete", "Видалити"), false).clicked() {
                        let title = if sale {
                            t("Delete your answer?", "Видалити вашу відповідь?")
                        } else {
                            t("Delete your review?", "Видалити ваш відгук?")
                        };
                        let text = t("The text will disappear from order #{id}.", "Текст зникне із замовлення #{id}.");
                        self.order.ask = Some(Ask {
                            title: title.into(),
                            text: fill(text, &[("{id}", &o.id)]),
                            note: String::new(),
                            button: t("Delete", "Видалити").into(),
                            path: "orders/reviewDelete".into(),
                            fields: vec![hidden("authorId", &author), hidden("orderId", &o.id)],
                            done: t("Deleted", "Видалено"),
                        });
                    }
                });
            });
            return;
        };
        ui.add_space(6.0);
        if !sale {
            star_picker(ui, th, &mut edit.stars);
        }
        let hint = if sale {
            t("Your answer", "Ваша відповідь")
        } else {
            t("How did it go?", "Як усе пройшло?")
        };
        let field = egui::TextEdit::multiline(&mut edit.text)
            .hint_text(egui::RichText::new(hint).color(c(th.muted)))
            .font(regular(14.0))
            .margin(vec2(10.0, 8.0))
            .desired_rows(4)
            .desired_width(ui.available_width().min(600.0));
        let field = ui.add(field);
        kit::edit_menu(&field);
        let ready = if sale { !edit.text.trim().is_empty() } else { edit.stars > 0 };
        let mut keep = true;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(idle && ready, |ui| {
                let label = if exists { t("Save", "Зберегти") } else { t("Publish", "Опублікувати") };
                if kit::button(ui, th, label, true).clicked() {
                    // The site sends an answer with an empty rating.
                    let rating = if sale { String::new() } else { edit.stars.to_string() };
                    let (title, text, done) = if sale {
                        (
                            t("Publish this answer?", "Опублікувати цю відповідь?"),
                            t("Everyone will see it under the review.", "Її побачать усі під відгуком."),
                            t("Answer published", "Відповідь опубліковано"),
                        )
                    } else {
                        (
                            t("Publish this review?", "Опублікувати цей відгук?"),
                            t("Everyone will see it on the seller's page.", "Його побачать усі на сторінці продавця."),
                            t("Review published", "Відгук опубліковано"),
                        )
                    };
                    self.order.ask = Some(Ask {
                        title: title.into(),
                        text: text.into(),
                        note: String::new(),
                        button: label.into(),
                        path: "orders/review".into(),
                        fields: vec![
                            hidden("authorId", &author),
                            hidden("text", edit.text.trim()),
                            hidden("rating", &rating),
                            hidden("orderId", &o.id),
                        ],
                        done,
                    });
                }
            });
            keep = !kit::button(ui, th, t("Cancel", "Скасувати"), false).clicked();
            if !ready && !sale {
                kit::muted(ui, th, t("Choose the stars first.", "Спершу оберіть оцінку."));
            }
        });
        if std::mem::take(&mut edit.fresh) {
            field.request_focus();
            let bottom = ui.cursor().top() + 12.0;
            ui.scroll_to_rect(Rect::from_min_max(field.rect.min, pos2(field.rect.max.x, bottom)), None);
        }
        if keep {
            self.order.edit = Some(edit);
        }
    }

    /// What else FunPay offers here, such as a complaint.
    fn order_rest(&mut self, ui: &mut Ui, th: &Theme, o: &OrderPage, sale: bool) {
        let rest: Vec<&Action> = o.actions.iter().filter(|a| !a.path.starts_with("orders/") && !a.label.is_empty()).collect();
        if rest.is_empty() && o.links.is_empty() {
            return;
        }
        kit::section(ui, th, "", |ui| {
            ui.horizontal_wrapped(|ui| {
                for a in rest {
                    if kit::button(ui, th, &a.label, false).clicked() {
                        self.order.ask = Some(question(o, a, sale));
                    }
                }
                for (label, to) in &o.links {
                    if kit::button(ui, th, label, false).clicked() {
                        self.go(to);
                    }
                }
            });
        });
    }

    fn order_ask(&mut self, ctx: &egui::Context) {
        let Some(mut ask) = self.order.ask.take() else { return };
        let th = self.theme.clone();
        let mut go = false;
        let m = egui::Modal::new(egui::Id::unique("order-ask")).frame(kit::dialog(&th)).show(ctx, |ui| {
            ui.set_width(420.0);
            kit::heading(ui, &th, &ask.title);
            ui.add_space(4.0);
            ui.add(egui::Label::new(egui::RichText::new(&ask.text).size(14.0).color(c(th.text))).wrap());
            if !ask.note.is_empty() {
                kit::muted(ui, &th, &ask.note);
            }
            for f in &mut ask.fields {
                field(ui, &th, f);
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if kit::button(ui, &th, &ask.button, true).clicked() {
                    go = true;
                    ui.close();
                }
                if kit::button(ui, &th, t("Cancel", "Скасувати"), false).clicked() {
                    ui.close();
                }
            });
        });
        if go {
            self.send_order(&ask.path, pairs(&ask.fields), ask.done);
        } else if !m.should_close() {
            self.order.ask = Some(ask);
        }
    }
}

/// One field of a form this app doesn't know.
fn field(ui: &mut Ui, th: &Theme, f: &mut Field) {
    if f.kind == FieldKind::Hidden {
        return;
    }
    ui.add_space(4.0);
    if !f.label.is_empty() && f.kind != FieldKind::Check {
        kit::muted(ui, th, &f.label);
    }
    match &f.kind {
        FieldKind::Check => drop(kit::check(ui, th, &mut f.on, &f.label, "")),
        FieldKind::Choice(options) => {
            let shown = options.iter().find(|o| o.0 == f.value).map_or("", |o| &o.1);
            egui::ComboBox::from_id_salt(&f.name).selected_text(shown).width(260.0).show_ui(ui, |ui| {
                for (value, label) in options {
                    ui.selectable_value(&mut f.value, value.clone(), label);
                }
            });
        }
        FieldKind::Long => {
            let edit = egui::TextEdit::multiline(&mut f.value).margin(vec2(10.0, 8.0)).desired_rows(3);
            kit::edit_menu(&ui.add(edit.hint_text(&f.hint).desired_width(400.0)));
        }
        kind => {
            let edit = egui::TextEdit::singleline(&mut f.value).password(*kind == FieldKind::Secret).margin(vec2(10.0, 7.0));
            kit::edit_menu(&ui.add(edit.hint_text(&f.hint).desired_width(260.0)));
        }
    }
}

fn question(o: &OrderPage, a: &Action, sale: bool) -> Ask {
    let name = |unknown: &'static str| if o.who.name.is_empty() { unknown.to_owned() } else { o.who.name.clone() };
    let sum = if o.sum.is_empty() { t("the money", "гроші").to_owned() } else { o.sum.clone() };
    let (title, text, button, who, done) = match a.deed {
        Deed::Refund => (
            t("Refund this order?", "Повернути гроші за замовлення?"),
            t(
                "{name} will get {sum} back for order #{id}, and you will not keep the money for it. This cannot be undone here.",
                "{name} отримає назад {sum} за замовлення #{id}, і гроші за нього у вас не залишаться. Скасувати повернення тут не можна.",
            ),
            t("Refund {sum}", "Повернути {sum}"),
            name(t("The buyer", "Покупець")),
            t("The money goes back to the buyer", "Гроші повертаються покупцеві"),
        ),
        Deed::Confirm => (
            t("Did you get everything?", "Ви все отримали?"),
            t(
                "FunPay will pay {sum} to {name} for order #{id}. Confirm only after you have checked everything. This cannot be undone here.",
                "FunPay передасть {sum} продавцю {name} за замовлення #{id}. Підтверджуйте, лише коли все перевірили. Скасувати це тут не можна.",
            ),
            t("Confirm receipt", "Підтвердити виконання"),
            name(t("the seller", "")),
            t("Order confirmed", "Замовлення підтверджено"),
        ),
        Deed::Other => (
            a.label.as_str(),
            t("Order #{id}, {name}. FunPay will do this right away.", "Замовлення #{id}, {name}. FunPay зробить це одразу."),
            a.label.as_str(),
            name(if sale { t("buyer", "покупець") } else { t("seller", "продавець") }),
            t("Done", "Готово"),
        ),
    };
    let words = [("{name}", who.as_str()), ("{sum}", sum.as_str()), ("{id}", o.id.as_str())];
    Ask {
        title: title.to_owned(),
        text: fill(text, &words).replace("  ", " "),
        note: a.note.clone(),
        button: fill(button, &words),
        path: a.path.clone(),
        fields: a.fields.clone(),
        done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_in_addresses() {
        assert_eq!(order_at("https://funpay.com/uk/orders/ABCD1234/").as_deref(), Some("ABCD1234"));
        assert_eq!(order_at("orders/ABCD1234").as_deref(), Some("ABCD1234"));
        assert_eq!(order_at("https://funpay.com/orders/trade"), None);
        assert_eq!(order_at("https://evil.io/orders/ABCD1234/"), None);
    }
}
