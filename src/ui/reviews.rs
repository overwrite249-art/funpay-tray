//! What buyers wrote about this account, with the rating on top.
use super::kit::{self, Icon, bold, c, regular};
use super::*;

/// Pages to look through for a review asked for in a chat.
const FAR: u8 = 6;

#[derive(Default)]
pub(super) struct ReviewList {
    /// Only reviews with this many stars; 0 means all.
    stars: u8,
    rating: Rating,
    items: Vec<Review>,
    /// Orders whose reviews are highlighted: new ones, or the one asked for.
    marked: Vec<String>,
    /// The order whose review is wanted, and how many more pages to read.
    wanted: Option<(String, u8)>,
    more: bool,
    loading: bool,
    asked: bool,
    error: Option<String>,
    /// Heights as last drawn at `width`, so rows out of sight can be skipped.
    heights: Vec<f32>,
    width: f32,
}

impl ReviewList {
    /// Takes note of an answer; `false` if it holds nothing to show.
    pub(super) fn arrived(&mut self, stars: u8, rating: Option<Rating>, error: Option<String>) -> bool {
        // An answer for a filter the user has already left.
        if stars != self.stars {
            return false;
        }
        self.loading = false;
        self.error = error;
        if let Some(r) = rating {
            self.rating = r;
        }
        if self.error.is_some() {
            self.wanted = None;
        }
        self.error.is_none()
    }

    /// The order's own page shows the review and the answer as they are now.
    pub(super) fn learned(&mut self, order: &str, now: &crate::order::Feedback) {
        for r in self.items.iter_mut().filter(|r| r.order == order && now.stars > 0) {
            (r.stars, r.text, r.reply) = (now.stars, now.text.clone(), now.reply.clone());
            self.heights.clear();
        }
    }
}

pub(super) fn row_of_stars(th: &Theme, stars: u8, size: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let part = |color| egui::TextFormat { font_id: regular(size), color, ..Default::default() };
    let n = usize::from(stars.min(5));
    job.append(&"★".repeat(n), 0.0, part(kit::star(th)));
    job.append(&"★".repeat(5 - n), 0.0, part(c(th.panel.mix(th.text, 0.2))));
    job
}

impl App {
    fn ask_reviews(&mut self, more: bool) {
        self.reviews.loading = true;
        self.reviews.asked = true;
        tell(&FromUi::Reviews { stars: self.reviews.stars, more });
    }

    /// Goes to the review of an order, from FunPay's notice in a chat.
    pub(super) fn show_review(&mut self, order: String) {
        self.page = Page::Reviews;
        self.reviews.stars = 0;
        self.reviews.wanted = Some((order, FAR));
        self.ask_reviews(false);
    }

    pub(super) fn got_reviews(&mut self, ctx: &egui::Context, items: Vec<Review>, append: bool, more: bool) {
        let l = &mut self.reviews;
        if !append {
            l.items.clear();
            l.heights.clear();
            if l.stars == 0 {
                l.marked = std::mem::take(&mut self.new_reviews);
            }
        }
        l.items.extend(items);
        l.more = more;
        let Some((order, pages)) = l.wanted.take() else { return };
        // Without order numbers there is nothing to look for.
        let known = l.items.iter().any(|r| !r.order.is_empty());
        if l.items.iter().any(|r| r.order == order) {
            l.marked = vec![order.clone()];
            l.wanted = Some((order, 0));
        } else if known && more && pages > 0 {
            l.wanted = Some((order, pages - 1));
            self.ask_reviews(true);
        } else {
            self.say(ctx, t("This review isn't in the list", "Цього відгуку немає у списку"));
        }
    }

