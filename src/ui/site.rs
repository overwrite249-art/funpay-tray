//! Shows FunPay's own pages natively: the catalog, offers, profiles, the
//! account's settings and whatever else there is. It works like a small
//! browser that knows a single site.
mod blocks;
mod catalog;
mod form;
mod table;

use super::reviews::row_of_stars;
use super::*;
use crate::site::{Block, Button, Cell, Field, FieldKind, Form, Link, Page as Doc, Posted, Row, Span, Table};
use blocks::{Draw, tab, walk};
use catalog::Catalog;
use form::{Filled, address, answers, pay_host, payment_page, wishes};
use std::collections::HashSet;
use table::{Lens, Wish, bare, number, plain};

/// Pages that stay in memory for going back at once; older ones load again.
const KEPT: usize = 8;
const VISITS: usize = 50;

/// A page the user is at or was at, with everything typed and filtered there.
#[derive(Default)]
struct Visit {
    /// Names its scroll area, so every visit finds its place again.
    id: u64,
    path: String,
    doc: Option<Rc<Doc>>,
    error: Option<String>,
    forms: HashMap<u64, Filled>,
    lenses: HashMap<u64, Lens>,
    /// The form whose fields filter the tables, and what their rows can answer.
    filter: Option<u64>,
    tags: HashSet<String>,
    heights: Vec<f32>,
    width: f32,
    /// The request for further rows.
    more: Option<u32>,
}

/// Which open page a form belongs to.
#[derive(Clone, Copy, PartialEq)]
enum At {
    Here,
    Dialog,
    Back(usize),
}

enum Ask {
    /// Before a form goes out: its page, its number and the button.
    Sure(At, u64, usize),
    Pay(Form),
}

enum Act {
    Go(String),
    /// A form and the button that was pressed.
    Press(u64, usize),
    /// A form and the field that wants a picture.
    Pick(u64, usize),
    Browser(String),
    Picture(String),
}

#[derive(Default)]
pub(super) struct SiteView {
    cur: Visit,
    back: Vec<Visit>,
    last_id: u64,
    /// The request for a page. With a path it is a new place, else for `cur`.
    waiting: Option<(u32, Option<String>)>,
    /// There is only one, and it hardly ever changes.
    catalog: Option<Catalog>,
    dialog: Option<Visit>,
    ask: Option<Ask>,
    picking: Option<(At, u64, usize)>,
    picture: Option<String>,
}

/// Where a path leads inside this app.
#[derive(Debug, PartialEq)]
enum Place<'a> {
    Site,
    Order(&'a str),
    Chat(&'a str),
    Chats,
    Sales,
    Purchases,
    Finances,
    Offers,
}

fn place(path: &str) -> Place<'_> {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let path = path.trim_matches('/');
    match path {
        "orders" if query.is_empty() => Place::Purchases,
        "orders/trade" if query.is_empty() => Place::Sales,
        "account/balance" => Place::Finances,
        // Where FunPay leads after an offer was saved.
        _ if path.starts_with("lots/") && path.ends_with("/trade") => Place::Offers,
        "chat" => match query.split('&').find_map(|q| q.strip_prefix("node=")).filter(|n| !n.is_empty()) {
            Some(node) => Place::Chat(node),
            None => Place::Chats,
        },
        _ => {
            let id = path.strip_prefix("orders/").unwrap_or_default();
            let known = id.len() >= 6 && id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
            if known { Place::Order(id) } else { Place::Site }
        }
    }
}

fn is_home(path: &str) -> bool {
    path.trim_matches('/').is_empty()
}

fn form_of(blocks: &[Block], key: u64) -> Option<&Form> {
    let mut found = None;
    walk(blocks, 0, &mut |k, b| {
        if let Block::Form(f) = b
            && k == key
        {
            found = Some(f);
        }
    });
    found
}

/// The last table with this many columns, for more rows of the same kind.
fn last_table(blocks: &mut [Block], cells: usize) -> Option<&mut Table> {
    blocks.iter_mut().rev().find_map(|b| match b {
        Block::Table(t) if t.rows.first().is_none_or(|r| r.cells.len() == cells) => Some(t),
        Block::Group(inner) => last_table(inner, cells),
        _ => None,
    })
}

/// Where a list of groups, such as reviews, stands.
fn last_groups(blocks: &mut Vec<Block>) -> &mut Vec<Block> {
    let deeper = blocks.iter().rposition(|b| matches!(b, Block::Group(g) if g.iter().any(|b| matches!(b, Block::Group(_)))));
    match deeper {
        Some(i) => match &mut blocks[i] {
            Block::Group(inner) => last_groups(inner),
            _ => unreachable!("just found as a group"),
        },
        None => blocks,
    }
}

