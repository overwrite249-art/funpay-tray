use super::kit::{self, Icon, bold, c, regular};
use super::*;
use crate::theme::{Rgb, Talk};
use eframe::egui::text::{LayoutJob, TextFormat};

const ROW: f32 = 60.0;
/// Width of the time column in the log.
const TIME: f32 = 52.0;

/// `#ABCD1234` at the start of the text; plain numbers are something else.
fn is_order(text: &str) -> bool {
    let len = text[1..].bytes().take_while(u8::is_ascii_alphanumeric).count();
    let id = text.get(1..9).unwrap_or_default();
    len == 8 && !id.bytes().any(|b| b.is_ascii_lowercase()) && id.bytes().any(|b| b.is_ascii_uppercase())
}

/// Byte ranges of web addresses and order numbers in a message.
fn links(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find(['h', '#']).map(|i| i + from) {
        let rest = &text[i..];
        if rest.starts_with('#') && is_order(rest) {
            out.push(i..i + 9);
            from = i + 9;
        } else if rest.starts_with("http://") || rest.starts_with("https://") {
            let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let len = rest[..len].trim_end_matches(['.', ',', ')', '!', '?', ';', ':', '"', '»']).len();
            out.push(i..i + len);
            from = i + len.max(4);
        } else {
            from = i + 1;
        }
    }
    out
}

fn fill_in(template: &str, name: &str, me: &str) -> String {
    fill(template, &[("{name}", name), ("{me}", me)])
}

/// Where the picture shown in the conversation comes from.
pub(super) fn small_key(m: &Msg, full: &str) -> String {
    if full.starts_with("http") { m.image_thumb.clone().unwrap_or_else(|| full.to_owned()) } else { format!("file:{full}") }
}

/// Saves a pasted screenshot where the service can pick it up.
fn save_pasted(image: &egui::ColorImage, n: u32) -> Option<String> {
    let path = std::env::temp_dir().join(format!("funpay-tray-paste-{}-{n}.png", std::process::id()));
    let bytes: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
    let [w, h] = image.resolution().map(|v| v as u32);
    image::save_buffer(&path, &bytes, w, h, image::ExtendedColorType::Rgba8).ok()?;
    Some(path.to_string_lossy().into_owned())
}