    pub(super) fn reviews_page(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        // News come in by themselves while the page is open.
        let l = &self.reviews;
        let news = l.stars == 0 && l.error.is_none() && !self.new_reviews.is_empty();
        if self.conn == Conn::Online && !l.loading && (!l.asked || news) {
            self.ask_reviews(false);
        }
        egui::Frame::NONE.inner_margin(egui::Margin { left: 24, right: 20, top: 18, bottom: 12 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                kit::heading(ui, &th, t("Reviews", "Відгуки"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if kit::icon_button(ui, &th, Icon::Refresh, t("Refresh", "Оновити")).clicked() && !self.reviews.loading
                    {
                        self.ask_reviews(false);
                    }
                    if self.reviews.loading {
                        kit::spinner(ui, &th);
                    } else if let Some(e) = self.reviews.error.as_ref().filter(|_| !self.reviews.items.is_empty()) {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(e).size(13.0).color(kit::bad(&th)));
                    }
                });
            });
            if !self.reviews.rating.average.is_empty() {
                ui.add_space(6.0);
                self.rating(ui);
                ui.add_space(12.0);
            }
            let mut stars = self.reviews.stars;
            let items = [(0, t("All", "Усі")), (5, "5 ★"), (4, "4 ★"), (3, "3 ★"), (2, "2 ★"), (1, "1 ★")];
            if kit::choices(ui, &th, &mut stars, &items) {
                self.reviews.stars = stars;
                self.reviews.items.clear();
                self.reviews.heights.clear();
                self.reviews.more = false;
                self.reviews.wanted = None;
                self.ask_reviews(false);
            }
        });
        self.review_list(ui);
    }

    /// The average, and how the stars are spread, as on the profile.
    fn rating(&self, ui: &mut Ui) {
        const ROW: f32 = 17.0;
        const BAR: f32 = 190.0;
        let th = &self.theme;
        let r = &self.reviews.rating;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 36.0;
            let p = ui.painter();
            let average = p.layout_no_wrap(r.average.clone(), bold(40.0), c(th.text));
            let of = p.layout_no_wrap(t("out of 5", "з 5").into(), regular(14.0), c(th.muted));
            let count = if r.count > 0 { crate::i18n::reviews(r.count) } else { String::new() };
            let count = p.layout_no_wrap(count, regular(14.0), c(th.muted));
            let head = average.size().x + 8.0 + of.size().x;
            let (rect, _) = ui.allocate_exact_size(vec2(head.max(count.size().x), ROW * 5.0), Sense::hover());
            let p = ui.painter();
            let base = rect.top() + average.size().y;
            p.galley(pos2(rect.left() + average.size().x + 8.0, base - of.size().y - 7.0), of, c(th.muted));
            p.galley(pos2(rect.left() - 2.0, rect.top()), average, c(th.text));
            p.galley(pos2(rect.left(), base + 6.0), count, c(th.muted));

            let (rect, _) = ui.allocate_exact_size(vec2(30.0 + BAR + 44.0, ROW * 5.0), Sense::hover());
            let p = ui.painter();
            for (i, share) in r.shares.iter().enumerate() {
                let y = rect.top() + ROW * (i as f32 + 0.5);
                let name = format!("{} ★", 5 - i);
                p.text(pos2(rect.left(), y), egui::Align2::LEFT_CENTER, name, regular(12.5), c(th.muted));
                let bar = Rect::from_min_size(pos2(rect.left() + 30.0, y - 3.0), vec2(BAR, 6.0));
                let round = CornerRadius::same(th.radius.min(3.0) as u8);
                p.rect_filled(bar, round, c(th.panel.mix(th.text, 0.1)));
                if *share > 0 {
                    let w = (BAR * f32::from(*share) / 100.0).max(4.0);
                    p.rect_filled(Rect::from_min_size(bar.min, vec2(w, 6.0)), round, kit::star(th));
                }
                let x = bar.right() + 10.0;
                p.text(pos2(x, y), egui::Align2::LEFT_CENTER, format!("{share}%"), regular(12.5), c(th.muted));
            }
        });
    }

    fn review_list(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let l = &self.reviews;
        if l.items.is_empty() {
            if let Some(why) = l.error.clone() {
                empty(ui, &th, t("Couldn't load reviews", "Не вдалося завантажити відгуки"), &why);
            } else if !l.loading && l.asked {
                let title = if l.stars == 0 {
                    t("No reviews yet", "Відгуків поки немає")
                } else {
                    t("No reviews with this many stars", "Немає відгуків з такою оцінкою")
                };
                empty(ui, &th, title, "");
            }
            return;
        }
        let items = std::mem::take(&mut self.reviews.items);
        let mut heights = std::mem::take(&mut self.reviews.heights);
        if self.reviews.width != ui.available_width() {
            self.reviews.width = ui.available_width();
            heights.clear();
        }
        // Once found, the wanted review is brought into view.
        let goal = match &self.reviews.wanted {
            Some((order, 0)) => items.iter().position(|r| r.order == *order),
            _ => None,
        };
        if goal.is_some() {
            self.reviews.wanted = None;
        }
        let mut ask = false;
        egui::ScrollArea::vertical().id_salt(("reviews", self.reviews.stars)).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let clip = ui.clip_rect();
            for (i, r) in items.iter().enumerate() {
                let top = ui.cursor().top();
                if let Some(&h) = heights.get(i)
                    && goal != Some(i)
                    && (top + h < clip.top() || top > clip.bottom())
                {
                    ui.add_space(h);
                    continue;
                }
                ui.push_id(i, |ui| self.review(ui, &th, r));
                let h = ui.cursor().top() - top;
                if i < heights.len() {
                    heights[i] = h;
                } else {
                    heights.push(h);
                }
                if goal == Some(i) {
                    let row = Rect::from_min_size(pos2(clip.left(), top), vec2(clip.width(), h));
                    ui.scroll_to_rect(row, Some(egui::Align::Center));
                }
            }
            if self.reviews.more {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.add_enabled_ui(!self.reviews.loading, |ui| {
                        ask = kit::button(ui, &th, t("Show more", "Показати ще"), false).clicked();
                    });
                });
            }
            ui.add_space(20.0);
        });
        self.reviews.items = items;
        self.reviews.heights = heights;
        if ask {
            self.ask_reviews(true);
        }
    }

    fn review(&mut self, ui: &mut Ui, th: &Theme, r: &Review) {
        const LEFT: f32 = 72.0;
        let marked = !r.order.is_empty() && self.reviews.marked.contains(&r.order);
        let under = if marked { th.panel.mix(th.accent, 0.1) } else { th.panel };
        let full = ui.available_width();
        let width = (full - LEFT - 24.0).clamp(80.0, 660.0);
        let frame =
            egui::Frame::NONE.fill(c(under)).inner_margin(egui::Margin { left: LEFT as i8, right: 24, top: 13, bottom: 13 });
        let row = frame.show(ui, |ui| {
            ui.set_width(full - LEFT - 24.0);
            ui.spacing_mut().item_spacing = vec2(10.0, 4.0);
            ui.horizontal(|ui| {
                let hidden = t("Buyer", "Покупець");
                let name = if r.who.is_empty() { hidden } else { &r.who };
                let ink = c(self.rank(Some(r.who_id)).unwrap_or(th.text));
                let chat = self.chats.iter().find(|x| r.who_id != 0 && peer_of(&x.node, self.me.id) == Some(r.who_id));
                let chat = chat.map(|x| x.id);
                let g = kit::one_line(ui.painter(), name, bold(14.0), ink, width * 0.5);
                if let Some(chat) = chat {
                    let label = ui.add(egui::Label::new(g).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if label.on_hover_text(t("Open the chat", "Відкрити чат")).clicked() {
                        self.page = Page::Chats;
                        self.open_chat(Some(chat));
                    }
                } else {
                    ui.label(g);
                }
                if r.stars > 0 {
                    let said = format!("{} {}", r.stars, t("out of 5", "з 5"));
                    ui.label(row_of_stars(th, r.stars, 14.0)).on_hover_text(said);
                }
                ui.label(egui::RichText::new(&r.date_text).font(regular(13.0)).color(c(th.muted)));
            });
            let text = |ui: &mut Ui, text: &str, ink: Color32, width: f32| {
                let mut job = egui::text::LayoutJob::simple(text.to_owned(), regular(14.0), ink, width);
                for s in &mut job.sections {
                    s.format.line_height = Some(20.0);
                }
                let label = ui.add(egui::Label::new(job).selectable(true).sense(Sense::click()));
                label.context_menu(|ui| {
                    if ui.button(t("Copy text", "Копіювати текст")).clicked() {
                        ui.ctx().copy_text(text.to_owned());
                        ui.close();
                    }
                });
            };
            if r.text.is_empty() {
                text(ui, t("Only stars, no text", "Лише оцінка, без тексту"), c(th.muted), width);
            } else {
                text(ui, &r.text, c(th.text), width);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                let small = |s: &str| egui::RichText::new(s).font(regular(13.0)).color(c(th.muted));
                if !r.detail.is_empty() {
                    ui.label(small(&r.detail));
                }
                if !r.order.is_empty() {
                    let accent = c(if th.accent.contrast(under) >= 3.0 { th.accent } else { th.text });
                    let link = egui::RichText::new(format!("#{}", r.order)).font(regular(13.0)).color(accent);
                    let label = ui.add(egui::Label::new(link).selectable(false).sense(Sense::click()));
                    let label = label.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if label.on_hover_text(t("Open the order", "Відкрити замовлення")).clicked() {
                        self.open_order(&r.order);
                    }
                }
            });
            if !r.reply.is_empty() {
                ui.add_space(4.0);
                let top = ui.cursor().min;
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        let head = egui::RichText::new(t("Your answer", "Ваша відповідь")).font(regular(13.0)).color(c(th.muted));
                        ui.label(head);
                        text(ui, &r.reply, c(th.text), width - 14.0);
                    });
                });
                let bar = Rect::from_min_max(top, pos2(top.x + 2.0, ui.min_rect().bottom()));
                ui.painter().rect_filled(bar, CornerRadius::ZERO, c(th.line));
            }
        });
        let rect = row.response.rect;
        let face = Rect::from_min_size(rect.min + vec2(24.0, 14.0), Vec2::splat(36.0));
        let name = if r.who.is_empty() { "" } else { &r.who };
        let rank = self.rank(Some(r.who_id));
        kit::face(ui, th, &mut self.images, &r.avatar, name, face, rank);
        ui.painter().hline(rect.left() + 24.0..=rect.right() - 24.0, rect.top(), Stroke::new(1.0, c(th.line)));
    }
}