/// Adds the next part of a list, or puts another one in its place.
fn extend(doc: &mut Doc, new: Doc, instead: bool) {
    doc.more = new.more;
    let (mut rest, mut cleared) = (vec![], false);
    for b in new.blocks {
        match b {
            Block::Table(t) if !t.rows.is_empty() => match last_table(&mut doc.blocks, t.rows[0].cells.len()) {
                Some(old) => {
                    if instead && !cleared {
                        old.rows.clear();
                        cleared = true;
                    }
                    old.rows.extend(t.rows);
                    old.cut = t.cut;
                }
                None => rest.push(Block::Table(t)),
            },
            b => rest.push(b),
        }
    }
    if rest.is_empty() {
        return;
    }
    let list = last_groups(&mut doc.blocks);
    let is_group = |b: &Block| matches!(b, Block::Group(_));
    let end = list.iter().rposition(is_group).map_or(list.len(), |i| i + 1);
    let start = if instead { end - list[..end].iter().rev().take_while(|b| is_group(b)).count() } else { end };
    list.splice(start..end, rest);
}

impl Visit {
    fn show(&mut self, doc: Doc) {
        self.tags.clear();
        walk(&doc.blocks, 0, &mut |_, b| {
            if let Block::Table(t) = b {
                self.tags.extend(t.rows.iter().flat_map(|r| &r.tags).map(|t| bare(&t.0).to_owned()));
            }
        });
        self.filter = None;
        walk(&doc.blocks, 0, &mut |key, b| {
            if let Block::Form(f) = b
                && self.filter.is_none()
                && f.fields.iter().any(|f| f.kind != FieldKind::Hidden && self.tags.contains(bare(&f.name)))
            {
                self.filter = Some(key);
            }
        });
        // Filters survive a refresh, other forms start over.
        let filter = self.filter;
        self.forms.retain(|key, _| Some(*key) == filter);
        self.lenses.values_mut().for_each(Lens::renew);
        self.heights.clear();
        self.error = None;
        self.more = None;
        self.path.clone_from(&doc.path);
        self.doc = Some(Rc::new(doc));
    }

    /// A form of it is on its way; the answer may be a payment and must not get lost.
    fn busy(&self) -> bool {
        self.forms.values().any(|f| f.sent.is_some())
    }

    fn forget_secrets(&mut self) {
        let Some(doc) = &self.doc else { return };
        for (key, filled) in &mut self.forms {
            if let Some(form) = form_of(&doc.blocks, *key) {
                filled.forget_secrets(form);
            }
        }
    }

    /// Draws the page and returns what the user did there.
    fn draw(&mut self, ui: &mut Ui, th: &Theme, images: &mut Images) -> Vec<Act> {
        let Some(doc) = self.doc.clone() else { return vec![] };
        let width = ui.available_width();
        if self.width != width {
            self.width = width;
            self.heights.clear();
        }
        let wished = self.filter.and_then(|key| {
            let form = form_of(&doc.blocks, key)?;
            let filled = self.forms.entry(key).or_insert_with(|| Filled::new(form));
            let own_text = form.fields.iter().any(|f| f.kind == FieldKind::Line && !self.tags.contains(bare(&f.name)));
            Some((wishes(form, filled, &self.tags), own_text))
        });
        let (wishes, own_text) = wished.unwrap_or_default();
        let mut draw = Draw {
            th,
            images,
            forms: &mut self.forms,
            lenses: &mut self.lenses,
            filter: self.filter,
            wishes,
            own_find: !own_text,
            acts: vec![],
        };
        ui.spacing_mut().item_spacing.y = 5.0;
        draw.page(ui, &doc.title, &doc.blocks, &mut self.heights);
        draw.acts
    }
}

impl SiteView {
    fn visit(&mut self, at: At) -> Option<&mut Visit> {
        match at {
            At::Here => Some(&mut self.cur),
            At::Dialog => self.dialog.as_mut(),
            At::Back(i) => self.back.get_mut(i),
        }
    }

    /// The form that waits for this answer, and its field if it is a picture.
    fn asked(&self, ticket: u32) -> Option<(At, u64, Option<usize>)> {
        let back = self.back.iter().enumerate().map(|(i, v)| (At::Back(i), v));
        let all = std::iter::once((At::Here, &self.cur)).chain(self.dialog.iter().map(|v| (At::Dialog, v))).chain(back);
        all.flat_map(|(at, v)| v.forms.iter().map(move |(key, f)| (at, *key, f))).find_map(|(at, key, f)| {
            if f.sent == Some(ticket) {
                return Some((at, key, None));
            }
            let field = f.fields.iter().position(|x| x.upload.as_ref().is_some_and(|u| u.0 == ticket))?;
            Some((at, key, Some(field)))
        })
    }