/// Removes screenshots pasted in earlier sessions.
pub(super) fn forget_pasted() {
    for f in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        if f.file_name().to_string_lossy().starts_with("funpay-tray-paste-") {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

impl App {
    pub(super) fn chats_page(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let list = egui::Panel::left("chat-list")
            .default_size(290.0)
            .size_range(210.0..=440.0)
            .resizable(true)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(c(th.panel)))
            .show(ui, |ui| self.chat_list(ui));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            let rect = ui.max_rect();
            self.wallpaper(ui, rect);
            match self.open.and_then(|id| self.chats.iter().find(|c| c.id == id).cloned()) {
                Some(chat) => self.conversation(ui, &chat),
                None if self.chats.is_empty() && self.conn == Conn::Connecting => {
                    empty(ui, &th, t("Connecting…", "Підключення…"), "")
                }
                None => empty(
                    ui,
                    &th,
                    t("Pick a chat on the left", "Оберіть чат ліворуч"),
                    t("New messages show up within seconds.", "Нові повідомлення з'являються за кілька секунд."),
                ),
            }
        });
        let edge = list.response.rect;
        ui.painter().vline(edge.right() - 0.5, edge.y_range(), Stroke::new(1.0, c(th.line)));
    }

    fn chat_list(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        // Keeps the panel's width while there is nothing in it.
        ui.set_min_width(ui.available_width());
        egui::Frame::NONE.inner_margin(egui::Margin { left: 14, right: 14, top: 12, bottom: 8 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let label = t("Unread", "Нові");
                let w = ui.painter().layout_no_wrap(label.to_owned(), bold(14.0), Color32::WHITE).size().x;
                let hint = egui::RichText::new(t("Search", "Пошук")).color(c(th.muted));
                let edit = egui::TextEdit::singleline(&mut self.search)
                    .id(egui::Id::unique("chat-search"))
                    .hint_text(hint)
                    .font(regular(14.0))
                    .margin(vec2(10.0, 7.0))
                    .desired_width(ui.available_width() - w - 12.0);
                let r = ui.add(edit);
                kit::edit_menu(&r);
                kit::bevel(ui.painter(), r.rect, &th, false);
                let (rect, r) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
                let on = self.only_unread;
                let color = c(if on {
                    th.accent
                } else if r.hovered() || r.has_focus() {
                    th.text
                } else {
                    th.muted
                });
                let font = if on { bold(14.0) } else { regular(14.0) };
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, font, color);
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label));
                if r.on_hover_text(t("Show only unread chats", "Показувати лише непрочитані")).clicked()
                {
                    self.only_unread = !on;
                }
            });
        });
        let query = self.search.trim().to_lowercase();
        let mut shown: Vec<usize> = (0..self.chats.len())
            .filter(|&i| {
                let ch = &self.chats[i];
                (!self.only_unread || ch.unread || self.open == Some(ch.id))
                    && (query.is_empty() || ch.name.to_lowercase().contains(&query) || ch.last.to_lowercase().contains(&query))
            })
            .collect();
        // Pinned chats first; both parts keep FunPay's order.
        shown.sort_by_key(|&i| !self.cfg.pins.contains(&self.chats[i].id));
        if shown.is_empty() {
            let text = if !query.is_empty() {
                t("Nothing found", "Нічого не знайдено")
            } else if self.only_unread {
                t("Everything is read", "Усе прочитано")
            } else if self.conn == Conn::Online {
                t("No chats yet", "Поки немає чатів")
            } else {
                t("Loading…", "Завантаження…")
            };
            egui::Frame::NONE.inner_margin(egui::Margin::symmetric(16, 6)).show(ui, |ui| kit::muted(ui, &th, text));
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut open = None;
        egui::ScrollArea::vertical().id_salt("chats").auto_shrink([false, false]).show_rows(ui, ROW, shown.len(), |ui, rows| {
            for i in rows {
                if let Some(id) = self.chat_row(ui, shown[i]) {
                    open = Some(id);
                }
            }
        });
        if open.is_some() {
            self.open_chat(open);
        }
    }

    fn chat_row(&mut self, ui: &mut Ui, i: usize) -> Option<i64> {
        let th = self.theme.clone();
        let ch = self.chats[i].clone();
        let rank = self.rank(peer_of(&ch.node, self.me.id));
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        let on = self.open == Some(ch.id);
        if on || r.hovered() || r.has_focus() {
            let fill = if on { th.raised } else { th.panel.mix(th.raised, 0.5) };
            ui.painter().rect_filled(rect, CornerRadius::ZERO, c(fill));
        }
        let face = Rect::from_min_size(rect.min + vec2(14.0, 10.0), Vec2::splat(40.0));
        kit::face(ui, &th, &mut self.images, &ch.avatar, &ch.name, face, rank);
        let (x, right) = (face.right() + 12.0, rect.right() - 14.0);
        let muted = self.cfg.muted.contains(&ch.id);
        let pinned = self.cfg.pins.contains(&ch.id);
        let marks: Vec<Icon> = [(pinned, Icon::Pin), (muted, Icon::BellOff)].iter().filter(|m| m.0).map(|m| m.1).collect();
        let p = ui.painter();
        let time = p.layout_no_wrap(ch.time.clone(), regular(12.0), c(if ch.unread { th.accent } else { th.muted }));
        let tw = time.size().x;
        p.galley(pos2(right - tw, rect.top() + 13.0), time, c(th.muted));
        let name_w = right - x - tw - 8.0 - 18.0 * marks.len() as f32;
        let ink = c(rank.unwrap_or(th.text));
        let name = kit::one_line(p, &ch.name, bold(14.5), ink, name_w);
        let nw = name.size().x;
        p.galley(pos2(x, rect.top() + 11.0), name, ink);
        for (i, mark) in marks.into_iter().enumerate() {
            let at = Rect::from_center_size(pos2(x + nw + 11.0 + 18.0 * i as f32, rect.top() + 20.0), Vec2::splat(14.0));
            kit::icon(p, at, mark, c(th.muted));
        }
        let ink = c(if ch.unread { th.text } else { th.muted });
        let last_w = right - x - if ch.unread { 16.0 } else { 0.0 };
        let last = kit::one_line(p, &ch.last, regular(13.0), ink, last_w);
        p.galley(pos2(x, rect.top() + 32.0), last, ink);
        if ch.unread {
            p.circle_filled(pos2(right - 5.0, rect.top() + 40.0), 5.0, c(th.accent));
        }
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &ch.name));
        r.context_menu(|ui| {
            if ui
                .button(if pinned {
                    t("Unpin", "Відкріпити")
                } else {
                    t("Pin to the top", "Закріпити вгорі")
                })
                .clicked()
            {
                if pinned {
                    self.cfg.pins.retain(|&p| p != ch.id);
                } else {
                    self.cfg.pins.push(ch.id);
                }
                ui.close();
            }
            if ui.button(t("Note…", "Нотатка…")).clicked() {
                self.edit_note(ch.id);
                ui.close();
            }
            let label = if muted {
                t("Turn notifications on", "Увімкнути сповіщення")
            } else {
                t("Mute this chat", "Вимкнути сповіщення")
            };
            if ui.button(label).clicked() {
                self.toggle_chat_mute(ch.id);
                ui.close();
            }
            let peer = peer_of(&ch.node, self.me.id);
            if let Some(peer) = peer
                && ui.button(t("Profile and offers", "Профіль і пропозиції")).clicked()
            {
                self.go(&format!("users/{peer}/"));
                ui.close();
            }
        });
        r.clicked().then_some(ch.id)
    }

    fn edit_note(&mut self, chat: i64) {
        self.note_edit = Some((chat, self.cfg.notes.get(&chat).cloned().unwrap_or_default()));
    }

    fn note_strip(&mut self, ui: &mut Ui, chat: i64) {
        let Some(note) = self.cfg.notes.get(&chat).cloned() else { return };
        let th = self.theme.clone();
        let strip = egui::Panel::top("chat-note")
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(c(th.raised)).inner_margin(egui::Margin::symmetric(16, 6)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
                    kit::icon(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(15.0)), Icon::Note, c(th.muted));
                    let line = note.split_whitespace().collect::<Vec<_>>().join(" ");
                    let g = kit::one_line(ui.painter(), &line, regular(13.0), c(th.text), ui.available_width());
                    ui.label(g);
                });
            });
        let r = strip.response.interact(Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(note);
        if r.clicked() {
            self.edit_note(chat);
        }
    }

    fn toggle_chat_mute(&mut self, id: i64) {
        if self.cfg.muted.contains(&id) {
            self.cfg.muted.retain(|&m| m != id);
        } else {
            self.cfg.muted.push(id);
        }
    }

    fn conversation(&mut self, ui: &mut Ui, chat: &Chat) {
        let th = self.theme.clone();
        let mut thread = self.threads.remove(&chat.id).unwrap_or_default();
        let head = egui::Panel::top("chat-head")
            .exact_size(58.0)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(c(th.panel)).inner_margin(egui::Margin::symmetric(16, 0)))
            .show(ui, |ui| self.chat_header(ui, chat, &thread));
        self.note_strip(ui, chat.id);
        let foot = egui::Panel::bottom("composer")
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(c(th.panel)).inner_margin(egui::Margin { left: 16, right: 14, top: 10, bottom: 10 }))
            .show(ui, |ui| self.composer(ui, chat, &mut thread));
        let line = Stroke::new(1.0, c(th.line));
        ui.painter().hline(head.response.rect.x_range(), head.response.rect.bottom() - 0.5, line);
        ui.painter().hline(foot.response.rect.x_range(), foot.response.rect.top() + 0.5, line);
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.messages(ui, chat, &mut thread));
        self.viewer(ui.ctx(), &thread);

        // Files dropped on the conversation are attached, not sent.
        if let Some(path) = ui.ctx().input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf())) {
            thread.picture = Some(path.to_string_lossy().into_owned());
        }
        // A screenshot in the clipboard: Ctrl+V attaches it.
        let shot = ui
            .ctx()
            .input(|i| i.events.iter().find_map(|e| if let egui::Event::PasteImage(p) = e { Some(p.clone()) } else { None }));
        if let Some(shot) = shot {
            self.pasted += 1;
            match save_pasted(&shot, self.pasted) {
                Some(path) => thread.picture = Some(path),
                None => self.say(&ui.ctx().clone(), t("Couldn't paste the image", "Не вдалося вставити зображення")),
            }
        }
        self.threads.insert(chat.id, thread);
    }

    fn chat_header(&mut self, ui: &mut Ui, chat: &Chat, thread: &Thread) {
        let th = self.theme.clone();
        let peer = peer_of(&chat.node, self.me.id);
        let rank = self.rank(peer);
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let (rect, _) = ui.allocate_exact_size(vec2(50.0, 40.0), Sense::hover());
            let face = Rect::from_min_size(rect.min, Vec2::splat(38.0));
            kit::face(ui, &th, &mut self.images, &chat.avatar, &chat.name, face, rank);
            let w = ui.available_width() - 94.0;
            let (rect, _) = ui.allocate_exact_size(vec2(w, 42.0), Sense::hover());
            let p = ui.painter();
            let buyer = peer.and_then(|id| self.buyers.get(&id)).filter(|b| b.orders > 0);
            let ink = c(rank.unwrap_or(th.text));
            let name = kit::one_line(p, &chat.name, bold(16.0), ink, w * 0.6);
            let second = buyer.is_some() || !thread.viewing.0.is_empty();
            let y = if second { rect.top() } else { rect.center().y - name.size().y / 2.0 };
            p.galley(pos2(rect.left(), y), name, ink);
            let mut x = rect.left();
            if let Some(b) = buyer {
                let text = format!("{}, {}", crate::i18n::orders(b.orders as usize), b.spent);
                let g = kit::one_line(p, &text, regular(13.0), c(th.muted), w * 0.5);
                let area = Rect::from_min_size(pos2(rect.left(), rect.top() + 22.0), g.size());
                x += g.size().x + 14.0;
                p.galley(area.min, g, c(th.muted));
                let r = ui
                    .interact(area, ui.scope_id().with("orders"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(t("Show these orders", "Показати ці замовлення"));
                if r.hovered() {
                    ui.painter().hline(area.x_range(), area.bottom() - 1.0, Stroke::new(1.0, c(th.muted)));
                }
                if r.clicked() {
                    self.order_search = chat.name.clone();
                    self.order_state = None;
                    self.page = Page::Sales;
                }
            }
            let p = ui.painter();
            if !thread.viewing.0.is_empty() {
                let text = format!("{} {}", t("Looking at", "Дивиться"), thread.viewing.0);
                let g = kit::one_line(p, &text, regular(13.0), c(th.text), rect.right() - x);
                let area = Rect::from_min_size(pos2(x, rect.top() + 22.0), g.size());
                p.galley(area.min, g, c(th.text));
                let r = ui
                    .interact(area, ui.scope_id().with("viewing"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.hovered() {
                    ui.painter().hline(area.x_range(), area.bottom() - 1.0, Stroke::new(1.0, c(th.muted)));
                }
                if r.clicked() {
                    self.go(&thread.viewing.1);
                }
            }
            if kit::icon_button(ui, &th, Icon::Note, t("Note about this person", "Нотатка про цю людину")).clicked()
            {
                self.edit_note(chat.id);
            }
            if let Some(peer) = peer_of(&chat.node, self.me.id)
                && kit::icon_button(ui, &th, Icon::Globe, t("Profile and offers", "Профіль і пропозиції")).clicked()
            {
                self.go(&format!("users/{peer}/"));
            }
            let muted = self.cfg.muted.contains(&chat.id);
            let (ic, tip) = if muted {
                (Icon::BellOff, t("Turn notifications on", "Увімкнути сповіщення"))
            } else {
                (Icon::Bell, t("Mute this chat", "Вимкнути сповіщення"))
            };
            if kit::icon_button(ui, &th, ic, tip).clicked() {
                self.toggle_chat_mute(chat.id);
            }
        });
    }

    fn messages(&mut self, ui: &mut Ui, chat: &Chat, thread: &mut Thread) {
        let th = self.theme.clone();
        if !thread.loaded && thread.msgs.is_empty() {
            match thread.error.clone() {
                Some(why) => {
                    empty(ui, &th, t("Couldn't load this chat", "Не вдалося завантажити чат"), &why);
                    ui.horizontal(|ui| {
                        ui.add_space(20.0);
                        if kit::button(ui, &th, t("Try again", "Спробувати ще раз"), true).clicked() {
                            thread.error = None;
                            tell(&FromUi::Open(Some(chat.id)));
                        }
                    });
                }
                None => empty(ui, &th, "", t("Loading…", "Завантаження…")),
            }
            return;
        }
        let mut area = egui::ScrollArea::vertical().id_salt(("log", chat.id)).auto_shrink([false, false]).stick_to_bottom(true);
        if std::mem::take(&mut thread.to_bottom) {
            area = area.vertical_scroll_offset(1.0e7);
        } else if let Some(y) = thread.scroll_to.take() {
            area = area.vertical_scroll_offset(y);
        }
        let mut resend = None;
        let out = area.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(8.0);
            if thread.more {
                ui.horizontal(|ui| {
                    ui.add_space(TIME + 12.0);
                    if thread.loading_older {
                        kit::spinner(ui, &th);
                    } else if kit::button(ui, &th, t("Earlier messages", "Попередні повідомлення"), false).clicked()
                    {
                        thread.loading_older = true;
                        thread.anchor = Some(-1.0);
                        let before = thread.msgs.iter().map(|m| m.id).filter(|&i| i > 0).min().unwrap_or(0);
                        tell(&FromUi::Older { chat: chat.id, before });
                    }
                });
                ui.add_space(8.0);
            }
            let mut prev: Option<&Msg> = None;
            let mut day = "";
            let rank = self.rank(peer_of(&chat.node, self.me.id));
            let names = if th.talk == Talk::Log { self.name_column(ui, thread) } else { 0.0 };
            let clip = ui.clip_rect();
            let kind = (ui.available_width().to_bits(), Rc::as_ptr(&th) as usize);
            if thread.heights_for != kind {
                thread.heights_for = kind;
                thread.heights.clear();
            }
            for m in &thread.msgs {
                let top = ui.cursor().top();
                if let Some(&h) = thread.heights.get(&m.id)
                    && (top + h < clip.top() || top > clip.bottom())
                {
                    ui.add_space(h);
                    if !m.day.is_empty() {
                        day = &m.day;
                    }
                    prev = Some(m);
                    continue;
                }
                // FunPay's own notices come without a date.
                if !m.day.is_empty() && day != m.day {
                    day_mark(ui, &th, &m.day);
                    day = &m.day;
                }
                let again = if th.talk == Talk::Log {
                    self.log_line(ui, &th, m, prev, names, rank)
                } else if th.talk == Talk::Site {
                    self.site_message(ui, &th, m, prev, chat, rank)
                } else if m.author == 0 {
                    self.notice(ui, &th, m);
                    false
                } else {
                    self.bubble(ui, &th, m, prev)
                };
                if again {
                    resend = Some(m.id);
                }
                thread.heights.insert(m.id, ui.cursor().top() - top);
                prev = Some(m);
            }
            ui.add_space(10.0);
        });
        // Keep the same message under the eyes when older ones are added above.
        match thread.anchor {
            Some(h) if h < 0.0 => thread.anchor = Some(out.content_size.y),
            Some(h) if !thread.loading_older => {
                thread.scroll_to = Some(out.state.clamped_offset().y + out.content_size.y - h);
                thread.anchor = None;
                ui.ctx().request_discard("older messages");
            }
            _ => {}
        }
        if let Some(id) = resend
            && let Some(i) = thread.msgs.iter().position(|m| m.id == id)
        {
            let m = thread.msgs.remove(i);
            self.send(chat, thread, &m.text, m.image.clone());
        }
    }

    fn name_column(&self, ui: &Ui, thread: &Thread) -> f32 {
        let mut seen: Vec<&str> = vec![];
        let mut w = 40.0f32;
        for m in &thread.msgs {
            if m.author != self.me.id && !seen.contains(&m.author_name.as_str()) {
                seen.push(&m.author_name);
                w = w.max(ui.painter().layout_no_wrap(m.author_name.clone(), bold(14.0), Color32::WHITE).size().x);
            }
        }
        w.min((ui.available_width() * 0.22).max(60.0))
    }

    /// The site's own layout: picture, name and time, then the text below.
    fn site_message(&mut self, ui: &mut Ui, th: &Theme, m: &Msg, prev: Option<&Msg>, chat: &Chat, rank: Option<Rgb>) -> bool {
        const LEFT: f32 = 66.0;
        let system = m.author == 0;
        let mine = m.author == self.me.id;
        let first = prev.is_none_or(|p| p.author != m.author);
        let width = (ui.available_width() - LEFT - 24.0).clamp(80.0, 640.0);
        if system {
            // FunPay's notices are framed; a payment gets the accent color.
            let paid = crate::api::is_paid_order(&m.text);
            let body = self.body(ui, th, m, th.text, th.raised, width - 28.0);
            ui.add_space(10.0);
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), body.size.y + 20.0), Sense::hover());
            let rect = Rect::from_min_size(row.min + vec2(LEFT, 0.0), vec2(width, row.height()));
            let fill = th.panel.mix(if paid { th.accent } else { th.text }, if paid { 0.12 } else { 0.05 });
            ui.painter().rect_filled(rect, kit::round(th), c(fill));
            self.paint_body(ui, th, m, body, rect.min + vec2(14.0, 10.0), fill);
            return false;
        }
        ui.add_space(if first { 12.0 } else { 0.0 });
        let body = self.body(ui, th, m, th.text, th.panel, width);
        let head = if first { 20.0 } else { 0.0 };
        let (row, r) = ui.allocate_exact_size(vec2(ui.available_width(), head + body.size.y + 4.0), Sense::click());
        if !ui.is_rect_visible(row) {
            return false;
        }
        let failed = m.delivery == Delivery::Failed;
        let x = row.left() + LEFT;
        let when = match m.delivery {
            Delivery::Sent => m.time.as_str(),
            Delivery::Sending => t("sending…", "надсилання…"),
            Delivery::Failed => t("not sent, click to try again", "не надіслано, натисніть, щоб повторити"),
        };
        let color = if failed { kit::bad(th) } else { c(th.muted) };
        if first {
            let me = (self.me.avatar.clone(), self.me.name.clone());
            let (url, name) = if mine { (&me.0, me.1.as_str()) } else { (&chat.avatar, m.author_name.as_str()) };
            // Support staff write into the chat too, without the buyer's picture.
            let peer = Some(m.author) == peer_of(&chat.node, self.me.id);
            let url = if mine || peer { url.as_str() } else { "" };
            let rank = rank.filter(|_| peer);
            let face = Rect::from_min_size(pos2(row.left() + 16.0, row.top() + 1.0), Vec2::splat(36.0));
            kit::face(ui, th, &mut self.images, url, name, face, rank);
            let p = ui.painter();
            let ink = c(rank.unwrap_or(th.text));
            let g = kit::one_line(p, name, bold(14.0), ink, width * 0.6);
            let mut at = x + g.size().x + 8.0;
            p.galley(pos2(x, row.top()), g, ink);
            if !m.badge.is_empty() {
                at = p.text(pos2(at, row.top() + 1.5), egui::Align2::LEFT_TOP, &m.badge, regular(12.0), kit::good(th)).right()
                    + 8.0;
            }
            p.text(pos2(at, row.top() + 1.5), egui::Align2::LEFT_TOP, when, regular(12.0), color);
        } else if m.delivery != Delivery::Sent || r.hovered() {
            // Follow-ups show their time in the margin when pointed at.
            let short = if failed {
                "!"
            } else if m.delivery == Delivery::Sending {
                "…"
            } else {
                when
            };
            ui.painter().text(pos2(x - 12.0, row.top() + 3.0), egui::Align2::RIGHT_TOP, short, regular(12.0), color);
        }
        self.paint_body(ui, th, m, body, pos2(x, row.top() + head), th.panel);
        failed && r.clicked()
    }

    /// One message as a line of the log: time, name, text.
    fn log_line(&mut self, ui: &mut Ui, th: &Theme, m: &Msg, prev: Option<&Msg>, names: f32, rank: Option<Rgb>) -> bool {
        let mine = m.author == self.me.id;
        let system = m.author == 0;
        let first = prev.is_none_or(|p| p.author != m.author);
        let gap = if first { 5.0 } else { 0.0 };
        let left = TIME + 12.0 + names + 12.0;
        let width = (ui.available_width() - left - 16.0).max(80.0);
        let ink = if system { th.muted } else { th.text };
        let body = self.body(ui, th, m, ink, th.panel, width);
        let paid = system && crate::api::is_paid_order(&m.text);
        let size = vec2(ui.available_width(), body.size.y + 6.0);
        ui.add_space(gap);
        let (row, r) = ui.allocate_exact_size(size, Sense::click());
        if !ui.is_rect_visible(row) {
            return false;
        }
        let failed = m.delivery == Delivery::Failed;
        let p = ui.painter();
        if mine {
            // My side is a lighter band, joined up across consecutive lines.
            let fill = if th.picture.is_empty() { c(th.mine) } else { c(th.mine).gamma_multiply(0.85) };
            p.rect_filled(row, CornerRadius::ZERO, fill);
        }
        let y = row.top() + 3.0;
        let when = match m.delivery {
            Delivery::Sent => m.time.as_str(),
            Delivery::Sending => "…",
            Delivery::Failed => "!",
        };
        let color = if failed { kit::bad(th) } else { c(th.muted) };
        p.text(pos2(row.left() + TIME, y + 1.5), egui::Align2::RIGHT_TOP, when, regular(12.0), color);
        let at = pos2(row.left() + TIME + 12.0, y);
        if paid {
            p.text(at, egui::Align2::LEFT_TOP, t("Paid", "Оплата"), bold(14.0), c(th.accent));
        } else if first && !system {
            let (name, color) =
                if mine { (t("Me", "Я"), c(th.muted)) } else { (m.author_name.as_str(), c(rank.unwrap_or(th.text))) };
            let g = kit::one_line(p, name, bold(14.0), color, names);
            p.galley(at, g, color);
        }
        self.paint_body(ui, th, m, body, pos2(row.left() + left, y), th.panel);
        if failed {
            let tip = t("Not sent. Click to try again", "Не надіслано. Натисніть, щоб повторити");
            return r.on_hover_text_at_pointer(tip).clicked();
        }
        if !m.badge.is_empty() {
            r.on_hover_text_at_pointer(&m.badge);
        }
        false
    }

    /// Lays out a message's text or picture without painting it yet.
    fn body(&mut self, ui: &Ui, th: &Theme, m: &Msg, ink: Rgb, under: Rgb, width: f32) -> Body {
        if let Some(full) = &m.image {
            let key = small_key(m, full);
            let tex = self.images.get(ui.ctx(), &key, 640);
            let size = tex.as_ref().map_or(vec2(180.0, 100.0), |x| {
                let s = x.resolution_vec2();
                s * (300.0f32.min(width) / s.x).min(300.0 / s.y).min(1.0)
            });
            return Body { size, text: None, links: vec![], review: None, picture: Some((tex, key)) };
        }
        let found = links(&m.text);
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        let plain = TextFormat { font_id: regular(14.0), color: c(ink), line_height: Some(20.0), ..Default::default() };
        let accent = c(if th.accent.contrast(under) >= 3.0 { th.accent } else { ink });
        let link = TextFormat { color: accent, underline: Stroke::new(1.0, accent), ..plain.clone() };
        let mut at = 0;
        for r in &found {
            job.append(&m.text[at..r.start], 0.0, plain.clone());
            job.append(&m.text[r.clone()], 0.0, link.clone());
            at = r.end;
        }
        job.append(&m.text[at..], 0.0, plain);
        // FunPay only says that there is a review, so lead to it.
        let review = crate::api::review_notice(&m.text).filter(|(left, _)| m.author == 0 && *left).map(|(_, order)| order);
        if review.is_some() {
            job.append("\n", 0.0, link.clone());
            job.append(t("Show the review", "Показати відгук"), 0.0, link);
        }
        let g = ui.painter().layout_job(job);
        Body { size: g.size(), text: Some(g), links: found, review, picture: None }
    }

    fn paint_body(&mut self, ui: &mut Ui, th: &Theme, m: &Msg, body: Body, at: egui::Pos2, under: Rgb) {
        let ink = th.text;
        if let Some((tex, key)) = body.picture {
            let area = Rect::from_min_size(at, body.size);
            match tex {
                Some(tex) => egui::Image::new((tex.id(), area.size())).corner_radius(kit::round(th)).paint_at(ui, area),
                None => {
                    ui.painter().rect_filled(area, kit::round(th), c(under.mix(ink, 0.1)));
                    let text = if self.images.failed(&key) {
                        t("Open image", "Відкрити зображення")
                    } else {
                        t("Loading…", "Завантаження…")
                    };
                    ui.painter().text(area.center(), egui::Align2::CENTER_CENTER, text, regular(13.0), c(ink));
                }
            }
            let r = ui
                .interact(area, ui.scope_id().with(("img", m.id)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if r.clicked() {
                self.photo = Some(Photo::new(m.id));
            }
            return;
        }
        let Some(g) = body.text else { return };
        let label = egui::Label::new(g.clone()).selectable(true).sense(Sense::click());
        // A child, because `put` would move the cursor back up into this row.
        let lr = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(at, g.size()))).add(label);
        if !body.links.is_empty() || body.review.is_some() {
            let pointed = lr.hover_pos().map(|p| usize::from(g.cursor_from_pos(p - at).index));
            let hit = pointed.and_then(|ch| {
                let byte = m.text.char_indices().nth(ch).map_or(m.text.len(), |(i, _)| i);
                body.links.iter().find(|r| r.contains(&byte)).cloned()
            });
            let (from, to) = (m.text.chars().count(), g.text().chars().count());
            if let Some(order) = body.review.filter(|_| pointed.is_some_and(|ch| ch > from && ch < to)) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if lr.clicked() {
                    self.show_review(order);
                }
            } else if let Some(range) = hit {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if lr.clicked() {
                    let to = &m.text[range];
                    match to.strip_prefix('#').map(str::to_owned).or_else(|| order::order_at(to)) {
                        Some(id) => self.open_order(&id),
                        None => self.link = Some(to.to_owned()),
                    }
                }
            }
        }
        lr.context_menu(|ui| {
            if ui.button(t("Copy text", "Копіювати текст")).clicked() {
                ui.ctx().copy_text(m.text.clone());
                ui.close();
            }
        });
    }

    /// FunPay's own messages between bubbles.
    fn notice(&mut self, ui: &mut Ui, th: &Theme, m: &Msg) {
        ui.add_space(8.0);
        let paid = crate::api::is_paid_order(&m.text);
        let width = (ui.available_width() - 60.0).min(520.0);
        let body = self.body(ui, th, m, if paid { th.text } else { th.muted }, th.wall_top, width);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), body.size.y), Sense::hover());
        let at = pos2(row.left() + 24.0, row.top());
        let bar = Rect::from_min_size(at - vec2(10.0, 0.0), vec2(2.0, row.height()));
        ui.painter().rect_filled(bar, CornerRadius::ZERO, c(if paid { th.accent } else { th.line }));
        self.paint_body(ui, th, m, body, at, th.wall_top);
    }

    /// The same message as a bubble, for themes that prefer it.
    fn bubble(&mut self, ui: &mut Ui, th: &Theme, m: &Msg, prev: Option<&Msg>) -> bool {
        let mine = m.author == self.me.id;
        let first = prev.is_none_or(|p| p.author != m.author);
        ui.add_space(if first { 8.0 } else { 2.0 });
        let max_w = ((ui.available_width() - 28.0) * 0.76).min(520.0);
        let fill = if mine { th.mine } else { th.theirs };
        let pad = vec2(10.0, 5.0);
        let failed = m.delivery == Delivery::Failed;
        let when = match m.delivery {
            Delivery::Sent => m.time.clone(),
            Delivery::Sending => "…".into(),
            Delivery::Failed => t("Not sent. Click to try again", "Не надіслано. Натисніть, щоб повторити").into(),
        };
        let soft = if failed { kit::bad(th) } else { c(th.muted) };
        let time = ui.painter().layout_no_wrap(when, regular(11.5), soft);
        let tw = time.size().x;
        let body = self.body(ui, th, m, th.text, fill, max_w - pad.x * 2.0);
        let last_w = body.text.as_ref().and_then(|g| g.rows.last()).map_or(f32::MAX, |r| r.rect().width());
        let mut inner = body.size;
        if last_w + tw + 10.0 <= max_w - pad.x * 2.0 {
            inner.x = inner.x.max(last_w + tw + 10.0);
        } else {
            inner.x = inner.x.max(tw);
            inner.y += time.size().y + 1.0;
        }
        let size = inner + pad * 2.0;
        let (row, r) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::click());
        if !ui.is_rect_visible(row) {
            return false;
        }
        let left = if mine { row.right() - 14.0 - size.x } else { row.left() + 14.0 };
        let rect = Rect::from_min_size(pos2(left, row.top()), size);
        ui.painter().rect(rect, kit::round(th), c(fill), Stroke::new(1.0, c(th.line)), StrokeKind::Inside);
        ui.painter().galley(rect.max - pad - time.size() + vec2(1.0, 1.0), time, soft);
        self.paint_body(ui, th, m, body, rect.min + pad, fill);
        failed && r.clicked()
    }

    fn composer(&mut self, ui: &mut Ui, chat: &Chat, thread: &mut Thread) {
        let th = self.theme.clone();
        let id = egui::Id::unique(("draft", chat.id));
        if let Some(path) = thread.picture.clone() {
            ui.horizontal(|ui| {
                if let Some(tex) = self.images.get(ui.ctx(), &format!("file:{path}"), 640) {
                    let s = tex.resolution_vec2();
                    let s = s * (48.0 / s.y);
                    ui.add(egui::Image::new((tex.id(), vec2(s.x.min(140.0), 48.0))).corner_radius(kit::round(&th)));
                }
                let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                kit::muted(ui, &th, &name);
                if kit::icon_button(ui, &th, Icon::Close, t("Remove", "Прибрати")).clicked() {
                    thread.picture = None;
                }
            });
        }
        // Templates sit in the open, one click away, for as many as fit.
        let templates: Vec<_> = self.cfg.templates.iter().filter(|x| !x.text.trim().is_empty()).cloned().collect();
        if !templates.is_empty() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for tpl in &templates {
                    let name = if tpl.name.trim().is_empty() { &tpl.text } else { &tpl.name };
                    let g = kit::one_line(ui.painter(), name, regular(13.0), c(th.muted), 140.0);
                    let need = g.size().x + 14.0;
                    if need > ui.available_width() {
                        break;
                    }
                    let (rect, r) = ui.allocate_exact_size(vec2(need, 22.0), Sense::click());
                    let hot = r.hovered() || r.has_focus();
                    let fill = if hot { th.raised } else { th.panel.mix(th.raised, 0.6) };
                    ui.painter().rect_filled(rect, kit::round(&th), c(fill));
                    kit::bevel(ui.painter(), rect, &th, true);
                    let ink = c(if hot { th.text } else { th.muted });
                    ui.painter().galley_with_override_text_color(rect.center() - g.size() / 2.0, g, ink);
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                    let full = fill_in(&tpl.text, &chat.name, &self.me.name);
                    if r.on_hover_text(&full).clicked() {
                        if !thread.draft.is_empty() && !thread.draft.ends_with(char::is_whitespace) {
                            thread.draft.push(' ');
                        }
                        thread.draft.push_str(&full);
                        ui.memory_mut(|m| m.request_focus(id));
                    }
                }
            });
        }
        let enter =
            ui.memory(|m| m.has_focus(id)) && ui.input_mut(|i| !i.modifiers.shift && i.consume_key(Modifiers::NONE, Key::Enter));
        let mut go = enter;
        let ready = !thread.draft.trim().is_empty() || thread.picture.is_some();
        let label = t("Send", "Надіслати");
        let send_w = ui.painter().layout_no_wrap(label.to_owned(), bold(14.0), Color32::WHITE).size().x + 24.0;
        let row = vec2(ui.available_width(), 30.0);
        ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Max), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = row.x - send_w - 28.0 - 10.0;
            ui.allocate_ui_with_layout(vec2(w, 30.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical().id_salt("draft").max_height(124.0).show(ui, |ui| {
                    let hint = egui::RichText::new(t("Write a message", "Напишіть повідомлення")).color(c(th.muted));
                    let edit = egui::TextEdit::multiline(&mut thread.draft)
                        .id(id)
                        .hint_text(hint)
                        .font(regular(14.0))
                        .desired_rows(1)
                        .desired_width(w)
                        .frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 0, right: 4, top: 5, bottom: 5 }))
                        .return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
                    kit::edit_menu(&ui.add(edit));
                });
            });
            if kit::icon_button(ui, &th, Icon::Clip, t("Attach an image", "Додати зображення")).clicked() {
                self.pick(Pick::Picture);
            }
            ui.add_enabled_ui(ready, |ui| {
                let r = kit::button(ui, &th, label, ready);
                go |= r
                    .on_hover_text(t("Enter sends, Shift+Enter makes a new line", "Enter надсилає, Shift+Enter: новий рядок"))
                    .clicked();
            });
        });
        if go {
            let (text, picture) = (thread.draft.trim().to_owned(), thread.picture.take());
            if let Some(p) = picture {
                self.send(chat, thread, "", Some(p));
            }
            if !text.is_empty() {
                self.send(chat, thread, &text, None);
            }
            thread.draft.clear();
            ui.memory_mut(|m| m.request_focus(id));
        }
    }

    fn send(&mut self, chat: &Chat, thread: &mut Thread, text: &str, image: Option<String>) {
        self.next_tmp -= 1;
        let tmp = self.next_tmp;
        thread.msgs.push(Msg {
            id: tmp,
            author: self.me.id,
            text: text.to_owned(),
            image: image.clone(),
            day: thread.msgs.last().map(|m| m.day.clone()).unwrap_or_default(),
            delivery: Delivery::Sending,
            ..Msg::default()
        });
        thread.to_bottom = true;
        tell(&match image {
            Some(path) => FromUi::SendImage { chat: chat.id, path, tmp },
            None => FromUi::Send { chat: chat.id, text: text.to_owned(), tmp },
        });
    }
}

