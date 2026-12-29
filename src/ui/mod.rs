//! The window. It holds a copy of the service's state and sends back actions;
//! it never sees the session key after it has been handed over.
mod chats;
mod finances;
mod kit;
mod offers;
mod order;
mod orders;
mod pages;
mod photo;
mod reviews;
mod site;
mod withdraw;

use crate::config::Config;
use crate::i18n::t;
use crate::model::*;
use crate::platform::{self, Pick};
use crate::theme::{Pattern, Theme};
use eframe::egui::{self, Color32, CornerRadius, Key, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use kit::{Icon, Images, bold, c, regular};
use offers::OffersView;
use order::OrderView;
use photo::Photo;
use reviews::ReviewList;
use site::SiteView;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use withdraw::Withdrawal;

pub fn run() {
    chats::forget_pasted();
    let cfg = Config::load();
    cfg.apply_lang();
    let [w, h] = cfg.window.map(|v| if v.is_finite() { v } else { 800.0 });
    let (mut size, mut place) = ([w.clamp(760.0, 4000.0), h.clamp(420.0, 3000.0)], None);
    if let Some([x, y, room_w, room_h]) = platform::work_area() {
        // Keep the whole window above the taskbar, title bar included.
        let frame = [16.0, 40.0];
        size = [size[0].min(room_w - frame[0]).max(320.0), size[1].min(room_h - frame[1]).max(240.0)];
        place = Some([x + (room_w - size[0] - frame[0]) / 2.0, y + (room_h - size[1] - frame[1]) / 2.0]);
    }
    let icon = egui::IconData { rgba: crate::iconart::icon_rgba(64, 0, false), width: 64, height: 64 };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("FunPay Tray")
        .with_app_id("funpay-tray")
        .with_inner_size(size)
        .with_min_inner_size([size[0].min(760.0), size[1].min(420.0)])
        .with_icon(icon);
    if let Some(at) = place {
        viewport = viewport.with_position(at);
    }
    let options = eframe::NativeOptions { viewport, centered: place.is_none(), ..Default::default() };
    let r = eframe::run_native("FunPay Tray", options, Box::new(|cc| Ok(Box::new(App::new(cc, cfg)))));
    if let Err(e) = r {
        platform::fatal(&format!(
            "{}\n\n{e}",
            t(
                "The window needs a graphics driver with OpenGL 2.0 or newer. Notifications keep working without it.",
                "Вікну потрібен графічний драйвер з OpenGL 2.0 або новішим. Сповіщення працюють і без нього."
            )
        ));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Chats,
    Sales,
    Purchases,
    Finances,
    Reviews,
    Offers,
    /// Any page of the site, the catalog to begin with.
    Site,
    /// One order; `order.id` says which.
    Order,
    Raise,
    Themes,
    Settings,
}

/// One conversation as shown on screen.
#[derive(Default)]
struct Thread {
    msgs: Vec<Msg>,
    loaded: bool,
    more: bool,
    loading_older: bool,
    error: Option<String>,
    draft: String,
    picture: Option<String>,
    viewing: (String, String),
    /// Content height before older messages were put on top.
    anchor: Option<f32>,
    scroll_to: Option<f32>,
    to_bottom: bool,
    /// Heights of messages as last drawn, so those out of sight can be skipped.
    heights: HashMap<i64, f32>,
    /// The width and theme those heights belong to.
    heights_for: (u32, usize),
}

impl Thread {
    fn merge(&mut self, me: i64, new: Vec<Msg>, reset: bool) {
        self.heights.clear();
        if reset {
            self.msgs.retain(|m| m.id < 0);
        }
        for m in new {
            if m.author == me {
                // The real message takes the place of the one shown while sending.
                let same = |p: &Msg| {
                    p.id < 0 && p.delivery != Delivery::Failed && p.text == m.text && p.image.is_some() == m.image.is_some()
                };
                if let Some(i) = self.msgs.iter().position(same) {
                    self.msgs.remove(i);
                }
            }
            match self.msgs.iter_mut().find(|x| x.id == m.id) {
                Some(x) => *x = m,
                None => self.msgs.push(m),
            }
        }
        self.msgs.sort_by_key(|m| if m.id < 0 { (1, -m.id) } else { (0, m.id) });
        // Follow-up messages carry no author block, so they may lack a name.
        let mut names: HashMap<i64, String> = HashMap::new();
        for m in &mut self.msgs {
            if m.author_name.is_empty() {
                m.author_name = names.get(&m.author).cloned().unwrap_or_default();
            } else {
                names.insert(m.author, m.author_name.clone());
            }
        }
    }
}

#[derive(Default)]
struct OrderList {
    items: Vec<Order>,
    more: bool,
    loading: bool,
    asked: bool,
    error: Option<String>,
}

/// What a file dialog was for and which file came out of it.
type Picked = (Pick, Option<String>);

#[derive(Default)]
struct MoneyList {
    kind: MoneyKind,
    balances: Balances,
    items: Vec<Money>,
    more: bool,
    loading: bool,
    asked: bool,
    error: Option<String>,
}

pub struct App {
    from: Receiver<ToUi>,
    cfg: Config,
    cfg_saved: Config,
    cfg_touched: f64,
    theme: Rc<Theme>,
    themed: Option<Theme>,
    tile: Option<(Pattern, egui::TextureHandle)>,
    conn: Conn,
    me: Me,
    chats: Vec<Chat>,
    buyers: HashMap<i64, Buyer>,
    mute_until: Option<i64>,
    page: Page,
    open: Option<i64>,
    threads: HashMap<i64, Thread>,
    next_tmp: i64,
    search: String,
    only_unread: bool,
    orders: [OrderList; 2],
    side: Side,
    money: MoneyList,
    reviews: ReviewList,
    /// Orders with a review that has not been shown yet.
    new_reviews: Vec<String>,
    site: SiteView,
    order: OrderView,
    offers: OffersView,
    cash: Withdrawal,
    /// Which page waits for the answer to which request.
    tickets: HashMap<u32, Page>,
    next_ticket: u32,
    order_search: String,
    order_state: Option<OrderState>,
    raise: Vec<RaiseGroup>,
    raise_busy: bool,
    raise_error: Option<String>,
    raise_asked: bool,
    images: Images,
    key_input: String,
    key_visible: bool,
    theme_code_error: bool,
    link: Option<String>,
    /// The chat whose note is being edited, and the text so far.
    note_edit: Option<(i64, String)>,
    photo: Option<Photo>,
    update: Update,
    pasted: u32,
    note: Option<(String, f64)>,
    picks: (Sender<Picked>, Receiver<Picked>),
    hwnd: isize,
    focused: bool,
    minimized: bool,
    size: Vec2,
}

fn tell(m: &FromUi) {
    let mut out = std::io::stdout().lock();
    let _ = serde_json::to_writer(&mut out, m);
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, cfg: Config) -> Self {
        let ctx = cc.egui_ctx.clone();
        let (tx, from) = channel();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if let Ok(m) = serde_json::from_str::<ToUi>(&line)
                    && tx.send(m).is_err()
                {
                    return;
                }
                wake.request_repaint();
            }
            // The service is gone, so this window has nothing left to show.
            let _ = tx.send(ToUi::Quit);
            wake.request_repaint();
        });
        tell(&FromUi::Ready);
        let theme = Rc::new(cfg.active_theme());
        Self {
            from,
            cfg_saved: cfg.clone(),
            cfg_touched: 0.0,
            theme,
            themed: None,
            tile: None,
            conn: Conn::Connecting,
            me: Me::default(),
            chats: vec![],
            buyers: HashMap::new(),
            mute_until: None,
            page: Page::Chats,
            open: None,
            threads: HashMap::new(),
            next_tmp: 0,
            search: String::new(),
            only_unread: false,
            orders: Default::default(),
            side: Side::Sales,
            money: MoneyList::default(),
            reviews: ReviewList::default(),
            new_reviews: vec![],
            site: SiteView::default(),
            order: OrderView::default(),
            offers: OffersView::default(),
            cash: Withdrawal::default(),
            tickets: HashMap::new(),
            next_ticket: 0,
            order_search: String::new(),
            order_state: None,
            raise: vec![],
            raise_busy: false,
            raise_error: None,
            raise_asked: false,
            images: Images::new(&ctx),
            key_input: String::new(),
            key_visible: false,
            theme_code_error: false,
            link: None,
            note_edit: None,
            photo: None,
            update: Update::Idle,
            pasted: 0,
            note: None,
            picks: channel(),
            hwnd: native_handle(cc),
            focused: false,
            minimized: false,
            size: vec2(cfg.window[0], cfg.window[1]),
            cfg,
        }
    }

    fn receive(&mut self, ctx: &egui::Context, m: ToUi) {
        match m {
            ToUi::Conn(conn) => {
                if conn == Conn::SignedOut {
                    self.me = Me::default();
                    self.chats.clear();
                    self.buyers.clear();
                    self.threads.clear();
                    self.open = None;
                    self.orders = Default::default();
                    self.money = MoneyList::default();
                    self.reviews = ReviewList::default();
                    self.new_reviews.clear();
                    self.site = SiteView::default();
                    self.order = OrderView::default();
                    self.offers = OffersView::default();
                    self.cash = Withdrawal::default();
                    self.tickets.clear();
                    self.raise.clear();
                    self.raise_asked = false;
                }
                if conn == Conn::Online && matches!(self.conn, Conn::Connecting | Conn::BadKey) {
                    self.key_input.clear();
                }
                self.conn = conn;
            }
            ToUi::Me(me) => self.me = me,
            ToUi::Cfg(cfg) => {
                // Local edits that have not been saved yet win.
                if self.cfg == self.cfg_saved {
                    self.cfg = *cfg.clone();
                    self.cfg.apply_lang();
                }
                self.cfg_saved = *cfg;
            }
            ToUi::Chats(chats) => self.chats = chats,
            ToUi::Buyers(list) => self.buyers = list.into_iter().collect(),
            ToUi::History { chat, msgs, reset, more } => {
                let me = self.me.id;
                let th = self.threads.entry(chat).or_default();
                let older = th.loading_older && !reset;
                th.merge(me, msgs, reset);
                th.error = None;
                if reset || older {
                    th.more = more;
                    th.loading_older = false;
                }
                if reset && !th.loaded {
                    th.to_bottom = true;
                }
                th.loaded = true;
            }
            ToUi::HistoryFailed { chat, why } => {
                let th = self.threads.entry(chat).or_default();
                th.loading_older = false;
                th.error = Some(why);
            }
            ToUi::Viewing { chat, text, link } => self.threads.entry(chat).or_default().viewing = (text, link),
            ToUi::SendResult { chat, tmp, error } => {
                let th = self.threads.entry(chat).or_default();
                if let Some(m) = th.msgs.iter_mut().find(|m| m.id == tmp && tmp < 0) {
                    m.delivery = if error.is_some() { Delivery::Failed } else { Delivery::Sent };
                }
                if let Some(e) = error {
                    self.say(ctx, e);
                }
            }
            ToUi::Orders { side, items, append, more, error } => {
                let l = &mut self.orders[side as usize];
                l.loading = false;
                l.error = error;
                if l.error.is_some() {
                    return;
                }
                let had = l.items.len();
                for o in items {
                    match l.items.iter_mut().find(|x| x.id == o.id) {
                        Some(x) => *x = o,
                        None => l.items.push(o),
                    }
                }
                // New orders land on top without losing the older pages.
                l.items.sort_by_key(|o| std::cmp::Reverse((o.day.unwrap_or(0), o.minute)));
                if append || had == 0 {
                    l.more = more;
                }
            }
            ToUi::Finances { kind, balances, items, append, more, error } => {
                let l = &mut self.money;
                // An answer for a filter the user has already left.
                if kind != l.kind {
                    return;
                }
                l.loading = false;
                l.error = error;
                if let Some(b) = balances {
                    l.balances = b;
                }
                if l.error.is_some() {
                    return;
                }
                if !append {
                    l.items.clear();
                }
                l.items.extend(items);
                l.more = more;
            }
            ToUi::Reviews { stars, rating, items, append, more, error } => {
                if self.reviews.arrived(stars, rating, error) {
                    self.got_reviews(ctx, items, append, more);
                }
            }
            ToUi::NewReviews(orders) => self.new_reviews = orders,
            ToUi::Page { ticket, answer } => match self.tickets.remove(&ticket) {
                Some(Page::Site) => self.got_page(ctx, ticket, answer),
                Some(Page::Offers) => self.offers_doc(ctx, ticket, answer),
                _ => {}
            },
            ToUi::Posted { ticket, answer } => match self.tickets.remove(&ticket) {
                Some(Page::Site) => self.got_posted(ctx, ticket, answer),
                Some(Page::Offers) => self.offers_posted(ctx, ticket, answer),
                Some(Page::Order) => self.order_posted(ctx, ticket, answer),
                _ => {}
            },
            ToUi::Order { id, answer } => self.got_order(ctx, id, answer),
            ToUi::Desk(answer) => self.got_desk(answer),
            ToUi::Cash { ticket, answer } => {
                self.tickets.remove(&ticket);
                self.got_cash(ctx, ticket, answer);
            }
            ToUi::Sections(answer) => self.got_sections(ctx, answer),
            ToUi::Listing { path, answer } => self.got_listing(ctx, path, answer),
            ToUi::Raise { groups, busy, error } => {
                self.raise = groups;
                self.raise_busy = busy;
                self.raise_error = error;
            }
            ToUi::Update(u) => self.update = u,
            ToUi::Mute(m) => self.mute_until = m,
            ToUi::Show(chat) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                if let Some(chat) = chat {
                    self.page = Page::Chats;
                    self.open_chat(Some(chat));
                }
            }
            ToUi::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn open_chat(&mut self, chat: Option<i64>) {
        if self.open == chat && chat.is_none() {
            return;
        }
        self.open = chat;
        tell(&FromUi::Open(chat));
        if let Some(id) = chat {
            let th = self.threads.entry(id).or_default();
            th.error = None;
            th.to_bottom = true;
            if let Some(c) = self.chats.iter_mut().find(|c| c.id == id) {
                c.unread = false;
            }
        }
        // Keep memory flat: only a handful of conversations stay loaded.
        if self.threads.len() > 8 {
            let open = self.open;
            self.threads.retain(|id, th| Some(*id) == open || !th.draft.is_empty() || th.msgs.iter().any(|m| m.id < 0));
        }
    }

    /// Opens the conversation with somebody, or a public chat, by its textual id.
    fn talk(&mut self, node: &str, name: &str) {
        match self.chats.iter().find(|c| c.node == node).map(|c| c.id) {
            Some(id) => {
                self.page = Page::Chats;
                self.open_chat(Some(id));
            }
            None => tell(&FromUi::Talk { node: node.to_owned(), name: name.to_owned() }),
        }
    }

    /// A number for a request whose answer belongs to `page`.
    fn ticket(&mut self, page: Page) -> u32 {
        self.next_ticket += 1;
        self.tickets.insert(self.next_ticket, page);
        self.next_ticket
    }

    /// Asks for a page of the site; the answer comes back to `page`.
    fn get_page(&mut self, page: Page, path: &str) -> u32 {
        let ticket = self.ticket(page);
        tell(&FromUi::GetPage { ticket, path: path.to_owned() });
        ticket
    }

    /// Sends a form; the answer comes back to `page`.
    fn post(&mut self, page: Page, action: &str, fields: Vec<(String, String)>) -> u32 {
        let ticket = self.ticket(page);
        tell(&FromUi::Post { ticket, action: action.to_owned(), fields });
        ticket
    }

    /// Shows a short note at the bottom of the window.
    fn say(&mut self, ctx: &egui::Context, text: impl Into<String>) {
        self.note = Some((text.into(), ctx.input(|i| i.time) + 4.0));
    }

    fn pick(&self, what: Pick) {
        let (tx, owner) = (self.picks.0.clone(), self.hwnd);
        std::thread::spawn(move || {
            let _ = tx.send((what, platform::pick_file(what, owner)));
        });
    }

    fn picked(&mut self, ctx: &egui::Context, what: Pick, path: String) {
        match what {
            Pick::Sound => {
                self.cfg.sound = path;
                self.flush_cfg();
                tell(&FromUi::PlaySound);
            }
            Pick::Picture if self.page == Page::Themes => {
                self.edit_theme(|t| t.picture = path);
            }
            Pick::Picture if self.page == Page::Site => self.site_picture(path),
            Pick::Picture => {
                if let Some(th) = self.open.and_then(|o| self.threads.get_mut(&o)) {
                    th.picture = Some(path);
                }
            }
            Pick::Csv => {
                let ok = std::fs::write(&path, self.orders_csv()).is_ok();
                self.say(
                    ctx,
                    if ok {
                        t("Orders exported", "Замовлення збережено")
                    } else {
                        t("Couldn't write the file", "Не вдалося записати файл")
                    },
                );
            }
        }
    }

    fn flush_cfg(&mut self) {
        if self.cfg != self.cfg_saved {
            self.cfg_saved = self.cfg.clone();
            tell(&FromUi::SetCfg(Box::new(self.cfg.clone())));
        }
    }

    /// Changes the active theme, first making an own copy of a built-in one.
    fn edit_theme(&mut self, f: impl FnOnce(&mut Theme)) {
        let mut th = self.cfg.active_theme();
        if Theme::is_preset(&th.name) {
            th.name = self.free_name(&format!("{} 2", th.label().trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ')));
            self.cfg.themes.push(th.clone());
        }
        let old = th.name.clone();
        f(&mut th);
        th.tidy();
        if th.name != old && (Theme::is_preset(&th.name) || self.cfg.themes.iter().any(|x| x.name == th.name)) {
            th.name = old.clone();
        }
        self.cfg.theme = th.name.clone();
        if let Some(slot) = self.cfg.themes.iter_mut().find(|x| x.name == old) {
            *slot = th;
        }
    }

    fn free_name(&self, wish: &str) -> String {
        let taken = |n: &str| Theme::is_preset(n) || self.cfg.themes.iter().any(|x| x.name == n);
        let stem = wish.trim_end_matches(|ch: char| ch.is_ascii_digit()).trim_end();
        let stem = if stem.is_empty() { t("Theme", "Тема") } else { stem };
        if !taken(wish) {
            return wish.to_owned();
        }
        (2..).map(|i| format!("{stem} {i}")).find(|n| !taken(n)).unwrap_or_default()
    }

    fn sync_theme(&mut self, ctx: &egui::Context) {
        let want = self.cfg.active_theme();
        if self.themed.as_ref() == Some(&want) {
            return;
        }
        if self.themed.as_ref().map(|t| t.mono) != Some(want.mono) {
            kit::install_fonts(ctx, want.mono);
        }
        kit::apply(ctx, &want);
        let rgb = |v: crate::theme::Rgb| [v.0, v.1, v.2];
        platform::style_window(self.hwnd, rgb(want.base), rgb(want.text), want.dark());
        if self.tile.as_ref().map(|t| t.0) != Some(want.pattern) {
            let tex = ctx.load_texture("pattern", kit::pattern_tile(want.pattern), kit::tile_options());
            self.tile = Some((want.pattern, tex));
        }
        self.theme = Rc::new(want.clone());
        self.themed = Some(want);
        ctx.request_repaint();
    }

    fn unread(&self) -> usize {
        self.chats.iter().filter(|c| c.unread).count()
    }

    fn muted(&self) -> bool {
        self.mute_until.is_some_and(|m| m > now_unix())
    }

    // ---- shell ----

    /// The color of a person's name and frame, from their number of orders.
    fn rank(&self, user: Option<i64>) -> Option<crate::theme::Rgb> {
        let n = self.buyers.get(&user?)?.orders;
        self.theme.rank(n).filter(|_| self.cfg.ranks)
    }

    /// The site's own sections first, then what this app adds.
    fn top_bar(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let bar = ui.max_rect();
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, c(th.line)));
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(8.0);
            let count = |n: usize| if n > 0 { n.to_string() } else { String::new() };
            let balance =
                self.money.balances.first().map(|b| format!("{}\u{a0}{}", money(b.1), b.0)).or(self.me.balances.first().cloned());
            let mut tabs = [
                (Page::Chats, t("Messages", "Повідомлення"), count(self.unread())),
                (Page::Sales, t("Sales", "Продажі"), String::new()),
                (Page::Purchases, t("Purchases", "Покупки"), String::new()),
                (Page::Finances, t("Finances", "Фінанси"), String::new()),
                (Page::Reviews, t("Reviews", "Відгуки"), count(self.new_reviews.len())),
                (Page::Offers, t("My offers", "Пропозиції"), String::new()),
                (Page::Site, t("Games", "Ігри"), String::new()),
            ];
            let measure = |s: &str, size| ui.painter().layout_no_wrap(s.to_owned(), bold(size), c(th.text)).size().x;
            let extra_width = |s: &str| if s.is_empty() { 0.0 } else { measure(s, 12.0) + 5.0 };
            // What the tabs leave free, next to the bell and the picture on the right.
            let more = measure(t("More", "Ще"), 14.0) + 14.0;
            let mut free =
                bar.width() - 100.0 - more - tabs.iter().map(|(_, name, e)| measure(name, 14.0) + extra_width(e)).sum::<f32>();
            // The balance only where it doesn't squeeze the tabs.
            if let Some(b) = balance.filter(|b| free - extra_width(b) >= 22.0 * (tabs.len() + 1) as f32) {
                free -= extra_width(&b);
                tabs[3].2 = b;
            }
            let pad = (free / (tabs.len() + 1) as f32).clamp(8.0, 22.0);
            for (page, name, extra) in tabs {
                let on = self.page == page;
                let font = if on { bold(14.0) } else { regular(14.0) };
                let label = ui.painter().layout_no_wrap(name.to_owned(), font, c(th.text));
                // Room for the bold form, so tabs don't shift when chosen.
                let wide = ui.painter().layout_no_wrap(name.to_owned(), bold(14.0), c(th.text)).size().x;
                let extra = (!extra.is_empty()).then(|| ui.painter().layout_no_wrap(extra, bold(12.0), c(th.accent)));
                let more = extra.as_ref().map_or(0.0, |g| g.size().x + 5.0);
                let (rect, r) = ui.allocate_exact_size(vec2(wide + more + pad, bar.height()), Sense::click());
                let hot = r.hovered() || r.has_focus();
                let ink = c(if on || hot { th.text } else { th.muted });
                let y = rect.center().y - label.size().y / 2.0;
                let x = rect.left() + pad / 2.0;
                ui.painter().galley_with_override_text_color(pos2(x, y), label, ink);
                if let Some(g) = extra {
                    ui.painter().galley(pos2(x + wide + 5.0, y + 1.5), g, c(th.accent));
                }
                if on {
                    ui.painter().hline(x..=rect.right() - pad / 2.0, bar.bottom() - 1.5, Stroke::new(3.0, c(th.accent)));
                }
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, name));
                if r.clicked() {
                    self.page = page;
                }
            }
            self.more_menu(ui, pad);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add_space(12.0);
                let (rect, r) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
                kit::face(ui, &th, &mut self.images, &self.me.avatar, &self.me.name, rect.shrink(1.0), None);
                let (color, state) = match &self.conn {
                    Conn::Online => (kit::good(&th), t("Online", "Онлайн")),
                    Conn::Connecting => (c(th.muted), t("Connecting…", "Підключення…")),
                    Conn::Retrying(_) => (Color32::from_rgb(0xe0, 0x9a, 0x20), t("Reconnecting…", "Перепідключення…")),
                    Conn::SignedOut | Conn::BadKey | Conn::Blocked => (kit::bad(&th), t("Offline", "Офлайн")),
                };
                kit::dot(ui.painter(), rect.right_bottom() - Vec2::splat(6.0), 4.5, color, c(th.base));
                if r.on_hover_text(format!("{}\n{state}", self.me.name)).clicked() {
                    self.go(&format!("users/{}/", self.me.id));
                }
                let muted = self.muted();
                let (ic, tip) = if muted {
                    (
                        Icon::BellOff,
                        t("Notifications are off. Click to turn them on", "Сповіщення вимкнено. Натисніть, щоб увімкнути"),
                    )
                } else {
                    (Icon::Bell, t("Turn notifications off for an hour", "Вимкнути сповіщення на годину"))
                };
                if kit::icon_button(ui, &th, ic, tip).clicked() {
                    self.mute_until = if muted { None } else { Some(now_unix() + 3600) };
                    tell(&FromUi::Mute(self.mute_until));
                }
                if self.conn != Conn::Online && ui.available_width() > 120.0 {
                    ui.label(egui::RichText::new(state).size(13.0).color(c(th.muted)));
                }
            });
        });
    }

    /// What doesn't fit into the bar: the app's own pages and the site's menu.
    fn more_menu(&mut self, ui: &mut Ui, pad: f32) {
        let th = self.theme.clone();
        let here = [Page::Raise, Page::Themes, Page::Settings].contains(&self.page);
        let text = |ui: &Ui, strong: bool, ink| {
            let font = if strong { bold(14.0) } else { regular(14.0) };
            ui.painter().layout_no_wrap(t("More", "Ще").to_owned(), font, ink)
        };
        let height = ui.available_height();
        let wide = text(ui, true, c(th.text)).size().x + 14.0;
        let (rect, r) = ui.allocate_exact_size(vec2(wide + pad, height), Sense::click());
        let ink = c(if here || r.hovered() || r.has_focus() { th.text } else { th.muted });
        let g = text(ui, here, ink);
        let at = pos2(rect.left() + pad / 2.0, rect.center().y - g.size().y / 2.0);
        let tip = pos2(at.x + g.size().x + 9.0, rect.center().y + 1.5);
        let p = ui.painter();
        p.line(vec![tip + vec2(-3.5, -2.0), tip + vec2(0.0, 1.5), tip + vec2(3.5, -2.0)], Stroke::new(1.5, ink));
        p.galley(at, g, ink);
        if here {
            p.hline(at.x..=rect.right() - pad / 2.0, rect.bottom() - 1.5, Stroke::new(3.0, c(th.accent)));
        }
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("More", "Ще")));
        egui::Popup::menu(&r).show(|ui| {
            ui.set_min_width(210.0);
            for (page, name) in [
                (Page::Raise, t("Raise offers", "Підняття пропозицій")),
                (Page::Themes, t("Themes", "Теми")),
                (Page::Settings, t("App settings", "Налаштування застосунку")),
            ] {
                if ui.button(name).clicked() {
                    self.page = page;
                    ui.close();
                }
            }
            ui.separator();
            for (path, name) in [
                (format!("users/{}/", self.me.id), t("My profile", "Мій профіль")),
                ("account/settings".into(), t("Account settings", "Налаштування акаунту")),
                ("account/notices".into(), t("Notifications on FunPay", "Сповіщення FunPay")),
                ("chat/?node=flood".into(), t("Public chat", "Загальний чат")),
                ("trade/info".into(), t("Rules", "Правила")),
                ("promo/lootery".into(), t("Lottery", "Лутерея")),
            ] {
                if ui.button(name).clicked() {
                    self.go(&path);
                    ui.close();
                }
            }
            // Support has its own site and its own sign-in.
            if ui.button(t("Support (in the browser)", "Підтримка (у браузері)")).clicked() {
                platform::open_url("https://support.funpay.com/tickets/new");
                ui.close();
            }
        });
    }

    fn banner(&self, ui: &mut Ui) {
        let th = &self.theme;
        let text = match &self.conn {
            Conn::Retrying(why) => format!("{why}. {}", t("Trying again…", "Пробуємо ще раз…")),
            Conn::BadKey => t(
                "FunPay didn't accept the saved key. Sign in again in Settings.",
                "FunPay не прийняв збережений ключ. Увійдіть знову в налаштуваннях.",
            )
            .into(),
            Conn::Blocked => t("FunPay reports this account as blocked.", "FunPay повідомляє, що акаунт заблоковано.").into(),
            _ => return,
        };
        let (fill, ink) = match &self.conn {
            Conn::Retrying(_) => (c(th.raised), c(th.text)),
            _ => (kit::bad(th), c(th.panel)),
        };
        egui::Panel::top("banner")
            .frame(egui::Frame::NONE.fill(fill).inner_margin(egui::Margin::symmetric(20, 6)))
            .show_separator_line(false)
            .show(ui, |ui| ui.label(egui::RichText::new(text).font(bold(13.0)).color(ink)));
    }

    /// Offers a downloaded update while the window is open.
    fn update_strip(&mut self, ui: &mut Ui) {
        let Update::Ready(version) = &self.update else { return };
        let th = self.theme.clone();
        let text = format!("{} {version}", t("A new version is ready:", "Готова нова версія:"));
        egui::Panel::top("update")
            .frame(egui::Frame::NONE.fill(c(th.raised)).inner_margin(egui::Margin::symmetric(20, 5)))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    ui.label(egui::RichText::new(text).font(bold(13.0)).color(c(th.text)));
                    if kit::button(ui, &th, t("Update now", "Оновити зараз"), true).clicked() {
                        self.flush_cfg();
                        tell(&FromUi::InstallUpdate);
                    }
                    if self.cfg.auto_update {
                        kit::muted(ui, &th, t("Or it updates when you close the window.", "Або оновиться, коли закриєте вікно."));
                    }
                });
            });
    }

    fn note_window(&mut self, ctx: &egui::Context) {
        let Some((chat, mut text)) = self.note_edit.take() else { return };
        let th = self.theme.clone();
        let name = self.chats.iter().find(|c| c.id == chat).map(|c| c.name.clone()).unwrap_or_default();
        let mut save = false;
        let m = egui::Modal::new(egui::Id::unique("note-edit")).frame(kit::dialog(&th)).show(ctx, |ui| {
            ui.set_width(420.0);
            kit::heading(ui, &th, &format!("{} {name}", t("Note about", "Нотатка про")));
            kit::muted(ui, &th, t("Only you see it. It stays on this PC.", "Бачите лише ви. Зберігається на цьому ПК."));
            ui.add_space(4.0);
            let edit = egui::TextEdit::multiline(&mut text)
                .font(regular(14.0))
                .margin(vec2(10.0, 7.0))
                .desired_rows(4)
                .char_limit(600)
                .desired_width(f32::INFINITY);
            let r = ui.add(edit);
            kit::edit_menu(&r);
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if kit::button(ui, &th, t("Save", "Зберегти"), true).clicked() {
                    save = true;
                    ui.close();
                }
                if kit::button(ui, &th, t("Cancel", "Скасувати"), false).clicked() {
                    ui.close();
                }
            });
        });
        if save {
            let text = text.trim();
            if text.is_empty() {
                self.cfg.notes.remove(&chat);
            } else {
                self.cfg.notes.insert(chat, text.to_owned());
            }
        } else if !m.should_close() {
            self.note_edit = Some((chat, text));
        }
    }

    fn overlays(&mut self, ctx: &egui::Context) {
        let th = self.theme.clone();
        self.note_window(ctx);
        self.withdrawal(ctx);
        if let Some((text, until)) = self.note.clone() {
            let left = until - ctx.input(|i| i.time);
            if left <= 0.0 {
                self.note = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.05)));
                egui::Area::new(egui::Id::unique("note"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::CENTER_TOP, vec2(0.0, 46.0))
                    .interactable(false)
                    .show(ctx, |ui| {
                        egui::Frame::NONE
                            .fill(c(th.text))
                            .corner_radius(kit::round(&th))
                            .inner_margin(egui::Margin::symmetric(12, 7))
                            .show(ui, |ui| {
                                ui.set_max_width(460.0);
                                ui.label(egui::RichText::new(text).font(bold(14.0)).color(c(th.panel)));
                            });
                    });
            }
        }
        // FunPay's own pages open here; `go` puts back what leads elsewhere.
        if let Some(url) = self.link.take() {
            self.go(&url);
        }
        // Scam links are common in marketplace chats, so show where a link leads first.
        if let Some(url) = self.link.clone() {
            let m = egui::Modal::new(egui::Id::unique("link")).frame(kit::dialog(&th)).show(ctx, |ui| {
                ui.set_width(420.0);
                kit::heading(ui, &th, t("Open this link?", "Відкрити це посилання?"));
                ui.add_space(4.0);
                ui.add(egui::Label::new(egui::RichText::new(&url).color(c(th.accent))).wrap());
                if !kit::trusted_host(&url) {
                    kit::muted(
                        ui,
                        &th,
                        t(
                            "It leads away from FunPay. Never enter your FunPay key or password there.",
                            "Воно веде за межі FunPay. Ніколи не вводьте там ключ чи пароль від FunPay.",
                        ),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if kit::button(ui, &th, t("Open in browser", "Відкрити в браузері"), true).clicked() {
                        platform::open_url(&url);
                        ui.close();
                    }
                    if kit::button(ui, &th, t("Cancel", "Скасувати"), false).clicked() {
                        ui.close();
                    }
                });
            });
            if m.should_close() {
                self.link = None;
            }
        }
    }

    /// The painted background shared by the conversation and empty pages.
    fn wallpaper(&mut self, ui: &Ui, rect: Rect) {
        let th = self.theme.clone();
        kit::gradient(ui.painter(), rect, c(th.wall_top), c(th.wall_bottom));
        if !th.picture.is_empty()
            && let Some(tex) = self.images.get(ui.ctx(), &format!("file:{}", th.picture), 1600)
        {
            kit::paint_cover(ui.painter(), rect, &tex, Color32::WHITE);
            let dim = |v| c(v).gamma_multiply(th.picture_dim);
            kit::gradient(ui.painter(), rect, dim(th.wall_top), dim(th.wall_bottom));
        }
        if let Some((p, tex)) = &self.tile
            && *p != Pattern::None
        {
            kit::paint_pattern(ui.painter(), rect, tex, c(th.accent).gamma_multiply(th.pattern_strength * 0.22));
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        for (key, page) in [
            (Key::Num1, Page::Chats),
            (Key::Num2, Page::Sales),
            (Key::Num3, Page::Purchases),
            (Key::Num4, Page::Finances),
            (Key::Num5, Page::Reviews),
            (Key::Num6, Page::Offers),
            (Key::Num7, Page::Site),
            (Key::Num8, Page::Raise),
            (Key::Num9, Page::Themes),
            (Key::Num0, Page::Settings),
        ] {
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, key)) {
                self.page = page;
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::F)) {
            self.page = Page::Chats;
            ctx.memory_mut(|m| m.request_focus(egui::Id::unique("chat-search")));
        }
        if self.page != Page::Chats {
            self.photo = None;
        }
        if self.page == Page::Chats
            && self.link.is_none()
            && self.note_edit.is_none()
            && self.photo.is_none()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.open_chat(None);
        }
    }
}

