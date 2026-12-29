//! The tray service: keeps the session alive, watches for messages, raises
//! offers, and answers the window process over a pipe.
use crate::api::{self, Client, Error};
use crate::config::{self, Config};
use crate::i18n::t;
use crate::model::*;
use crate::{offers, order, page, platform, site, update, withdraw};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const RESIGN_EVERY: Duration = Duration::from_secs(40 * 60);
const RAISE_EVERY: i64 = 4 * 3600;
const REVIEW_PAUSE: Duration = Duration::from_secs(if cfg!(any(debug_assertions, feature = "mock")) { 2 } else { 45 });
const KNOWN: &str = "known.json";
const REVIEWERS: &str = "reviewers.json";

/// A notification to show.
#[derive(Clone, Debug)]
pub struct Alert {
    pub chat: Option<i64>,
    pub title: String,
    pub body: String,
}

enum ChatJob {
    Open(i64),
    Older { chat: i64, before: i64 },
    Send { chat: i64, text: String, tmp: i64 },
    SendImage { chat: i64, path: String, tmp: i64 },
}

enum SlowJob {
    Orders {
        side: Side,
        more: bool,
    },
    Finances {
        kind: MoneyKind,
        more: bool,
    },
    Reviews {
        stars: u8,
        more: bool,
    },
    /// Read the latest sales once, to know who bought before.
    Buyers,
    Lots {
        force: bool,
    },
    RaiseNow,
    /// Settings changed; look at the clock again.
    Tick,
}

/// What the window asks of the site itself.
enum SiteJob {
    Page { ticket: u32, path: String },
    Post { ticket: u32, action: String, fields: Vec<(String, String)> },
    Upload { ticket: u32, to: String, file: String },
    Order(String),
    Talk { node: String, name: String },
    Desk,
    Cash { ticket: u32, action: String, fields: Vec<(String, String)> },
    Sections,
    Listing(String),
}

/// A message the app writes by itself.
struct AutoJob {
    chat: i64,
    text: String,
    /// For messages that ask for a review.
    review: Option<ReviewCheck>,
}

/// Buyers who already left a review are not asked for one again.
struct ReviewCheck {
    buyer: i64,
    /// This order first, then the buyer's earlier ones.
    orders: Vec<String>,
    instead: String,
}

#[derive(Default)]
struct History {
    tag: String,
    last: i64,
}

#[derive(Default)]
struct State {
    conn: Conn,
    me: Option<Me>,
    chats: Vec<Chat>,
    /// Newest message id already known per chat.
    seen: HashMap<i64, i64>,
    primed: bool,
    chats_tag: String,
    orders_tag: String,
    viewing_tag: String,
    histories: HashMap<i64, History>,
    open: Option<i64>,
    focused: bool,
    mute_until: Option<i64>,
    /// Start the session anew at the next round.
    resign: bool,
    groups: Vec<RaiseGroup>,
    lots_at: i64,
    next_page: [Option<String>; 2],
    next_money: Option<String>,
    next_reviews: Option<String>,
    /// Orders reviewed since the list of reviews was last loaded.
    new_reviews: Vec<String>,
    sales_wanted: bool,
    /// Sales seen so far, only what the buyer summary needs.
    sales: HashMap<String, Order>,
    /// The first list of sales has been seen, so later differences are news.
    sales_primed: bool,
    /// Chats the app answered by itself, with the newest message at that time.
    /// They stay unread until the user opens them.
    unseen: HashMap<i64, i64>,
    /// Unread chats that still get a reminder, and since when they wait.
    waiting: HashMap<i64, i64>,
}

struct Ui {
    tx: Sender<ToUi>,
    pid: u32,
}

pub struct Core {
    api: Client,
    st: Mutex<State>,
    cfg: Mutex<Config>,
    ui: Mutex<Option<Ui>>,
    wake: Sender<()>,
    chat_jobs: Sender<ChatJob>,
    slow_jobs: Sender<SlowJob>,
    site_jobs: Sender<SiteJob>,
    auto_jobs: Sender<AutoJob>,
    update_jobs: Sender<()>,
    update: Mutex<Update>,
    /// A downloaded release: version and file.
    ready: Mutex<Option<(String, PathBuf)>>,
    /// Everyone who has ever written, so a greeting is sent only once.
    known: Mutex<HashSet<i64>>,
    /// Buyers known to have left a review, by user id.
    reviewers: Mutex<HashSet<i64>>,
}

type Res = Result<(), Error>;

impl Core {
    pub fn start() -> Arc<Self> {
        let (wake, wake_rx) = channel();
        let (chat_jobs, chat_rx) = channel();
        let (slow_jobs, slow_rx) = channel();
        let (site_jobs, site_rx) = channel();
        let (auto_jobs, auto_rx) = channel();
        let (update_jobs, update_rx) = channel();
        let ids = |file| config::read(file).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let core = Arc::new(Core {
            api: Client::new(),
            st: Mutex::default(),
            cfg: Mutex::new(Config::load()),
            ui: Mutex::default(),
            wake,
            chat_jobs,
            slow_jobs,
            site_jobs,
            auto_jobs,
            update_jobs,
            update: Mutex::default(),
            ready: Mutex::default(),
            known: Mutex::new(ids(KNOWN)),
            reviewers: Mutex::new(ids(REVIEWERS)),
        });
        core.cfg().apply_lang();
        let has_key = config::load_key().is_some_and(|k| {
            core.api.set_key(&k);
            true
        });
        if has_key {
            core.st().conn = Conn::Connecting;
        }
        let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| {
            std::thread::Builder::new().name(name.into()).spawn(f).expect("cannot start a thread");
        };
        let c = core.clone();
        spawn("poll", Box::new(move || c.poll_loop(&wake_rx)));
        let c = core.clone();
        spawn("chat", Box::new(move || c.chat_loop(&chat_rx)));
        let c = core.clone();
        spawn("slow", Box::new(move || c.slow_loop(&slow_rx)));
        let c = core.clone();
        spawn("site", Box::new(move || c.site_loop(&site_rx)));
        let c = core.clone();
        spawn("auto", Box::new(move || c.auto_loop(&auto_rx)));
        if update::enabled() {
            let c = core.clone();
            spawn("update", Box::new(move || c.update_loop(&update_rx)));
        }
        core
    }