    /// Leaves the page for a new, still empty one.
    fn leave(&mut self, path: &str) {
        self.last_id += 1;
        let next = Visit { id: self.last_id, path: path.to_owned(), ..Visit::default() };
        let mut old = std::mem::replace(&mut self.cur, next);
        (self.waiting, self.dialog, self.ask) = (None, None, None);
        if old.doc.is_none() && old.error.is_none() {
            return;
        }
        old.forget_secrets();
        self.back.push(old);
        if self.back.len() > VISITS {
            self.back.remove(0);
        }
        let old = self.back.len().saturating_sub(KEPT);
        for v in &mut self.back[..old] {
            *v = Visit { id: v.id, path: std::mem::take(&mut v.path), ..Visit::default() };
        }
    }
}

impl App {
    /// Goes to a page of the site by its path or address. Orders and known
    /// chats have their own pages; addresses elsewhere open in the browser
    /// after a question.
    pub(super) fn go(&mut self, to: &str) {
        let to = to.trim();
        let Some(path) = crate::site::local(to).filter(|_| !to.starts_with('#')) else {
            // Nothing but web addresses may get to the browser.
            if to.starts_with("https://") || to.starts_with("http://") {
                self.link = Some(to.to_owned());
            }
            return;
        };
        match place(&path) {
            Place::Order(id) => return self.open_order(id),
            Place::Chats => return self.page = Page::Chats,
            Place::Sales => return self.page = Page::Sales,
            Place::Purchases => return self.page = Page::Purchases,
            Place::Offers => return self.page = Page::Offers,
            Place::Finances => return self.page = Page::Finances,
            Place::Chat(node) => {
                if let Some(chat) = self.chats.iter().find(|x| x.id.to_string() == node).map(|x| x.id) {
                    self.page = Page::Chats;
                    return self.open_chat(Some(chat));
                }
                if node.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
                    let name = if node == "flood" { t("Public chat", "Загальний чат") } else { t("Chat", "Чат") };
                    return self.talk(node, name);
                }
            }
            Place::Site => {}
        }
        // Coming from elsewhere, the last page here would only confuse.
        let elsewhere = self.page != Page::Site || self.site.cur.doc.is_none();
        self.page = Page::Site;
        if is_home(&path) && self.site.catalog.is_some() {
            self.site.leave("");
            self.site.cur.doc = Some(Rc::default());
            return;
        }
        if elsewhere {
            self.site.leave(&path);
        }
        let ticket = self.get_page(Page::Site, &path);
        self.site.waiting = Some((ticket, (!elsewhere).then_some(path)));
    }

    fn refresh_site(&mut self) {
        if self.site.cur.busy() {
            return;
        }
        let path = self.site.cur.path.clone();
        let ticket = self.get_page(Page::Site, &path);
        self.site.cur.error = None;
        self.site.waiting = Some((ticket, None));
    }

    fn go_back(&mut self) {
        if self.site.cur.busy() {
            return;
        }
        if let Some(v) = self.site.back.pop() {
            self.site.cur = v;
            (self.site.waiting, self.site.dialog) = (None, None);
        }
    }

    pub(super) fn got_page(&mut self, ctx: &egui::Context, ticket: u32, answer: Result<Doc, String>) {
        // The user has gone somewhere else meanwhile.
        if self.site.waiting.as_ref().is_none_or(|w| w.0 != ticket) {
            return;
        }
        let new = self.site.waiting.take().and_then(|w| w.1);
        if new.is_none() && self.site.cur.busy() {
            return;
        }
        match answer {
            Ok(doc) => {
                if let Place::Order(id) = place(&doc.path) {
                    if new.is_none() {
                        self.site.cur = self.site.back.pop().unwrap_or_default();
                    }
                    return self.open_order(id);
                }
                if let Some(path) = new {
                    self.site.leave(&path);
                }
                let mut doc = doc;
                if is_home(&doc.path)
                    && let Some(mut catalog) = Catalog::new(&doc.blocks)
                {
                    if let Some(old) = self.site.catalog.take() {
                        catalog.find = old.find;
                    }
                    self.site.catalog = Some(catalog);
                    doc.blocks.clear();
                }
                self.site.cur.show(doc);
            }
            Err(why) => {
                if new.is_none() && self.site.cur.doc.is_some() {
                    return self.say(ctx, why);
                }
                if let Some(path) = new {
                    self.site.leave(&path);
                }
                self.site.cur.error = Some(why);
            }
        }
    }

    // ---- forms ----

    fn press(&mut self, at: At, key: u64, button: usize, sure: bool) {
        let Some(v) = self.site.visit(at) else { return };
        let Some(doc) = v.doc.clone() else { return };
        let (Some(form), Some(filled)) = (form_of(&doc.blocks, key), v.forms.get_mut(&key)) else { return };
        if filled.sent.is_some() {
            return;
        }
        let pressed = form.buttons.get(button);
        if !sure && pressed.is_some_and(|b| !b.sure.is_empty()) {
            self.site.ask = Some(Ask::Sure(at, key, button));
            return;
        }
        let fields = answers(form, filled, pressed);
        if form.get {
            return self.go(&address(&form.action, &fields));
        }
        filled.errors.clear();
        filled.error.clear();
        let action = if form.action.is_empty() { &doc.path } else { &form.action };
        let ticket = self.post(Page::Site, action, fields);
        if let Some(filled) = self.site.visit(at).and_then(|v| v.forms.get_mut(&key)) {
            filled.sent = Some(ticket);
        }
    }

    /// A file was chosen for the field that asked for a picture.
    pub(super) fn site_picture(&mut self, file: String) {
        let Some((at, key, i)) = self.site.picking.take() else { return };
        let Some(doc) = self.site.visit(at).and_then(|v| v.doc.clone()) else { return };
        let Some(FieldKind::Picture(to)) = form_of(&doc.blocks, key).and_then(|f| f.fields.get(i)).map(|f| &f.kind) else {
            return;
        };
        let ticket = self.ticket(Page::Site);
        tell(&FromUi::Upload { ticket, to: to.clone(), file: file.clone() });
        if let Some(filled) = self.site.visit(at).and_then(|v| v.forms.get_mut(&key)) {
            filled.errors.clear();
            filled.fields[i].upload = Some((ticket, file));
        }
    }

    fn got_picture(&mut self, ctx: &egui::Context, at: At, key: u64, i: usize, answer: Result<Posted, String>) {
        let Some(v) = self.site.visit(at) else { return };
        let Some(doc) = v.doc.clone() else { return };
        let (Some(form), Some(filled)) = (form_of(&doc.blocks, key), v.forms.get_mut(&key)) else { return };
        let Some((_, file)) = filled.fields[i].upload.take() else { return };
        let why = match answer {
            Ok(p) if p.error.is_empty() && p.file != 0 => {
                let typed = &mut filled.fields[i];
                let number = p.file.to_string();
                typed.text = if typed.text.is_empty() { number.clone() } else { format!("{},{number}", typed.text) };
                typed.pictures.push((number, file));
                // A picture of its own, like that of the profile, is done now.
                if form.action.is_empty() && form.buttons.is_empty() {
                    self.say(ctx, t("Picture saved", "Зображення збережено"));
                    if at == At::Here {
                        self.refresh_site();
                    }
                }
                return;
            }
            Ok(p) if p.error.is_empty() => t("FunPay did not take the picture", "FunPay не прийняв зображення").to_owned(),
            Ok(p) => p.error,
            Err(why) => why,
        };
        filled.errors = vec![(form.fields[i].name.clone(), why)];
    }

    pub(super) fn got_posted(&mut self, ctx: &egui::Context, ticket: u32, answer: Result<Posted, String>) {
        let site = &mut self.site;
        if let Some(v) = std::iter::once(&mut site.cur).chain(&mut site.back).find(|v| v.more == Some(ticket)) {
            v.more = None;
            let why = match answer {
                Ok(Posted { error, .. }) if !error.is_empty() => error,
                Ok(Posted { page, .. }) => {
                    if let Some(doc) = v.doc.as_mut().map(Rc::make_mut) {
                        extend(doc, page.unwrap_or_default(), false);
                    }
                    v.heights.clear();
                    return;
                }
                Err(why) => why,
            };
            return self.say(ctx, why);
        }
        match site.asked(ticket) {
            Some((at, key, Some(i))) => self.got_picture(ctx, at, key, i, answer),
            Some((at, key, None)) => self.got_answer(ctx, at, key, answer),
            None => {}
        }
    }

    /// What FunPay says to a form.
    fn got_answer(&mut self, ctx: &egui::Context, at: At, key: u64, answer: Result<Posted, String>) {
        let Some(v) = self.site.visit(at) else { return };
        let Some(doc) = v.doc.clone() else { return };
        let (Some(form), Some(filled)) = (form_of(&doc.blocks, key), v.forms.get_mut(&key)) else { return };
        filled.sent = None;
        let p = match answer {
            Ok(p) => p,
            Err(error) => Posted { error, ..Posted::default() },
        };
        let refused = !p.error.is_empty() || !p.errors.is_empty();
        filled.error.clone_from(&p.error);
        filled.errors = p.errors;
        if refused && at != At::Here && at != At::Dialog {
            self.say(ctx, p.error);
            return;
        }
        if refused && p.page.is_none() {
            return;
        }
        if !refused {
            filled.forget_secrets(form);
        }
        let quiet = p.message.is_empty() && p.page.is_none() && p.pay.is_none() && p.to.is_empty();
        if !p.message.is_empty() {
            self.say(ctx, p.message);
        }
        // An order may also lead to its payment by an address alone.
        let buys = form.action.starts_with("orders/") || form.action.contains("payment");
        let away = Some(&p.to).filter(|to| buys && to.starts_with("https://") && crate::site::local(to).is_none());
        if let Some(pay) = p.pay.or_else(|| Some(Form { action: away?.clone(), get: true, ..Form::default() })) {
            self.site.ask = Some(Ask::Pay(pay));
            return;
        }
        if matches!(at, At::Back(_)) {
            return;
        }
        if let Some(page) = p.page {
            // Another part of a list, chosen by a filter that FunPay applies.
            if at == At::Here && form.fields.iter().any(|f| f.name == "continue") {
                if let Some(doc) = self.site.cur.doc.as_mut().map(Rc::make_mut) {
                    extend(doc, page, true);
                }
                self.site.cur.lenses.values_mut().for_each(Lens::renew);
                self.site.cur.heights.clear();
            } else {
                self.site.last_id += 1;
                let mut dialog = Visit { id: self.site.last_id, ..Visit::default() };
                dialog.show(page);
                self.site.dialog = Some(dialog);
            }
        }
        if !p.to.is_empty() {
            self.site.dialog = None;
            let same = |a: &str, b: &str| a.trim_matches('/') == b.trim_matches('/');
            if crate::site::local(&p.to).is_some_and(|to| same(&to, &self.site.cur.path)) {
                self.refresh_site();
            } else {
                self.go(&p.to);
            }
        } else if quiet {
            self.say(ctx, t("Sent", "Надіслано"));
            self.site.dialog = None;
            self.refresh_site();
        }
    }

    // ---- the page ----

    fn act(&mut self, at: At, act: Act) {
        match act {
            Act::Go(to) => self.go(&to),
            Act::Press(key, button) => self.press(at, key, button, false),
            Act::Pick(key, field) => {
                self.site.picking = Some((at, key, field));
                self.pick(Pick::Picture);
            }
            Act::Browser(path) => platform::open_url(&web(&path)),
            Act::Picture(url) if kit::trusted_host(&url) => self.site.picture = Some(url),
            Act::Picture(url) => self.go(&url),
        }
    }

    pub(super) fn site_page(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let cur = &self.site.cur;
        if self.conn == Conn::Online && cur.doc.is_none() && cur.error.is_none() && self.site.waiting.is_none() {
            self.refresh_site();
        }
        self.site_keys(ui.ctx());
        self.site_strip(ui);
        let mut cur = std::mem::take(&mut self.site.cur);
        let mut acts = vec![];
        let mut more = false;
        if let Some(why) = &cur.error {
            empty(ui, &th, t("Couldn't open this page", "Не вдалося відкрити цю сторінку"), why);
            let mut again = false;
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                again = kit::button(ui, &th, t("Try again", "Спробувати ще раз"), true).clicked();
                if kit::button(ui, &th, t("Open in browser", "Відкрити в браузері"), false).clicked() {
                    acts.push(Act::Browser(cur.path.clone()));
                }
            });
            if again {
                // Without an error, an empty page loads by itself.
                cur.error = None;
            }
        } else if let Some(catalog) = self.site.catalog.as_mut().filter(|_| cur.doc.is_some() && is_home(&cur.path)) {
            acts.extend(catalog.show(ui, &th, cur.id).map(Act::Go));
        } else if let Some(doc) = cur.doc.clone() {
            egui::ScrollArea::vertical().id_salt(("site", cur.id)).auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::NONE.inner_margin(egui::Margin { left: 24, right: 24, top: 6, bottom: 26 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if doc.blocks.is_empty() {
                        let text = t(
                            "There is nothing on this page that can be shown here.",
                            "На цій сторінці немає нічого, що можна показати тут.",
                        );
                        kit::muted(ui, &th, text);
                    }
                    acts = cur.draw(ui, &th, &mut self.images);
                    if let Some(form) = &doc.more {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            let text = form.buttons.first().map_or(t("Show more", "Показати ще"), |b| &b.text);
                            more = ui.add_enabled_ui(cur.more.is_none(), |ui| kit::button(ui, &th, text, false)).inner.clicked();
                            if cur.more.is_some() {
                                kit::spinner(ui, &th);
                            }
                        });
                    }
                });
            });
            if let Some(form) = doc.more.as_ref().filter(|_| more) {
                cur.more = Some(self.post(Page::Site, &form.action, answers(form, &Filled::new(form), None)));
            }
        }
        self.site.cur = cur;
        for a in acts {
            self.act(At::Here, a);
        }
        self.site_windows(ui.ctx());
    }

    fn site_keys(&mut self, ctx: &egui::Context) {
        let s = &self.site;
        if s.dialog.is_some() || s.ask.is_some() || s.picture.is_some() || self.link.is_some() {
            return;
        }
        let (back, again) = ctx.input_mut(|i| {
            let back = i.consume_key(Modifiers::ALT, Key::ArrowLeft) || i.pointer.button_clicked(egui::PointerButton::Extra1);
            (back, i.consume_key(Modifiers::NONE, Key::F5) || i.consume_key(Modifiers::CTRL, Key::R))
        });
        if back {
            self.go_back();
        } else if again && self.site.waiting.is_none() {
            self.refresh_site();
        }
    }

    /// Back, the title, what can be done with the page, and the main places.
    fn site_strip(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let doc = self.site.cur.doc.clone();
        let title = match &doc {
            _ if is_home(&self.site.cur.path) => t("Games", "Ігри"),
            Some(doc) if !doc.title.is_empty() => &doc.title,
            Some(_) => "FunPay",
            None if self.site.waiting.is_some() => t("Loading…", "Завантаження…"),
            None => "FunPay",
        };
        egui::Frame::NONE.inner_margin(egui::Margin { left: 15, right: 20, top: 16, bottom: 0 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // As high as with a button in it.
                ui.set_min_height(32.0);
                let known = !self.site.back.is_empty();
                if ui.add_enabled_ui(known, |ui| kit::icon_button(ui, &th, Icon::Back, t("Back", "Назад"))).inner.clicked() {
                    self.go_back();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if kit::icon_button(ui, &th, Icon::Globe, t("Open in browser", "Відкрити в браузері")).clicked()
                    {
                        platform::open_url(&web(&self.site.cur.path));
                    }
                    let refresh = kit::icon_button(ui, &th, Icon::Refresh, t("Refresh", "Оновити")).clicked();
                    if refresh && self.site.waiting.is_none() {
                        self.refresh_site();
                    }
                    if self.site.waiting.is_some() {
                        kit::spinner(ui, &th);
                    }
                    if let Some(doc) = &doc {
                        self.chat_button(ui, &th, doc);
                    }
                    ui.add_space(8.0);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let g = kit::one_line(ui.painter(), title, bold(24.0), c(th.text), ui.available_width());
                        let cut = g.elided;
                        let r = ui.label(g);
                        if cut {
                            r.on_hover_text(title);
                        }
                    });
                });
            });
        });
        egui::Frame::NONE.inner_margin(egui::Margin { left: 24, right: 20, top: 0, bottom: 6 }).show(ui, |ui| {
            let mine = format!("users/{}/", self.me.id);
            let places = [
                ("", t("Catalog", "Каталог")),
                (&mine, t("My profile", "Мій профіль")),
                ("account/settings", t("Account settings", "Налаштування акаунту")),
                ("account/notices", t("Notices", "Сповіщення")),
                ("chat/?node=flood", t("Public chat", "Чат")),
                ("trade/info", t("Rules", "Правила")),
                ("promo/lootery", t("Lottery", "Лутерея")),
            ];
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(17.0, 0.0);
                for (path, name) in places {
                    let on = self.site.cur.path.trim_matches('/') == path.trim_matches('/');
                    if tab(ui, &th, name, on).clicked() {
                        self.go(path);
                    }
                }
            });
        });
    }

    /// The button that leads to the conversation a page is about.
    fn chat_button(&mut self, ui: &mut Ui, th: &Theme, doc: &Doc) {
        let node = &doc.chat;
        if node.is_empty() || peer_of(node, self.me.id) == Some(self.me.id) {
            return;
        }
        let text = if node.starts_with("users-") {
            t("Write a message", "Написати")
        } else {
            t("Chat of this game", "Чат гри")
        };
        if kit::button(ui, th, text, false).clicked() {
            let name = if doc.chat_name.is_empty() { &doc.title } else { &doc.chat_name };
            self.talk(node, name);
        }
    }

    // ---- windows over the page ----

    fn site_windows(&mut self, ctx: &egui::Context) {
        let th = self.theme.clone();
        self.dialog_window(ctx, &th);
        self.ask_window(ctx, &th);
        self.picture_window(ctx, &th);
    }

    /// Content FunPay shows in a window of its own.
    fn dialog_window(&mut self, ctx: &egui::Context, th: &Theme) {
        let Some(mut v) = self.site.dialog.take() else { return };
        let room = ctx.content_rect().size();
        let mut acts = vec![];
        let m = egui::Modal::new(egui::Id::unique("site-dialog")).frame(kit::dialog(th)).show(ctx, |ui| {
            ui.set_width((room.x - 90.0).min(620.0));
            ui.horizontal(|ui| {
                let title = v.doc.as_ref().map_or("", |d| d.title.as_str());
                let title = if title.is_empty() { "FunPay" } else { title };
                let g = kit::one_line(ui.painter(), title, bold(18.0), c(th.text), ui.available_width() - 40.0);
                ui.label(g);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if kit::icon_button(ui, th, Icon::Close, t("Close", "Закрити")).clicked() {
                        ui.close();
                    }
                });
            });
            ui.add_space(4.0);
            egui::ScrollArea::vertical().id_salt(v.id).max_height(room.y - 170.0).show(ui, |ui| {
                acts = v.draw(ui, th, &mut self.images);
            });
        });
        let covered = self.site.ask.is_some() || self.site.picture.is_some() || self.link.is_some();
        if !m.should_close() || covered || v.busy() {
            self.site.dialog = Some(v);
        }
        for a in acts {
            self.act(At::Dialog, a);
        }
    }

    fn ask_window(&mut self, ctx: &egui::Context, th: &Theme) {
        let Some(ask) = self.site.ask.take() else { return };
        let (mut yes, mut doc) = (false, None);
        let m = egui::Modal::new(egui::Id::unique("site-ask")).frame(kit::dialog(th)).show(ctx, |ui| {
            ui.set_width(440.0);
            let title = |ui: &mut Ui, text: &str| {
                ui.add(egui::Label::new(egui::RichText::new(text).font(bold(18.0)).color(c(th.text))).wrap());
                ui.add_space(4.0);
            };
            let mut go = t("Go on", "Продовжити");
            match &ask {
                Ask::Sure(at, key, button) => {
                    let Some(v) = self.site.visit(*at) else { return ui.close() };
                    doc.clone_from(&v.doc);
                    let form = doc.as_ref().and_then(|d| form_of(&d.blocks, *key));
                    let (Some(form), Some(filled)) = (form, v.forms.get(key)) else { return ui.close() };
                    let Some(b) = form.buttons.get(*button) else { return ui.close() };
                    title(ui, &b.sure);
                    go = &b.text;
                    // What goes out, so that a wrong sum is seen in time.
                    for (name, value) in form::summary(form, filled) {
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui(vec2(150.0, 20.0), |ui| {
                                ui.set_width(150.0);
                                kit::muted(ui, th, name)
                            });
                            ui.add(egui::Label::new(egui::RichText::new(value).size(14.0).color(c(th.text))).wrap());
                        });
                    }
                }
                Ask::Pay(form) => match pay_host(form) {
                    Some(host) => {
                        title(ui, t("The payment goes on in the browser", "Оплата продовжиться в браузері"));
                        let text = match crate::i18n::is_ukrainian() {
                            true => format!("Відкриється сайт {host}. Поверніться сюди, коли оплатите."),
                            false => format!("The site {host} will open. Come back here when you have paid."),
                        };
                        kit::muted(ui, th, &text);
                    }
                    None => {
                        title(ui, t("This payment cannot be opened", "Цю оплату неможливо відкрити"));
                        kit::muted(ui, th, t("Its address is not a safe one.", "Її адреса небезпечна."));
                        go = "";
                    }
                },
            }
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                if !go.is_empty() && kit::button(ui, th, go, true).clicked() {
                    yes = true;
                    ui.close();
                }
                if kit::button(ui, th, t("Cancel", "Скасувати"), false).clicked() {
                    ui.close();
                }
            });
        });
        match ask {
            Ask::Sure(at, key, button) if yes => self.press(at, key, button, true),
            Ask::Pay(form) if yes => {
                if !open_payment(&form) {
                    self.say(ctx, t("Couldn't open the payment", "Не вдалося відкрити оплату"));
                }
            }
            ask if !m.should_close() => self.site.ask = Some(ask),
            _ => {}
        }
    }

    /// A picture of the page in full size.
    fn picture_window(&mut self, ctx: &egui::Context, th: &Theme) {
        let Some(url) = self.site.picture.clone() else { return };
        let large = format!("{url}{}", kit::FULL);
        let tex = self.images.get(ctx, &large, 2048);
        let room = ctx.content_rect().size() - vec2(48.0, 48.0);
        let frame = egui::Frame::NONE;
        let m = egui::Modal::new(egui::Id::unique("site-picture")).frame(frame).show(ctx, |ui| {
            let size = tex.as_ref().map_or(vec2(260.0, 160.0), |x| {
                let px = x.resolution_vec2() / ctx.pixels_per_point();
                px * (room.x / px.x).min(room.y / px.y).min(1.0)
            });
            let (rect, r) = ui.allocate_exact_size(size, Sense::click());
            match &tex {
                Some(tex) => egui::Image::new((tex.id(), size)).paint_at(ui, rect),
                None => {
                    let failed = self.images.failed(&large);
                    let bad = t("Couldn't load the picture", "Не вдалося завантажити зображення");
                    let text = if failed { bad } else { t("Loading…", "Завантаження…") };
                    ui.painter().rect_filled(rect, kit::round(th), c(th.panel));
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, regular(14.0), c(th.muted));
                }
            }
            if r.on_hover_text(t("Close", "Закрити")).clicked() {
                ui.close();
            }
        });
        if m.should_close() {
            self.site.picture = None;
            self.images.drop_full();
        }
    }
}