#[cfg(windows)]
fn native_handle(cc: &eframe::CreationContext<'_>) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

#[cfg(not(windows))]
fn native_handle(_: &eframe::CreationContext<'_>) -> isize {
    0
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Ok(m) = self.from.try_recv() {
            self.receive(ctx, m);
        }
        self.images.update(ctx);
        self.offers_tick(ctx);
        while let Ok((what, path)) = self.picks.1.try_recv() {
            if let Some(path) = path {
                self.picked(ctx, what, path);
            }
        }
        let focused = ctx.input(|i| i.focused && i.viewport().minimized != Some(true));
        let minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        if minimized && !self.minimized {
            platform::trim_memory();
        }
        self.minimized = minimized;
        if focused != self.focused {
            self.focused = focused;
            tell(&FromUi::Focus(focused));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.sync_theme(&ctx);
        self.size = ctx.content_rect().size() * ctx.zoom_factor();
        self.shortcuts(&ctx);
        let th = self.theme.clone();

        // Nothing to show yet, or the key was wrong from the start.
        let stranger = self.me.id == 0 && self.chats.is_empty();
        if self.conn == Conn::SignedOut || (stranger && matches!(self.conn, Conn::BadKey | Conn::Blocked)) {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.login_page(ui));
            self.overlays(&ctx);
            return;
        }
        egui::Panel::top("bar")
            .exact_size(50.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(c(th.base)))
            .show(ui, |ui| self.top_bar(ui));
        self.banner(ui);
        self.update_strip(ui);
        let frame = egui::Frame::NONE.fill(c(th.panel));
        match self.page {
            Page::Chats => self.chats_page(ui),
            Page::Sales | Page::Purchases => {
                self.side = if self.page == Page::Sales { Side::Sales } else { Side::Purchases };
                egui::CentralPanel::default().frame(frame).show(ui, |ui| self.orders_page(ui));
            }
            Page::Finances => drop(egui::CentralPanel::default().frame(frame).show(ui, |ui| self.finances_page(ui))),
            Page::Reviews => drop(egui::CentralPanel::default().frame(frame).show(ui, |ui| self.reviews_page(ui))),
            Page::Offers => drop(egui::CentralPanel::default().frame(frame).show(ui, |ui| self.offers_page(ui))),
            Page::Site => drop(egui::CentralPanel::default().frame(frame).show(ui, |ui| self.site_page(ui))),
            Page::Order => drop(egui::CentralPanel::default().frame(frame).show(ui, |ui| self.order_page(ui))),
            Page::Raise => drop(egui::CentralPanel::default().frame(frame).show(ui, |ui| self.raise_page(ui))),
            Page::Themes => drop(egui::CentralPanel::default().frame(frame).show(ui, |ui| self.themes_page(ui))),
            Page::Settings => drop(egui::CentralPanel::default().frame(frame).show(ui, |ui| self.settings_page(ui))),
        }
        self.overlays(&ctx);

        // Save settings shortly after the last change, not on every slider step.
        if self.cfg != self.cfg_saved {
            let now = ctx.input(|i| i.time);
            if self.cfg_touched == 0.0 || ctx.input(|i| i.pointer.any_down()) {
                self.cfg_touched = now;
            }
            if now - self.cfg_touched > 0.35 {
                self.flush_cfg();
                self.cfg_touched = 0.0;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        if self.size.x > 100.0 {
            self.cfg.window = [self.size.x.round(), self.size.y.round()];
        }
        self.flush_cfg();
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        c(self.theme.panel).to_normalized_gamma_f32()
    }
}

/// Page body with a comfortable reading width and its own scrolling.
fn scroll_page(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: 24, right: 24, top: 18, bottom: 26 }).show(ui, |ui| {
            ui.set_width(ui.available_width().min(760.0));
            add(ui);
        });
    });
}