    fn st(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn cfg(&self) -> MutexGuard<'_, Config> {
        self.cfg.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn wake(&self) {
        let _ = self.wake.send(());
    }

    pub fn unread(&self) -> u32 {
        self.st().chats.iter().filter(|c| c.unread).count() as u32
    }

    pub fn online(&self) -> bool {
        self.st().conn == Conn::Online
    }

    pub fn muted(&self) -> bool {
        self.st().mute_until.is_some_and(|m| m > now_unix())
    }

    /// One line for the tray tooltip.
    pub fn summary(&self) -> String {
        let st = self.st();
        let state = match &st.conn {
            Conn::SignedOut => t("not signed in", "вхід не виконано").to_owned(),
            Conn::Connecting => t("connecting…", "підключення…").to_owned(),
            Conn::Online => match st.chats.iter().filter(|c| c.unread).count() {
                0 => t("online", "онлайн").to_owned(),
                n => format!("{}: {n}", t("unread chats", "непрочитані чати")),
            },
            Conn::Retrying(why) => why.clone(),
            Conn::BadKey => t("sign in again", "увійдіть знову").to_owned(),
            Conn::Blocked => t("account blocked", "акаунт заблоковано").to_owned(),
        };
        format!("FunPay Tray: {state}")
    }

    pub fn auto_raise(&self) -> bool {
        self.cfg().auto_raise
    }

    pub fn hotkey(&self) -> bool {
        self.cfg().hotkey
    }

    pub fn stay_online(&self) -> bool {
        self.cfg().stay_online
    }

    /// Starting with Windows is on by default, but only switched on once: after
    /// that it is the user's choice.
    pub fn set_up_autostart(&self) {
        if !self.cfg().online_set_up {
            self.change_cfg(|c| {
                c.online_set_up = true;
                c.stay_online = true;
            });
        }
    }

    pub fn change_cfg(&self, f: impl FnOnce(&mut Config)) {
        let mut new = self.cfg().clone();
        f(&mut new);
        self.set_cfg(new);
        let cfg = self.cfg().clone();
        self.send(ToUi::Cfg(Box::new(cfg)));
    }

    fn set_cfg(&self, new: Config) {
        let old = std::mem::replace(&mut *self.cfg(), new.clone());
        if old == new {
            return;
        }
        new.save();
        if old.lang != new.lang {
            new.apply_lang();
        }
        if new.translate_site && (old.lang != new.lang || !old.translate_site) {
            self.st().resign = true;
            self.wake();
        }
        if old.stay_online != new.stay_online {
            platform::set_autostart(new.stay_online);
        }
        if !old.auto_update && new.auto_update {
            let _ = self.update_jobs.send(());
        }
        if old.auto_raise != new.auto_raise || old.raise_skip != new.raise_skip {
            let _ = self.slow_jobs.send(SlowJob::Tick);
        }
        platform::refresh_tray();
    }

    pub fn set_mute(&self, until: Option<i64>) {
        self.st().mute_until = until;
        self.send(ToUi::Mute(until));
        platform::refresh_tray();
    }

    /// Whether the user is looking at the window right now. Windows is asked
    /// directly, because a minimized window may not report losing focus.
    fn looking(&self) -> bool {
        let Some(pid) = self.ui.lock().unwrap().as_ref().map(|u| u.pid) else { return false };
        platform::is_foreground(pid).unwrap_or_else(|| self.st().focused)
    }

    fn send(&self, m: ToUi) {
        if let Some(ui) = self.ui.lock().unwrap().as_ref() {
            let _ = ui.tx.send(m);
        }
    }

    // ---- polling ----

    fn poll_loop(self: &Arc<Self>, wake: &Receiver<()>) {
        let mut signed_in: Option<Instant> = None;
        let mut fails = 0u32;
        let mut warned = false;
        loop {
            if self.st().conn == Conn::SignedOut {
                signed_in = None;
                (fails, warned) = (0, false);
                if wake.recv().is_err() {
                    return;
                }
                continue;
            }
            // Pokes that arrived while we were busy are covered by this round.
            while wake.try_recv().is_ok() {}
            let result = (|| {
                let again = std::mem::take(&mut self.st().resign);
                if again || signed_in.is_none_or(|at| at.elapsed() > RESIGN_EVERY) {
                    self.sign_in()?;
                    signed_in = Some(Instant::now());
                }
                self.poll()
            })();
            self.remind();
            if self.st().conn == Conn::SignedOut {
                continue;
            }
            fails = if result.is_ok() { 0 } else { fails + 1 };
            // `patient` pauses must not be cut short by the user clicking around.
            let (wait, patient) = match result {
                Ok(()) => {
                    warned = false;
                    self.set_conn(Conn::Online);
                    (Duration::from_secs_f32(self.cfg().poll_secs()), false)
                }
                Err(Error::Auth) if signed_in.take().is_some() => (Duration::from_millis(300), true),
                Err(e @ (Error::Auth | Error::Blocked)) => {
                    self.set_conn(if matches!(e, Error::Auth) { Conn::BadKey } else { Conn::Blocked });
                    if !std::mem::replace(&mut warned, true) {
                        self.notify(&Alert {
                            chat: None,
                            title: t("You're offline on FunPay", "Ви офлайн на FunPay").into(),
                            body: e.to_string(),
                        });
                    }
                    (Duration::from_secs(5 * 60), false)
                }
                Err(Error::Slow(after)) => {
                    let secs = after.unwrap_or(0).max(5 << fails.min(6)).min(300);
                    self.set_conn(Conn::Retrying(Error::Slow(None).to_string()));
                    (Duration::from_secs(secs), true)
                }
                Err(e) => {
                    // One lost request is not worth alarming anyone.
                    if fails > 1 {
                        self.set_conn(Conn::Retrying(e.to_string()));
                    }
                    (Duration::from_secs((1 << fails.min(5)).min(30)), false)
                }
            };
            if patient {
                std::thread::sleep(wait);
            } else if wake.recv_timeout(wait) == Err(RecvTimeoutError::Disconnected) {
                return;
            }
        }
    }

    fn set_conn(&self, conn: Conn) {
        {
            let mut st = self.st();
            if st.conn == conn || st.conn == Conn::SignedOut {
                return;
            }
            st.conn = conn.clone();
        }
        self.send(ToUi::Conn(conn));
        platform::refresh_tray();
    }

    fn sign_in(&self) -> Res {
        let mut me = self.api.account()?;
        {
            let mut st = self.st();
            if st.conn == Conn::SignedOut {
                return Ok(());
            }
            if me.avatar.is_empty() {
                me.avatar = st.me.as_ref().map(|m| m.avatar.clone()).unwrap_or_default();
            }
            st.me = Some(me.clone());
        }
        self.send(ToUi::Me(me));
        if self.cfg().translate_site {
            // Worth a try, but not worth going offline over.
            let _ = self.api.set_language(if crate::i18n::is_ukrainian() { "uk" } else { "en" });
        }
        self.set_up_autostart();
        if self.st().sales.is_empty() {
            let _ = self.slow_jobs.send(SlowJob::Buyers);
        }
        let _ = self.slow_jobs.send(SlowJob::Tick);
        Ok(())
    }

    fn poll(&self) -> Res {
        let looking = self.looking();
        let (objects, open) = {
            let st = self.st();
            let me = st.me.as_ref().map_or(0, |m| m.id);
            let mut o = vec![
                json!({"type": "chat_bookmarks", "id": me, "tag": st.chats_tag, "data": false}),
                json!({"type": "orders_counters", "id": me, "tag": st.orders_tag, "data": false}),
            ];
            // Asking for a chat marks it as read, so only do it while the user is looking.
            let open = st.open.filter(|_| looking).and_then(|id| {
                let node = &st.chats.iter().find(|c| c.id == id)?.node;
                let h = st.histories.get(&id)?;
                o.push(api::chat_object(node, &h.tag, h.last));
                if let Some(peer) = peer_of(node, me) {
                    o.push(json!({"type": "c-p-u", "id": peer.to_string(), "tag": st.viewing_tag, "data": false}));
                }
                Some(id)
            });
            (o, open)
        };
        let answer = self.api.runner(&objects, None)?;
        for obj in answer["objects"].as_array().into_iter().flatten() {
            match obj["type"].as_str().unwrap_or_default() {
                "chat_bookmarks" => {
                    if !obj["data"].is_object() {
                        return Err(Error::Auth);
                    }
                    self.on_chats(obj, open);
                }
                "orders_counters" => {
                    let tag = obj["tag"].as_str().unwrap_or_default().to_owned();
                    let mut st = self.st();
                    let changed = !st.orders_tag.is_empty() && st.orders_tag != tag;
                    st.orders_tag = tag;
                    if changed {
                        let wanted = st.sales_wanted;
                        let job = if wanted { SlowJob::Orders { side: Side::Sales, more: false } } else { SlowJob::Buyers };
                        let _ = self.slow_jobs.send(job);
                    }
                }
                "chat_node" => self.on_node(obj, false),
                "c-p-u" => {
                    if let Some(chat) = open {
                        self.st().viewing_tag = obj["tag"].as_str().unwrap_or_default().to_owned();
                        let (text, link) = api::parse_viewing(obj);
                        self.send(ToUi::Viewing { chat, text, link });
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn on_chats(&self, obj: &Value, open: Option<i64>) {
        let fresh = api::parse_chats(obj["data"]["html"].as_str().unwrap_or_default());
        let (alerts, chats, moved) = {
            let mut st = self.st();
            st.chats_tag = obj["tag"].as_str().unwrap_or_default().to_owned();
            // A conversation started here now has FunPay's own number.
            let started =
                st.open.filter(|&id| id < 0).and_then(|id| st.chats.iter().find(|c| c.id == id)).map(|c| c.node.clone());
            let moved = started.and_then(|node| fresh.iter().find(|c| c.node == node)).map(|c| c.id);
            let alerts = merge_chats(&mut st, fresh, open);
            (alerts, st.chats.clone(), moved)
        };
        self.greet(&chats, &alerts);
        for c in &alerts {
            self.note_review(&c.node, &c.last);
        }
        // FunPay's own messages name an order; see what happened to it.
        if alerts.iter().any(|c| c.last.contains('#')) {
            let _ = self.slow_jobs.send(SlowJob::Buyers);
        }
        self.send(ToUi::Chats(chats));
        if moved.is_some() {
            self.send(ToUi::Show(moved));
        }
        platform::refresh_tray();
        // Not in the app: say it with a Windows notification and a sound.
        if !alerts.is_empty() && !self.looking() {
            self.announce(&alerts);
        }
    }

    fn announce(&self, new: &[Chat]) {
        let (notify, text, muted) = {
            let c = self.cfg();
            (c.notify, c.notify_text, c.muted.clone())
        };
        let new: Vec<&Chat> = new.iter().filter(|c| !muted.contains(&c.id)).collect();
        if new.is_empty() || self.muted() {
            return;
        }
        let new_order = new.iter().any(|c| api::is_paid_order(&c.last));
        if notify {
            if new.len() > 3 {
                self.notify(&Alert {
                    chat: None,
                    title: format!("{}: {}", t("Chats with new messages", "Чати з новими повідомленнями"), new.len()),
                    body: new.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", "),
                });
            } else {
                for c in new {
                    let title = if api::is_paid_order(&c.last) {
                        format!("{}: {}", t("New order", "Нове замовлення"), c.name)
                    } else {
                        c.name.clone()
                    };
                    let body = if text { c.last.clone() } else { t("New message", "Нове повідомлення").into() };
                    self.notify(&Alert { chat: Some(c.id), title, body });
                }
            }
        }
        self.play(new_order);
    }

    fn notify(&self, a: &Alert) {
        platform::notify(a);
    }

    /// For news; respects the quiet hours.
    fn play(&self, order: bool) {
        if !self.cfg().quiet_at(platform::local_hour()) {
            self.play_sound(order);
        }
    }

    fn play_sound(&self, order: bool) {
        let (name, volume) = {
            let c = self.cfg();
            let own = order && !c.order_sound.is_empty();
            (if own { c.order_sound.clone() } else { c.sound.clone() }, c.volume)
        };
        platform::play_sound(&name, volume);
    }

    /// Says once more that somebody is still waiting for an answer.
    fn remind(&self) {
        let (after, quiet, muted) = {
            let c = self.cfg();
            (i64::from(c.remind_min) * 60, c.quiet_at(platform::local_hour()), c.muted.clone())
        };
        if after == 0 || quiet || self.muted() || self.st().waiting.is_empty() || self.looking() {
            return;
        }
        let late: Vec<Chat> = {
            let mut st = self.st();
            let late: Vec<i64> =
                st.waiting.iter().filter(|(_, since)| now_unix() - **since >= after).map(|(id, _)| *id).collect();
            st.waiting.retain(|id, _| !late.contains(id));
            st.chats.iter().filter(|c| c.unread && late.contains(&c.id) && !muted.contains(&c.id)).cloned().collect()
        };
        for c in &late {
            let title = format!("{}: {}", t("Still waiting for an answer", "Досі чекає на відповідь"), c.name);
            self.notify(&Alert { chat: Some(c.id), title, body: c.last.clone() });
        }
        if !late.is_empty() {
            self.play_sound(false);
        }
    }

    // ---- messages the app writes by itself ----

    /// Greets people who write for the first time. Whoever is already in the
    /// list when the app first sees it counts as known.
    fn greet(&self, all: &[Chat], news: &[Chat]) {
        let strangers: Vec<&Chat> = {
            let mut known = self.known.lock().unwrap();
            let strangers = news.iter().filter(|c| !known.contains(&c.id)).collect();
            let before = known.len();
            known.extend(all.iter().map(|c| c.id));
            if known.len() != before {
                config::write(KNOWN, &serde_json::to_vec(&*known).unwrap_or_default());
            }
            strangers
        };
        let greet = self.cfg().greet.clone();
        let me = self.st().me.as_ref().map_or(0, |m| m.id);
        for c in strangers {
            // Not to FunPay's own chats, and an order gets its own message.
            if greet.on && peer_of(&c.node, me).is_some() && !api::is_paid_order(&c.last) {
                self.write_by_itself(c.id, &greet.text, &c.name, None, None);
            }
        }
    }

    /// Learns about reviews from FunPay's notices in the chats.
    fn note_review(&self, node: &str, text: &str) {
        let Some((left, order)) = api::review_notice(text) else { return };
        let (buyer, new) = {
            let mut st = self.st();
            st.new_reviews.retain(|o| *o != order);
            if left {
                st.new_reviews.push(order);
            }
            (peer_of(node, st.me.as_ref().map_or(0, |m| m.id)), st.new_reviews.clone())
        };
        self.send(ToUi::NewReviews(new));
        if let Some(buyer) = buyer {
            self.set_reviewers(&[buyer], left);
        }
    }

    fn set_reviewers(&self, buyers: &[i64], left: bool) {
        let mut all = self.reviewers.lock().unwrap();
        let before = all.len();
        for b in buyers {
            if left {
                all.insert(*b)
            } else {
                all.remove(b)
            };
        }
        if all.len() != before {
            config::write(REVIEWERS, &serde_json::to_vec(&*all).unwrap_or_default());
        }
    }

    /// If it cannot be found out, the buyer counts as having left a review:
    /// asking twice is worse than not asking.
    fn has_reviewed(&self, check: &ReviewCheck) -> bool {
        if self.reviewers.lock().unwrap().contains(&check.buyer) {
            return true;
        }
        match self.api.any_reviewed(&check.orders) {
            Ok(false) => false,
            Ok(true) => {
                self.set_reviewers(&[check.buyer], true);
                true
            }
            Err(_) => true,
        }
    }

    fn write_by_itself(&self, chat: i64, text: &str, name: &str, order: Option<&Order>, review: Option<ReviewCheck>) {
        let me = self.st().me.as_ref().map(|m| m.name.clone()).unwrap_or_default();
        let id = order.map(|o| format!("#{}", o.id)).unwrap_or_default();
        let item = order.map(|o| o.title.as_str()).unwrap_or_default();
        let words = [("{name}", name), ("{me}", me.as_str()), ("{order}", id.as_str()), ("{item}", item)];
        let ready = |text: &str| fill(text, &words).trim().to_owned();
        let review = review.map(|r| ReviewCheck { instead: ready(&r.instead), ..r });
        let _ = self.auto_jobs.send(AutoJob { chat, text: ready(text), review });
    }

    fn auto_loop(&self, jobs: &Receiver<AutoJob>) {
        while let Ok(AutoJob { chat, text, review }) = jobs.recv() {
            let text = match review {
                Some(check) => {
                    // Some buyers write their review right after confirming.
                    std::thread::sleep(REVIEW_PAUSE);
                    if self.has_reviewed(&check) { check.instead } else { text }
                }
                None => text,
            };
            if text.is_empty() {
                continue;
            }
            let send = || {
                let node = self.node_of(chat).ok_or_else(|| Error::Odd("chat".into()))?;
                self.api.send_unseen(&node, &text)
            };
            let mut r = send();
            // FunPay limits how often one may write. After a lost connection the
            // message may have arrived, so only a refusal is tried again.
            if matches!(r, Err(Error::Refused(_) | Error::Slow(_))) {
                std::thread::sleep(Duration::from_secs(30));
                r = send();
            }
            match r {
                Ok(()) => {
                    let chats = {
                        let mut st = self.st();
                        // What was unread stays unread; FunPay may count the answer as read.
                        if st.chats.iter().any(|c| c.id == chat && c.unread) || st.waiting.contains_key(&chat) {
                            st.unseen.insert(chat, 0);
                            if let Some(c) = st.chats.iter_mut().find(|c| c.id == chat) {
                                c.unread = true;
                            }
                        }
                        st.chats.clone()
                    };
                    self.send(ToUi::Chats(chats));
                    platform::refresh_tray();
                }
                Err(e) => self.notify(&Alert {
                    chat: Some(chat),
                    title: t("Automatic message not sent", "Автоматичне повідомлення не надіслано").into(),
                    body: e.to_string(),
                }),
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    }

    /// Reacts to orders that were just paid or confirmed.
    fn on_orders(&self, paid: &[Order], done: &[Order]) {
        let (on_paid, on_done) = {
            let c = self.cfg();
            (c.on_paid.clone(), c.on_done.clone())
        };
        for (orders, auto, asks) in [(paid, on_paid, false), (done, on_done, true)] {
            for o in orders.iter().filter(|_| auto.on) {
                let (chat, orders) = {
                    let st = self.st();
                    let me = st.me.as_ref().map_or(0, |m| m.id);
                    let chat = st.chats.iter().find(|c| peer_of(&c.node, me) == Some(o.who_id)).map(|c| (c.id, c.name.clone()));
                    let earlier =
                        st.sales.iter().filter(|(id, s)| s.who_id == o.who_id && **id != o.id).map(|(id, _)| id.clone());
                    (chat, std::iter::once(o.id.clone()).chain(earlier).take(100).collect())
                };
                if let Some((chat, name)) = chat {
                    let check =
                        asks.then(|| ReviewCheck { buyer: o.who_id, orders, instead: self.cfg().on_done_reviewed.clone() });
                    self.write_by_itself(chat, &auto.text, &name, Some(o), check);
                }
            }
        }
    }

    fn on_node(&self, obj: &Value, reset: bool) {
        let Some((node, id, tag, msgs)) = api::parse_chat_node(obj) else { return };
        let id = {
            let mut st = self.st();
            let id = st.chats.iter().find(|c| c.node == node || c.id == id).map_or(id, |c| c.id);
            let last = msgs.iter().map(|m| m.id).max().unwrap_or(0);
            let h = st.histories.entry(id).or_default();
            h.tag = tag;
            h.last = h.last.max(last);
            st.unseen.remove(&id);
            st.waiting.remove(&id);
            if let Some(c) = st.chats.iter_mut().find(|c| c.id == id) {
                c.unread = false;
            }
            id
        };
        // In the chat on screen, news arrive here instead of in the list.
        for m in msgs.iter().filter(|m| !reset && m.author == 0) {
            self.note_review(&node, &m.text);
        }
        if reset || !msgs.is_empty() {
            let more = msgs.len() >= 25;
            self.send(ToUi::History { chat: id, msgs, reset, more });
        }
    }

    // ---- chat actions ----

    fn chat_loop(&self, jobs: &Receiver<ChatJob>) {
        while let Ok(job) = jobs.recv() {
            match job {
                ChatJob::Open(chat) => {
                    if let Err(e) = self.open_chat(chat) {
                        self.send(ToUi::HistoryFailed { chat, why: e.to_string() });
                    }
                }
                ChatJob::Older { chat, before } => {
                    let Some(node) = self.node_of(chat) else { continue };
                    match self.api.older(&node, before) {
                        Ok(msgs) => {
                            let more = msgs.iter().any(|m| m.id < before);
                            self.send(ToUi::History { chat, msgs, reset: false, more });
                        }
                        Err(e) => self.send(ToUi::HistoryFailed { chat, why: e.to_string() }),
                    }
                }
                ChatJob::Send { chat, text, tmp } => {
                    let r = self.send_message(chat, &text, None);
                    self.sent(chat, tmp, r);
                }
                ChatJob::SendImage { chat, path, tmp } => {
                    let r = read_image(&path)
                        .and_then(|(bytes, mime)| self.api.upload_image("file/addChatImage", &bytes, mime))
                        .and_then(|id| self.send_message(chat, "", Some(id)));
                    self.sent(chat, tmp, r);
                }
            }
        }
    }

    fn node_of(&self, chat: i64) -> Option<String> {
        let st = self.st();
        let c = st.chats.iter().find(|c| c.id == chat)?;
        Some(if c.node.is_empty() { c.id.to_string() } else { c.node.clone() })
    }

    fn open_chat(&self, chat: i64) -> Res {
        let node = self.node_of(chat).ok_or_else(|| Error::Odd("chat".into()))?;
        let v = self.api.runner(&[api::chat_object(&node, "", 0)], None)?;
        let found = v["objects"].as_array().and_then(|o| o.iter().find(|o| o["type"] == "chat_node" && o["data"].is_object()));
        match found {
            Some(obj) => self.on_node(obj, true),
            // Nobody has written in this conversation yet.
            None if chat < 0 => self.send(ToUi::History { chat, msgs: vec![], reset: true, more: false }),
            None => return Err(Error::Odd("chat".into())),
        }
        let chats = self.st().chats.clone();
        self.send(ToUi::Chats(chats));
        platform::refresh_tray();
        Ok(())
    }

    fn send_message(&self, chat: i64, text: &str, image: Option<i64>) -> Res {
        let node = self.node_of(chat).ok_or_else(|| Error::Odd("chat".into()))?;
        let (tag, last) = self.st().histories.get(&chat).map(|h| (h.tag.clone(), h.last)).unwrap_or_default();
        let v = self.api.send(&node, &tag, last, text, image)?;
        for obj in v["objects"].as_array().into_iter().flatten().filter(|o| o["type"] == "chat_node") {
            self.on_node(obj, false);
        }
        self.wake();
        Ok(())
    }

    fn sent(&self, chat: i64, tmp: i64, r: Res) {
        let error = r.err().map(|e| e.to_string());
        if let Some(why) = &error {
            // A reply typed into a notification has no window to report to.
            if tmp == 0 {
                self.notify(&Alert {
                    chat: Some(chat),
                    title: t("Reply not sent", "Відповідь не надіслано").into(),
                    body: why.clone(),
                });
            }
        }
        self.send(ToUi::SendResult { chat, tmp, error });
    }

    pub fn reply(&self, chat: i64, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            let _ = self.chat_jobs.send(ChatJob::Send { chat, text: text.to_owned(), tmp: 0 });
        }
    }

    // ---- the rest of the site ----

    fn site_loop(&self, jobs: &Receiver<SiteJob>) {
        let why = |e: Error| e.to_string();
        while let Ok(job) = jobs.recv() {
            self.send(match job {
                SiteJob::Talk { node, name } => self.talk(&node, &name),
                SiteJob::Page { ticket, path } => {
                    ToUi::Page { ticket, answer: self.api.page(&path).map(|(html, at)| page::read(&html, &at)).map_err(why) }
                }
                SiteJob::Post { ticket, action, fields } => {
                    ToUi::Posted { ticket, answer: self.submit(&action, &fields).map_err(why) }
                }
                SiteJob::Upload { ticket, to, file } => {
                    let sent = read_image(&file).and_then(|(bytes, mime)| self.api.upload_image(&to, &bytes, mime));
                    let answer = sent.map(|file| site::Posted { file, ..Default::default() }).map_err(why);
                    ToUi::Posted { ticket, answer }
                }
                SiteJob::Order(id) => {
                    let html = self.api.page(&format!("orders/{}/", api::encode(&id)));
                    let odd = || Error::Odd("order".into());
                    let answer = html.and_then(|(html, _)| order::read(&html, &id).ok_or_else(odd)).map_err(why);
                    ToUi::Order { id, answer }
                }
                SiteJob::Desk => ToUi::Desk(self.api.page("account/balance").map(|(html, _)| withdraw::desk(&html)).map_err(why)),
                SiteJob::Cash { ticket, action, fields } => {
                    ToUi::Cash { ticket, answer: self.api.post(&action, &fields).map(|t| withdraw::answer(&t)).map_err(why) }
                }
                SiteJob::Sections => {
                    let me = self.st().me.as_ref().map_or(0, |m| m.id);
                    let answer = self.api.page(&format!("users/{me}/")).map(|(html, _)| offers::sections(&html));
                    ToUi::Sections(answer.map_err(why))
                }
                SiteJob::Listing(path) => {
                    let answer = self.api.page(&format!("{path}/trade")).map(|(html, _)| offers::listing(&html, &path));
                    ToUi::Listing { path, answer: answer.map_err(why) }
                }
            });
        }
    }

    /// Adds a conversation to the list if it is missing and shows it.
    fn talk(&self, node: &str, name: &str) -> ToUi {
        let known = self.st().chats.iter().find(|c| c.node == node).map(|c| c.id);
        let id = known.unwrap_or_else(|| {
            let answer = self.api.runner(&[api::chat_object(node, "", 0)], None).ok();
            let real = answer.and_then(|v| {
                let list = v["objects"].as_array()?;
                list.iter().find(|o| o["type"] == "chat_node").and_then(api::parse_chat_node).map(|n| n.1)
            });
            let mut st = self.st();
            // Nobody has written yet: a number of our own until FunPay gives one.
            let id = real.filter(|&id| id != 0).unwrap_or_else(|| st.chats.iter().map(|c| c.id).min().unwrap_or(0).min(0) - 1);
            st.chats.insert(0, Chat { id, node: node.to_owned(), name: name.to_owned(), ..Chat::default() });
            id
        });
        let chats = self.st().chats.clone();
        self.send(ToUi::Chats(chats));
        ToUi::Show(Some(id))
    }

    fn submit(&self, action: &str, fields: &[(String, String)]) -> Result<site::Posted, Error> {
        let answer = page::answer(&self.api.post(action, fields)?, action);
        if !answer.again {
            return Ok(answer);
        }
        let (text, at) = self.api.post_page(action, fields)?;
        Ok(match at == action {
            true => page::answer(&text, action),
            false => site::Posted { to: at, ..Default::default() },
        })
    }

    // ---- orders and raising ----

    fn slow_loop(&self, jobs: &Receiver<SlowJob>) {
        let mut wait = Duration::from_secs(3600);
        loop {
            match jobs.recv_timeout(wait) {
                Ok(SlowJob::Orders { side, more }) => self.load_orders(side, more),
                Ok(SlowJob::Finances { kind, more }) => self.load_finances(kind, more),
                Ok(SlowJob::Reviews { stars, more }) => self.load_reviews(stars, more),
                Ok(SlowJob::Buyers) => {
                    if let Ok((items, _)) = self.api.orders(Side::Sales, None) {
                        self.note_sales(&items, true);
                    }
                }
                Ok(SlowJob::Lots { force }) => {
                    self.send_groups(true, None);
                    let e = self.load_lots(force).err();
                    self.send_groups(false, e.map(|e| e.to_string()));
                }
                Ok(SlowJob::RaiseNow) => {
                    for g in &mut self.st().groups {
                        g.next_at = Some(0);
                    }
                    self.raise_due(true);
                }
                Ok(SlowJob::Tick) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            wait = self.raise_due(false);
        }
    }

    fn load_orders(&self, side: Side, more: bool) {
        let slot = side as usize;
        let page = if more { self.st().next_page[slot].clone() } else { None };
        if more && page.is_none() {
            return;
        }
        let msg = match self.api.orders(side, page.as_deref()) {
            Ok((items, next)) => {
                if side == Side::Sales {
                    self.note_sales(&items, !more);
                }
                let mut st = self.st();
                let has_more = next.is_some();
                // Refreshing the first page keeps the place in the older ones.
                if more || st.next_page[slot].is_none() {
                    st.next_page[slot] = next;
                }
                st.sales_wanted |= side == Side::Sales;
                ToUi::Orders { side, items, append: more, more: has_more, error: None }
            }
            Err(e) => ToUi::Orders { side, items: vec![], append: true, more, error: Some(e.to_string()) },
        };
        self.send(msg);
    }

    fn load_finances(&self, kind: MoneyKind, more: bool) {
        let (me, page) = {
            let st = self.st();
            (st.me.as_ref().map_or(0, |m| m.id), st.next_money.clone().filter(|_| more))
        };
        if more && page.is_none() {
            return;
        }
        let msg = match self.api.finances(kind, me, page.as_deref()) {
            Ok(f) => {
                let more_left = f.next.is_some();
                self.st().next_money = f.next;
                ToUi::Finances { kind, balances: f.balances, items: f.items, append: more, more: more_left, error: None }
            }
            Err(e) => ToUi::Finances { kind, balances: None, items: vec![], append: true, more, error: Some(e.to_string()) },
        };
        self.send(msg);
    }

    fn load_reviews(&self, stars: u8, more: bool) {
        let (me, page) = {
            let st = self.st();
            (st.me.as_ref().map_or(0, |m| m.id), st.next_reviews.clone().filter(|_| more))
        };
        if more && page.is_none() {
            return;
        }
        let msg = match self.api.reviews(me, stars, page.as_deref()) {
            Ok(r) => {
                let buyers: Vec<i64> = r.items.iter().map(|r| r.who_id).filter(|&id| id != 0).collect();
                self.set_reviewers(&buyers, true);
                let more_left = r.next.is_some();
                let mut st = self.st();
                st.next_reviews = r.next;
                if stars == 0 && !more {
                    st.new_reviews.clear();
                }
                ToUi::Reviews { stars, rating: r.rating, items: r.items, append: more, more: more_left, error: None }
            }
            Err(e) => ToUi::Reviews { stars, rating: None, items: vec![], append: true, more, error: Some(e.to_string()) },
        };
        self.send(msg);
    }

    /// Remembers sales. `newest` is the first page, where differences are news.
    fn note_sales(&self, items: &[Order], newest: bool) {
        let (paid, done);
        let buyers = {
            let mut st = self.st();
            (paid, done) = if newest && st.sales_primed { changes(&st.sales, items) } else { (vec![], vec![]) };
            st.sales_primed |= newest;
            for o in items.iter().filter(|o| o.who_id != 0) {
                let slim =
                    Order { who_id: o.who_id, price: o.price, currency: o.currency.clone(), state: o.state, ..Order::default() };
                st.sales.insert(o.id.clone(), slim);
            }
            buyers(&st.sales)
        };
        self.on_orders(&paid, &done);
        self.send(ToUi::Buyers(buyers));
    }

    fn send_groups(&self, busy: bool, error: Option<String>) {
        let groups = self.st().groups.clone();
        self.send(ToUi::Raise { groups, busy, error });
    }

    fn load_lots(&self, force: bool) -> Res {
        let (me, age) = {
            let st = self.st();
            (st.me.as_ref().map(|m| m.id), now_unix() - st.lots_at)
        };
        let Some(me) = me else { return Err(Error::Net(t("not signed in yet", "ще немає входу").into())) };
        if !force && age < 6 * 3600 {
            return Ok(());
        }
        let sections = self.api.my_sections(me)?;
        let ids: Vec<i64> = sections.iter().map(|s| s.0).collect();
        let games = if ids.is_empty() { HashMap::new() } else { self.api.games_of(&ids)? };
        let mut st = self.st();
        let old = std::mem::take(&mut st.groups);
        for id in ids {
            let Some((game_id, game, section)) = games.get(&id) else { continue };
            match st.groups.iter_mut().find(|g| g.game_id == *game_id) {
                Some(g) => g.nodes.push((id, section.clone())),
                None => {
                    let prev = old.iter().find(|g| g.game_id == *game_id);
                    st.groups.push(RaiseGroup {
                        game_id: *game_id,
                        game: game.clone(),
                        nodes: vec![(id, section.clone())],
                        next_at: prev.and_then(|p| p.next_at),
                        last: prev.map(|p| p.last.clone()).unwrap_or_default(),
                        ok: prev.is_some_and(|p| p.ok),
                    });
                }
            }
        }
        st.lots_at = now_unix();
        Ok(())
    }

    /// Raises every game whose time has come; returns how long to sleep.
    fn raise_due(&self, by_hand: bool) -> Duration {
        let idle = Duration::from_secs(3600);
        let (on, skip) = {
            let c = self.cfg();
            (c.auto_raise, c.raise_skip.clone())
        };
        if !(on || by_hand) || !matches!(self.st().conn, Conn::Online | Conn::Connecting) || self.st().me.is_none() {
            return idle;
        }
        if let Err(e) = self.load_lots(false) {
            self.send_groups(false, Some(e.to_string()));
            return Duration::from_secs(5 * 60);
        }
        let due: Vec<(i64, Vec<i64>)> = self
            .st()
            .groups
            .iter()
            .filter(|g| g.next_at.unwrap_or(0) <= now_unix())
            .map(|g| (g.game_id, g.nodes.iter().map(|n| n.0).filter(|n| !skip.contains(n)).collect::<Vec<_>>()))
            .filter(|(_, nodes)| !nodes.is_empty())
            .collect();
        for (i, (game, nodes)) in due.iter().enumerate() {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(1500));
            }
            let (next, last, ok) = match self.api.raise(*game, nodes) {
                Ok(r) => {
                    let wait = r.wait.filter(|w| *w > 0).unwrap_or(if r.raised { RAISE_EVERY } else { 2 * 3600 });
                    (wait + 20, r.message, r.raised)
                }
                Err(Error::Slow(after)) => (after.unwrap_or(0).max(300) as i64, Error::Slow(None).to_string(), false),
                Err(e) => (600, e.to_string(), false),
            };
            if let Some(g) = self.st().groups.iter_mut().find(|g| g.game_id == *game) {
                g.next_at = Some(now_unix() + next);
                g.last = if last.is_empty() && ok { t("Raised", "Піднято").into() } else { last };
                g.ok = ok;
            }
            self.send_groups(i + 1 < due.len(), None);
        }
        let next = self.st().groups.iter().filter_map(|g| g.next_at).min();
        next.map_or(idle, |n| Duration::from_secs((n - now_unix()).clamp(5, 3600) as u64))
    }

    // ---- updates ----

    fn update_loop(&self, asked: &Receiver<()>) {
        let mut wait = update::first_check();
        let mut started = false;
        loop {
            let by_hand = match asked.recv_timeout(wait) {
                Ok(()) => true,
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if !std::mem::replace(&mut started, true) {
                update::clean();
            }
            wait = update::every();
            if by_hand || self.cfg().auto_update {
                if !self.look_for_update(by_hand) {
                    wait = update::again();
                }
                self.install_update(false);
            }
        }
    }

    fn set_update(&self, u: Update) {
        *self.update.lock().unwrap() = u.clone();
        self.send(ToUi::Update(u));
    }

    /// `false` if GitHub could not be asked.
    fn look_for_update(&self, by_hand: bool) -> bool {
        if by_hand {
            self.set_update(Update::Checking);
        }
        let found = update::look().and_then(|r| {
            let Some(r) = r else { return Ok(None) };
            if self.ready.lock().unwrap().as_ref().is_none_or(|(v, _)| *v != r.version) {
                self.set_update(Update::Loading(r.version.clone()));
                let file = update::download(&r)?;
                *self.ready.lock().unwrap() = Some((r.version.clone(), file));
            }
            Ok(Some(r.version))
        });
        let answered = found.is_ok();
        self.set_update(match found {
            Ok(Some(version)) => Update::Ready(version),
            Ok(None) => Update::Latest,
            // Being offline for a while is normal; only say so when asked.
            Err(why) if by_hand => Update::Failed(why),
            Err(_) => Update::Idle,
        });
        answered
    }

    /// Starts the downloaded release, which closes this copy and takes its place.
    /// By itself only while the window is closed, so nobody is interrupted.
    fn install_update(&self, by_hand: bool) {
        let Some((version, file)) = self.ready.lock().unwrap().clone() else { return };
        let open = self.ui.lock().unwrap().is_some();
        if !by_hand && (open || !self.cfg().auto_update) {
            return;
        }
        if !update::may_try(&version) && !by_hand {
            return;
        }
        let mut cmd = Command::new(file);
        cmd.arg("--updated");
        if !open {
            cmd.arg("--tray");
        }
        if let Err(e) = cmd.spawn() {
            self.set_update(Update::Failed(e.to_string()));
        }
    }

    // ---- the window process ----

    /// Opens the window, or brings it forward if it is already there.
    pub fn show_window(self: &Arc<Self>, chat: Option<i64>) {
        let mut slot = self.ui.lock().unwrap();
        if let Some(ui) = slot.as_ref() {
            platform::allow_foreground(ui.pid);
            let _ = ui.tx.send(ToUi::Show(chat));
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let mut cmd = Command::new(exe);
        cmd.arg("--ui").stdin(Stdio::piped()).stdout(Stdio::piped());
        let Ok(mut child) = cmd.spawn() else { return };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else { return };
        platform::allow_foreground(child.id());
        let (tx, rx) = channel::<ToUi>();
        for m in self.greeting() {
            let _ = tx.send(m);
        }
        if chat.is_some() {
            let _ = tx.send(ToUi::Show(chat));
        }
        *slot = Some(Ui { tx, pid: child.id() });
        drop(slot);

        std::thread::spawn(move || {
            let mut w = std::io::BufWriter::new(stdin);
            while let Ok(m) = rx.recv() {
                let ok = serde_json::to_writer(&mut w, &m).is_ok() && w.write_all(b"\n").is_ok() && w.flush().is_ok();
                if !ok {
                    break;
                }
            }
        });
        let core = self.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Ok(m) = serde_json::from_str::<FromUi>(&line) {
                    core.on_ui(m);
                }
            }
            let _ = child.wait();
            *core.ui.lock().unwrap() = None;
            {
                let mut st = core.st();
                st.open = None;
                st.focused = false;
                st.sales_wanted = false;
                st.histories = HashMap::new();
                st.next_page = Default::default();
                st.next_money = None;
                st.next_reviews = None;
            }
            let hint = !core.cfg().tray_hint_shown && core.online();
            if hint {
                core.change_cfg(|c| c.tray_hint_shown = true);
                core.notify(&Alert {
                    chat: None,
                    title: t("Still running in the tray", "Працює в треї").into(),
                    body: t(
                        "You stay online and get notified. Right-click the tray icon to quit.",
                        "Ви онлайн і отримуєте сповіщення. Вихід: правий клік на іконці в треї.",
                    )
                    .into(),
                });
            }
            core.install_update(false);
            platform::trim_memory();
        });
    }

    pub fn close_window(&self) {
        self.send(ToUi::Quit);
    }

    fn greeting(&self) -> Vec<ToUi> {
        let cfg = self.cfg().clone();
        let st = self.st();
        let mut v = vec![ToUi::Cfg(Box::new(cfg)), ToUi::Conn(st.conn.clone()), ToUi::Mute(st.mute_until)];
        v.extend(st.me.clone().map(ToUi::Me));
        v.push(ToUi::Buyers(buyers(&st.sales)));
        v.push(ToUi::Chats(st.chats.clone()));
        v.push(ToUi::NewReviews(st.new_reviews.clone()));
        v.push(ToUi::Raise { groups: st.groups.clone(), busy: false, error: None });
        v.push(ToUi::Update(self.update.lock().unwrap().clone()));
        v
    }

    fn on_ui(&self, m: FromUi) {
        match m {
            FromUi::Ready => {}
            FromUi::Focus(on) => {
                self.st().focused = on;
                if on {
                    self.wake();
                }
            }
            FromUi::Open(chat) => {
                {
                    let mut st = self.st();
                    st.open = chat;
                    st.viewing_tag.clear();
                }
                if let Some(chat) = chat {
                    let _ = self.chat_jobs.send(ChatJob::Open(chat));
                }
            }
            FromUi::Older { chat, before } => drop(self.chat_jobs.send(ChatJob::Older { chat, before })),
            FromUi::Send { chat, text, tmp } => drop(self.chat_jobs.send(ChatJob::Send { chat, text, tmp })),
            FromUi::SendImage { chat, path, tmp } => drop(self.chat_jobs.send(ChatJob::SendImage { chat, path, tmp })),
            FromUi::Orders { side, more } => drop(self.slow_jobs.send(SlowJob::Orders { side, more })),
            FromUi::Finances { kind, more } => drop(self.slow_jobs.send(SlowJob::Finances { kind, more })),
            FromUi::Reviews { stars, more } => drop(self.slow_jobs.send(SlowJob::Reviews { stars, more })),
            FromUi::GetPage { ticket, path } => drop(self.site_jobs.send(SiteJob::Page { ticket, path })),
            FromUi::Post { ticket, action, fields } => drop(self.site_jobs.send(SiteJob::Post { ticket, action, fields })),
            FromUi::Upload { ticket, to, file } => drop(self.site_jobs.send(SiteJob::Upload { ticket, to, file })),
            FromUi::Order(id) => drop(self.site_jobs.send(SiteJob::Order(id))),
            FromUi::Talk { node, name } => drop(self.site_jobs.send(SiteJob::Talk { node, name })),
            FromUi::Desk => drop(self.site_jobs.send(SiteJob::Desk)),
            FromUi::Cash { ticket, action, fields } => drop(self.site_jobs.send(SiteJob::Cash { ticket, action, fields })),
            FromUi::Sections => drop(self.site_jobs.send(SiteJob::Sections)),
            FromUi::Listing(path) => drop(self.site_jobs.send(SiteJob::Listing(path))),
            FromUi::RefreshLots => drop(self.slow_jobs.send(SlowJob::Lots { force: true })),
            FromUi::RaiseNow => drop(self.slow_jobs.send(SlowJob::RaiseNow)),
            FromUi::SetCfg(c) => self.set_cfg(*c),
            FromUi::Mute(until) => self.set_mute(until),
            FromUi::TestAlert => {
                self.notify(&Alert {
                    chat: None,
                    title: t("Test notification", "Тестове сповіщення").into(),
                    body: t("New messages will look like this.", "Так виглядатимуть нові повідомлення.").into(),
                });
                self.play_sound(false);
            }
            FromUi::PlaySound => self.play_sound(false),
            FromUi::CheckUpdate => drop(self.update_jobs.send(())),
            FromUi::InstallUpdate => self.install_update(true),
            FromUi::Login(raw) => self.login(&raw),
            FromUi::Logout => {
                config::forget_key();
                self.api.set_key("");
                self.reset(Conn::SignedOut);
            }
        }
    }

    fn login(&self, raw: &str) {
        let key = clean_key(raw);
        self.api.set_key(&key);
        config::save_key(&key);
        self.reset(Conn::Connecting);
    }

    fn reset(&self, conn: Conn) {
        {
            let mut st = self.st();
            let focused = st.focused;
            *st = State { conn: conn.clone(), focused, ..State::default() };
        }
        self.send(ToUi::Conn(conn));
        self.send(ToUi::Chats(vec![]));
        platform::refresh_tray();
        self.wake();
    }
}

/// Accepts the bare value or a pasted `golden_key=...;` pair.
fn clean_key(raw: &str) -> String {
    let s = raw.trim().trim_matches('"');
    let s = s.split_once("golden_key=").map_or(s, |(_, v)| v);
    s.split([';', ' ', '\n', '\r', '\t']).next().unwrap_or_default().trim_matches('"').to_owned()
}

fn buyers(sales: &HashMap<String, Order>) -> Vec<(i64, Buyer)> {
    let mut by: HashMap<i64, Vec<&Order>> = HashMap::new();
    for o in sales.values().filter(|o| o.state != OrderState::Refunded) {
        by.entry(o.who_id).or_default().push(o);
    }
    by.into_iter()
        .map(|(id, list)| {
            let spent: Vec<_> = totals(list.iter().copied()).iter().map(|(cur, v)| format!("{}\u{a0}{cur}", money(*v))).collect();
            (id, Buyer { orders: list.len() as u32, spent: spent.join(", ") })
        })
        .collect()
}

/// Folds a fresh chat list into the state and returns chats with news.
fn merge_chats(st: &mut State, mut fresh: Vec<Chat>, open: Option<i64>) -> Vec<Chat> {
    let mut news = Vec::new();
    for c in &mut fresh {
        let before = st.seen.insert(c.id, c.last_id).unwrap_or(0);
        if open == Some(c.id) {
            c.unread = false;
        }
        if st.primed && c.unread && c.last_id > before {
            st.waiting.insert(c.id, now_unix());
            news.push(c.clone());
        }
        // Answered by the app but not yet seen by the user.
        match st.unseen.get_mut(&c.id) {
            Some(_) if open == Some(c.id) => drop(st.unseen.remove(&c.id)),
            Some(at) if c.unread || *at == 0 || *at == c.last_id => {
                *at = c.last_id;
                c.unread = true;
            }
            // The user answered somewhere else.
            Some(_) => drop(st.unseen.remove(&c.id)),
            None => {}
        }
        if !c.unread {
            st.waiting.remove(&c.id);
        }
    }
    st.primed = true;
    let old = std::mem::take(&mut st.chats);
    let same = |a: &Chat, b: &Chat| a.id == b.id || (!a.node.is_empty() && a.node == b.node);
    fresh.extend(old.into_iter().filter(|o| !fresh.iter().any(|f| same(f, o))).collect::<Vec<_>>());
    fresh.truncate(100);
    st.chats = fresh;
    news
}

/// Orders that appeared as paid, and orders that went from paid to closed.
fn changes(before: &HashMap<String, Order>, now: &[Order]) -> (Vec<Order>, Vec<Order>) {
    let was = |o: &Order| before.get(&o.id).map(|b| b.state);
    let paid = now.iter().filter(|o| o.state == OrderState::Paid && was(o).is_none());
    let done = now.iter().filter(|o| o.state == OrderState::Closed && was(o) == Some(OrderState::Paid));
    (paid.cloned().collect(), done.cloned().collect())
}

fn read_image(path: &str) -> Result<(Vec<u8>, &'static str), Error> {
    let bytes = std::fs::read(path).map_err(|e| Error::Refused(e.to_string()))?;
    if bytes.len() > 7 * 1024 * 1024 {
        return Err(Error::Refused(t("The image is larger than 7 MB", "Зображення більше за 7 МБ").into()));
    }
    let mime = match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xff, 0xd8, ..] => "image/jpeg",
        [b'G', b'I', b'F', ..] => "image/gif",
        _ => {
            return Err(Error::Refused(
                t("Only PNG, JPEG and GIF images can be sent", "Можна надіслати лише PNG, JPEG або GIF").into(),
            ));
        }
    };
    Ok((bytes, mime))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: i64, last_id: i64, unread: bool) -> Chat {
        Chat { id, last_id, unread, ..Chat::default() }
    }

    #[test]
    fn only_real_news_is_announced() {
        let mut st = State::default();
        // What was unread before the app started is not news.
        assert!(merge_chats(&mut st, vec![chat(1, 10, true), chat(2, 5, false)], None).is_empty());
        assert!(merge_chats(&mut st, vec![chat(1, 10, true)], None).is_empty());
        assert_eq!(st.chats.len(), 2);
        let n = merge_chats(&mut st, vec![chat(1, 11, true)], None);
        assert_eq!(n.iter().map(|c| c.id).collect::<Vec<_>>(), [1]);
        // My own reply moves the chat without making it unread.
        assert!(merge_chats(&mut st, vec![chat(1, 12, false)], None).is_empty());
        // The chat on screen is being read.
        assert!(merge_chats(&mut st, vec![chat(1, 13, true)], Some(1)).is_empty());
        assert!(!st.chats[0].unread);
        // A brand-new chat is news.
        assert_eq!(merge_chats(&mut st, vec![chat(9, 20, true)], None).len(), 1);
        assert_eq!(st.chats[0].id, 9);
    }

    #[test]
    fn chats_the_app_answered_stay_unread() {
        let mut st = State::default();
        merge_chats(&mut st, vec![chat(1, 10, true)], None);
        st.unseen.insert(1, 0);
        // The app's own answer is the newest message now; FunPay says "read".
        assert!(merge_chats(&mut st, vec![chat(1, 11, false)], None).is_empty());
        assert!(st.chats[0].unread);
        merge_chats(&mut st, vec![chat(1, 11, false)], None);
        assert!(st.chats[0].unread);
        // They write again, then the user answers from the phone.
        assert_eq!(merge_chats(&mut st, vec![chat(1, 12, true)], None).len(), 1);
        assert!(st.waiting.contains_key(&1));
        merge_chats(&mut st, vec![chat(1, 13, false)], None);
        assert!(!st.chats[0].unread && st.waiting.is_empty() && st.unseen.is_empty());
        // Opening the chat in the app also settles it.
        st.unseen.insert(1, 0);
        merge_chats(&mut st, vec![chat(1, 14, false)], Some(1));
        assert!(!st.chats[0].unread && st.unseen.is_empty());
    }

    #[test]
    fn order_changes() {
        let order = |id: &str, state| Order { id: id.into(), state, ..Order::default() };
        let before: HashMap<_, _> = [order("A", OrderState::Paid), order("B", OrderState::Paid), order("C", OrderState::Closed)]
            .map(|o| (o.id.clone(), o))
            .into();
        let now = [
            order("N", OrderState::Paid),
            order("A", OrderState::Closed),
            order("B", OrderState::Refunded),
            order("C", OrderState::Closed),
            order("D", OrderState::Closed),
        ];
        let (paid, done) = changes(&before, &now);
        assert_eq!(paid.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["N"]);
        assert_eq!(done.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["A"]);
    }

    #[test]
    fn pasted_keys() {
        assert_eq!(clean_key("  abc123 \n"), "abc123");
        assert_eq!(clean_key("golden_key=abc123; PHPSESSID=zz"), "abc123");
        assert_eq!(clean_key("\"abc\""), "abc");
    }
}