/// Laid-out content of a message, ready to paint.
struct Body {
    size: Vec2,
    text: Option<std::sync::Arc<egui::Galley>>,
    links: Vec<std::ops::Range<usize>>,
    /// The order of the review this notice is about; a link to it is the last line.
    review: Option<String>,
    picture: Option<(Option<egui::TextureHandle>, String)>,
}

fn day_mark(ui: &mut Ui, th: &Theme, text: &str) {
    ui.add_space(8.0);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    let g = ui.painter().layout_no_wrap(text.to_owned(), regular(13.0), c(th.muted));
    let x = row.left() + TIME + 12.0;
    let w = g.size().x;
    ui.painter().galley(pos2(x, row.center().y - g.size().y / 2.0), g, c(th.muted));
    ui.painter().hline(x + w + 10.0..=row.right() - 16.0, row.center().y, Stroke::new(1.0, c(th.line)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_links() {
        let f = |s: &str| links(s).into_iter().map(|r| s[r].to_owned()).collect::<Vec<_>>();
        assert_eq!(f("см. https://a.io/x?y=1, и http://b.c."), ["https://a.io/x?y=1", "http://b.c"]);
        assert!(f("http httpd ї").is_empty());
        assert_eq!(f("(https://a.io)"), ["https://a.io"]);
        assert_eq!(
            f("заказ #QX7R2M4P. #12345678 #abcd1234 #ABCD12345 https://a.io/#QX7R2M4P"),
            ["#QX7R2M4P", "https://a.io/#QX7R2M4P"]
        );
    }

    #[test]
    fn templates_fill_in_names() {
        assert_eq!(fill_in("Hi {name}, I'm {me}", "A", "B"), "Hi A, I'm B");
    }
}