fn empty(ui: &mut Ui, th: &Theme, title: &str, text: &str) {
    egui::Frame::NONE.inner_margin(20).show(ui, |ui| {
        ui.label(egui::RichText::new(title).font(bold(16.0)).color(c(th.text)));
        ui.label(egui::RichText::new(text).font(regular(14.0)).color(c(th.muted)));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: i64, author: i64, text: &str) -> Msg {
        Msg { id, author, text: text.into(), ..Msg::default() }
    }

    #[test]
    fn sent_messages_replace_their_placeholders() {
        let mut th = Thread::default();
        th.merge(7, vec![msg(10, 42, "hi")], true);
        th.msgs.push(Msg { delivery: Delivery::Sending, ..msg(-1, 7, "yo") });
        th.msgs.push(Msg { delivery: Delivery::Failed, ..msg(-2, 7, "lost") });
        th.merge(7, vec![msg(12, 7, "yo"), msg(11, 42, "?")], false);
        assert_eq!(th.msgs.iter().map(|m| m.id).collect::<Vec<_>>(), [10, 11, 12, -2]);
        // The same batch again changes nothing.
        th.merge(7, vec![msg(12, 7, "yo")], false);
        assert_eq!(th.msgs.len(), 4);
        // Older pages go on top; a reset keeps what could not be sent.
        th.merge(7, vec![msg(3, 42, "old")], false);
        assert_eq!(th.msgs[0].id, 3);
        th.merge(7, vec![msg(20, 42, "new")], true);
        assert_eq!(th.msgs.iter().map(|m| m.id).collect::<Vec<_>>(), [20, -2]);
    }
}
