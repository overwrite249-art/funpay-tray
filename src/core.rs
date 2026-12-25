//! The tray service: keeps the session alive, watches for messages, raises
//! offers, and answers the window process over a pipe.
use crate::api::{self, Client, Error};
use crate::config::{self, Config};
use crate::i18n::t;
use crate::model::*;
use crate::platform;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const RESIGN_EVERY: Duration = Duration::from_secs(40 * 60);
const RAISE_EVERY: i64 = 4 * 3600;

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
    /// Read the latest sales once, to know who bought before.
    Buyers,
    Lots {
        force: bool,
    },
    RaiseNow,
    /// Settings changed; look at the clock again.
    Tick,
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
    sales_wanted: bool,
    /// Sales seen so far, only what the buyer summary needs.
    sales: HashMap<String, Order>,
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
}

type Res = Result<(), Error>;

impl Core {
    pub fn start() -> Arc<Self> {
        let (wake, wake_rx) = channel();
        let (chat_jobs, chat_rx) = channel();
        let (slow_jobs, slow_rx) = channel();
        let core = Arc::new(Core {
            api: Client::new(),
            st: Mutex::default(),
            cfg: Mutex::new(Config::load()),
            ui: Mutex::default(),
            wake,
            chat_jobs,
            slow_jobs,
        });
        core.cfg().apply_lang();
        let has_key = config::load_key().is_some_and(|k| {
            core.api.set_key(&k);
            true
        });
        if has_key {
            core.st().conn = Conn::Connecting;
        }
        // Small stacks: these threads mostly wait.
        let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| {
            std::thread::Builder::new().name(name.into()).spawn(f).expect("cannot start a thread");
        };
        let c = core.clone();
        spawn("poll", Box::new(move || c.poll_loop(&wake_rx)));
        let c = core.clone();
        spawn("chat", Box::new(move || c.chat_loop(&chat_rx)));
        let c = core.clone();
        spawn("slow", Box::new(move || c.slow_loop(&slow_rx)));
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
        let (alerts, chats) = {
            let mut st = self.st();
            st.chats_tag = obj["tag"].as_str().unwrap_or_default().to_owned();
            let alerts = merge_chats(&mut st, fresh, open);
            (alerts, st.chats.clone())
        };
        self.send(ToUi::Chats(chats));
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
        self.play_sound();
    }

    fn notify(&self, a: &Alert) {
        platform::notify(a);
    }

    fn play_sound(&self) {
        let (name, volume) = {
            let c = self.cfg();
            (c.sound.clone(), c.volume)
        };
        platform::play_sound(&name, volume);
    }

    fn on_node(&self, obj: &Value, reset: bool) {
        let Some((node, id, tag, msgs)) = api::parse_chat_node(obj) else { return };
        {
            let mut st = self.st();
            let id = st.chats.iter().find(|c| c.node == node || c.id == id).map_or(id, |c| c.id);
            let last = msgs.iter().map(|m| m.id).max().unwrap_or(0);
            let h = st.histories.entry(id).or_default();
            h.tag = tag;
            h.last = h.last.max(last);
            if let Some(c) = st.chats.iter_mut().find(|c| c.id == id) {
                c.unread = false;
            }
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
                        .and_then(|(bytes, mime)| self.api.upload_image(&bytes, mime))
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
        let obj = v["objects"]
            .as_array()
            .and_then(|o| o.iter().find(|o| o["type"] == "chat_node" && o["data"].is_object()))
            .ok_or_else(|| Error::Odd("chat".into()))?;
        self.on_node(obj, true);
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

    // ---- orders and raising ----

    fn slow_loop(&self, jobs: &Receiver<SlowJob>) {
        let mut wait = Duration::from_secs(3600);
        loop {
            match jobs.recv_timeout(wait) {
                Ok(SlowJob::Orders { side, more }) => self.load_orders(side, more),
                Ok(SlowJob::Finances { kind, more }) => self.load_finances(kind, more),
                Ok(SlowJob::Buyers) => {
                    if let Ok((items, _)) = self.api.orders(Side::Sales, None) {
                        self.note_sales(&items);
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
                    self.note_sales(&items);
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

    fn note_sales(&self, items: &[Order]) {
        let buyers = {
            let mut st = self.st();
            for o in items.iter().filter(|o| o.who_id != 0) {
                let slim =
                    Order { who_id: o.who_id, price: o.price, currency: o.currency.clone(), state: o.state, ..Order::default() };
                st.sales.insert(o.id.clone(), slim);
            }
            buyers(&st.sales)
        };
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
        v.push(ToUi::Raise { groups: st.groups.clone(), busy: false, error: None });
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
                self.play_sound();
            }
            FromUi::PlaySound => self.play_sound(),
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
            news.push(c.clone());
        }
    }
    st.primed = true;
    let old = std::mem::take(&mut st.chats);
    fresh.extend(old.into_iter().filter(|o| !fresh.iter().any(|f| f.id == o.id)).collect::<Vec<_>>());
    fresh.truncate(100);
    st.chats = fresh;
    news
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
    fn pasted_keys() {
        assert_eq!(clean_key("  abc123 \n"), "abc123");
        assert_eq!(clean_key("golden_key=abc123; PHPSESSID=zz"), "abc123");
        assert_eq!(clean_key("\"abc\""), "abc");
    }
}