/// The address of a page for the browser.
fn web(path: &str) -> String {
    let lang = if crate::i18n::is_ukrainian() { "uk" } else { "en" };
    format!("https://funpay.com/{lang}/{path}")
}

/// Hands a payment to the browser through a small file that sends the form.
fn open_payment(form: &Form) -> bool {
    if form.get && form.fields.is_empty() && pay_host(form).is_some() {
        platform::open_url(form.action.trim());
        return true;
    }
    let Some(page) = payment_page(form) else { return false };
    let path = std::env::temp_dir().join("funpay-tray-payment.html");
    if std::fs::write(&path, page).is_err() {
        return false;
    }
    platform::open_page(&path);
    // It names the payment, so it does not stay around.
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(60));
        let _ = std::fs::remove_file(path);
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[&str]) -> Block {
        let row = |s: &&str| Row { cells: vec![Cell { text: (*s).into(), ..Cell::default() }], ..Row::default() };
        Block::Table(Table { rows: rows.iter().map(row).collect(), ..Table::default() })
    }

    fn group(s: &str) -> Block {
        Block::Group(vec![Block::Heading(4, s.into())])
    }

    #[test]
    fn knows_the_apps_own_places() {
        assert_eq!(place("orders/ABCD1234/"), Place::Order("ABCD1234"));
        assert_eq!(place("orders/new"), Place::Site);
        assert_eq!(place("orders/"), Place::Purchases);
        assert_eq!(place("orders/trade"), Place::Sales);
        assert_eq!(place("orders/trade?state=paid"), Place::Site);
        assert_eq!(place("chat/"), Place::Chats);
        assert_eq!(place("chat/?node=users-1-2"), Place::Chat("users-1-2"));
        assert_eq!(place("chat/?x=1&node=flood"), Place::Chat("flood"));
        assert_eq!(place(""), Place::Site);
        assert_eq!(place("lots/210/"), Place::Site);
        assert_eq!(place("lots/210/trade"), Place::Offers);
        assert_eq!(place("account/balance"), Place::Finances);
    }

    #[test]
    fn further_rows_join_their_table() {
        let mut doc = Doc { blocks: vec![table(&["a"]), Block::Line, group("x")], more: Some(Form::default()), ..Doc::default() };
        extend(&mut doc, Doc { blocks: vec![table(&["b", "c"])], ..Doc::default() }, false);
        assert_eq!(doc.blocks[0], table(&["a", "b", "c"]));
        assert!(doc.more.is_none());
        extend(&mut doc, Doc { blocks: vec![table(&["d"])], ..Doc::default() }, true);
        assert_eq!(doc.blocks[0], table(&["d"]));
        assert_eq!(doc.blocks.len(), 3);
    }

    #[test]
    fn further_reviews_join_their_list() {
        let list = vec![Block::Line, Block::Group(vec![Block::Line, group("a"), group("b"), Block::Line]), Block::Line];
        let mut doc = Doc { blocks: list, ..Doc::default() };
        extend(&mut doc, Doc { blocks: vec![group("c")], ..Doc::default() }, false);
        assert_eq!(doc.blocks[1], Block::Group(vec![Block::Line, group("a"), group("b"), group("c"), Block::Line]));
        extend(&mut doc, Doc { blocks: vec![group("d")], ..Doc::default() }, true);
        assert_eq!(doc.blocks[1], Block::Group(vec![Block::Line, group("d"), Block::Line]));
        // An empty page takes whatever comes.
        let mut doc = Doc::default();
        extend(&mut doc, Doc { blocks: vec![table(&["a"]), group("a")], ..Doc::default() }, true);
        assert_eq!(doc.blocks.len(), 2);
    }

    #[test]
    fn finds_the_filters_and_keeps_them() {
        let field = |name: &str| Field { name: name.into(), ..Field::default() };
        let mut offers = Table::default();
        offers.rows.push(Row { tags: vec![("f-type".into(), "x".into())], ..Row::default() });
        let forms =
            [Form { fields: vec![field("query")], ..Form::default() }, Form { fields: vec![field("f-type")], ..Form::default() }];
        let [search, filter] = forms.map(Block::Form);
        let doc = Doc { path: "lots/1/".into(), blocks: vec![search, filter, Block::Table(offers)], ..Doc::default() };
        let mut v = Visit::default();
        v.show(doc.clone());
        let key = v.filter.expect("the second form");
        assert!(matches!(form_of(&doc.blocks, key), Some(f) if f.fields[0].name == "f-type"));
        v.forms.insert(key, Filled { error: "kept".into(), ..Filled::default() });
        v.forms.insert(key - 1, Filled::default());
        v.show(doc);
        assert_eq!(v.forms.len(), 1);
        assert_eq!(v.forms[&key].error, "kept");
    }

    #[test]
    fn going_back_finds_the_way() {
        let mut s = SiteView::default();
        s.cur.show(Doc { path: "a".into(), ..Doc::default() });
        for i in 0..60 {
            s.leave(&i.to_string());
            // Pages that never came are not worth going back to.
            if i % 2 == 0 {
                s.cur.show(Doc { path: i.to_string(), ..Doc::default() });
            }
        }
        assert_eq!(s.back.len(), 31);
        assert_eq!(s.back.iter().filter(|v| v.doc.is_some()).count(), KEPT);
        assert_eq!(s.back.last().map(|v| v.path.as_str()), Some("58"));
        assert_eq!(s.back[0].path, "a");
    }
}
