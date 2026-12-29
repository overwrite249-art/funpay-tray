//! My offers: switch them on and off, change prices, add and delete.
use super::kit::{self, Icon, bold, c, regular};
use super::*;
use crate::offers::{self, Listing, Offer, Section};
use crate::site::{Page as Doc, Posted};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Pauses between requests when many offers change, so FunPay isn't flooded.
const SWITCH_PAUSE: Duration = Duration::from_secs(1);
const PRICE_PAUSE: Duration = Duration::from_secs(2);
/// After so many refusals in a row there is no point in going on.
const GIVE_UP: u32 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Show {
    #[default]
    All,
    On,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Price,
    Amount,
}

impl What {
    /// The field in the site's editor.
    fn field(self) -> &'static str {
        match self {
            What::Price => "price",
            What::Amount => "amount",
        }
    }
}

enum Goal {
    To(String),
    Percent(f64),
}

enum Step {
    Switch(bool),
    Delete(bool),
    /// The editor is being loaded, to change this field in it.
    Load(What, Goal),
    Save(What, String),
}

/// What an answer from FunPay is about.
struct Errand {
    path: String,
    id: String,
    step: Step,
    /// Part of `Run`.
    many: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Switch(bool),
    Percent(f64),
}

/// A change of many offers, one after another.
struct Run {
    path: String,
    job: Job,
    queue: VecDeque<(String, String)>,
    now: (String, String),
    total: usize,
    done: usize,
    failed: Vec<(String, String)>,
    in_a_row: u32,
    busy: bool,
    stopped: bool,
    next: Instant,
}

/// A price or an amount being typed.
struct Edit {
    id: String,
    what: What,
    text: String,
    fresh: bool,
}

enum Ask {
    Delete(Offer),
    Switch(bool),
    Prices {
        down: bool,
        percent: String,
    },
    /// The editor holds another price than the list; what is sent on "yes".
    Differs {
        id: String,
        action: String,
        fields: Vec<(String, String)>,
        listed: String,
        old: String,
        new: String,
    },
    Report {
        title: String,
        failed: Vec<(String, String)>,
    },
}

#[derive(Default)]
pub(super) struct OffersView {
    sections: Vec<Section>,
    /// Loading or loaded; `false` asks again.
    asked: bool,
    loading: bool,
    error: Option<String>,
    list: Listing,
    listed: bool,
    list_loading: bool,
    list_error: Option<String>,
    /// An offer was opened in the editor, so the list may be out of date.
    stale: bool,
    search: String,
    show: Show,
    edit: Option<Edit>,
    errands: HashMap<u32, Errand>,
    run: Option<Run>,
    ask: Option<Ask>,
}

/// `1 offer`, `3 offers`; `1 пропозиція`, `3 пропозиції`, `5 пропозицій`.
fn count(n: usize) -> String {
    let uk = match (n % 10, n % 100) {
        (_, 11..=14) => "пропозицій",
        (1, _) => "пропозиція",
        (2..=4, _) => "пропозиції",
        _ => "пропозицій",
    };
    format!("{n} {}", t(if n == 1 { "offer" } else { "offers" }, uk))
}

/// Roughly how long a change of many offers takes.
fn takes(n: usize, each: u64) -> String {
    let secs = n as u64 * each;
    if secs < 60 { format!("{} {}", secs.max(1), t("s", "с")) } else { format!("{} {}", secs.div_ceil(60), t("min", "хв")) }
}

/// Old and new price of an offer, if its price is a number.
fn repriced(o: &Offer, percent: f64) -> Option<(f64, f64)> {
    let old = offers::number(&o.price).filter(|v| *v > 0.0)?;
    Some((old, offers::by_percent(old, percent)))
}

fn matches(o: &Offer, query: &str, show: Show) -> bool {
    let state = match show {
        Show::All => true,
        Show::On => o.on,
        Show::Off => !o.on && !o.deleted,
    };
    state && (query.is_empty() || [&o.title, &o.note, &o.id].iter().any(|f| f.to_lowercase().contains(query)))
}

/// Sections from the profile, then those known from before: FunPay doesn't
/// show a section there once everything in it is switched off.
fn with_known(mut now: Vec<Section>, known: &[Section]) -> Vec<Section> {
    for k in known {
        if !now.iter().any(|s| s.path == k.path) {
            now.push(Section { count: 0, ..k.clone() });
        }
    }
    now
}

/// A small on/off switch.
fn switch(ui: &Ui, th: &Theme, rect: Rect, id: egui::Id, on: bool, label: &str) -> egui::Response {
    let enabled = ui.is_enabled();
    let r = ui.interact(rect, id, Sense::click());
    let pill = Rect::from_center_size(rect.center(), vec2(34.0, 18.0));
    let round = CornerRadius::same(th.radius.min(9.0) as u8);
    let hot = enabled && (r.hovered() || r.has_focus());
    let fill = if on { th.accent } else { th.panel.mix(th.text, 0.22) };
    let fill = if hot { fill.mix(th.text, 0.15) } else { fill };
    let fill = if enabled { fill } else { fill.mix(th.panel, 0.5) };
    ui.painter().rect_filled(pill, round, c(fill));
    let x = if on { pill.right() - 9.0 } else { pill.left() + 9.0 };
    let knob = Rect::from_center_size(pos2(x, pill.center().y), Vec2::splat(12.0));
    ui.painter().rect_filled(knob, CornerRadius::same(th.radius.min(6.0) as u8), c(if on { th.accent.ink() } else { th.panel }));
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, on, label));
    r.on_hover_text(if on {
        t("On sale. Click to switch off", "Продається. Натисніть, щоб вимкнути")
    } else {
        t("Off. Click to switch on", "Вимкнено. Натисніть, щоб увімкнути")
    })
}

impl App {
    // ---- asking and answers ----

    fn ask_sections(&mut self) {
        self.offers.asked = true;
        self.offers.loading = true;
        self.offers.error = None;
        tell(&FromUi::Sections);
    }

    fn ask_listing(&mut self) {
        let l = &mut self.offers;
        l.list_loading = true;
        l.stale = false;
        tell(&FromUi::Listing(l.list.path.clone()));
    }

    /// Shows another section.
    fn open_section(&mut self, path: String) {
        let l = &mut self.offers;
        l.list = Listing { path, ..Listing::default() };
        l.listed = false;
        l.list_error = None;
        l.edit = None;
        self.ask_listing();
    }

    pub(super) fn got_sections(&mut self, _ctx: &egui::Context, answer: Result<Vec<Section>, String>) {
        self.offers.loading = false;
        match answer {
            Ok(found) => {
                self.offers.sections = with_known(found, &self.cfg.offer_sections);
                self.keep_sections();
                let l = &self.offers;
                if !l.sections.iter().any(|s| s.path == l.list.path)
                    && let Some(first) = l.sections.first()
                {
                    self.open_section(first.path.clone());
                }
            }
            Err(e) => self.offers.error = Some(e),
        }
    }

    /// Remembers the sections for the next start.
    fn keep_sections(&mut self) {
        self.cfg.offer_sections = self.offers.sections.iter().map(|s| Section { count: 0, ..s.clone() }).collect();
    }

    pub(super) fn got_listing(&mut self, _ctx: &egui::Context, path: String, answer: Result<Listing, String>) {
        let l = &mut self.offers;
        // An answer for a section the user has already left.
        if path != l.list.path {
            return;
        }
        l.list_loading = false;
        let mut new = match answer {
            Ok(new) => new,
            Err(e) => {
                l.list_error = Some(e);
                return;
            }
        };
        l.list_error = None;
        l.listed = true;
        // FunPay's list no longer has what was just deleted, but it can still be restored.
        for (i, o) in l.list.offers.iter().enumerate().filter(|(_, o)| o.deleted) {
            if !new.offers.iter().any(|n| n.id == o.id) {
                new.offers.insert(i.min(new.offers.len()), o.clone());
            }
        }
        l.list = new;
        self.recount();
        // Remembered from before, but nothing is there any more.
        if self.offers.list.offers.is_empty() && self.cfg.offer_sections.iter().any(|s| s.path == path) {
            self.cfg.offer_sections.retain(|s| s.path != path);
        }
    }

    /// The number next to the section's name.
    fn recount(&mut self) {
        let l = &mut self.offers;
        if let Some(s) = l.sections.iter_mut().find(|s| s.path == l.list.path) {
            s.count = l.list.offers.iter().filter(|o| o.on).count();
        }
    }

    fn post_action(&mut self, id: String, step: Step, action: &str, word: &str, many: bool) {
        let (path, kind) = match &self.offers.run {
            // The user may be looking at another section meanwhile.
            Some(run) if many => (run.path.clone(), if run.path.starts_with("chips/") { "chip" } else { "lot" }.to_owned()),
            _ => (self.offers.list.path.clone(), self.offers.list.kind.clone()),
        };
        let f = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        let fields = vec![f("csrf_token", ""), f("action", word), f("type", &kind), f("offer_id", &id)];
        let ticket = self.post(Page::Offers, action, fields);
        self.offers.errands.insert(ticket, Errand { path, id, step, many });
    }

    fn switch_offer(&mut self, id: String, on: bool, many: bool) {
        self.post_action(id, Step::Switch(on), "offer/toggle", if on { "activate" } else { "deactivate" }, many);
    }

    fn delete_offer(&mut self, id: String, delete: bool) {
        self.post_action(id, Step::Delete(delete), "offer/delete", if delete { "delete" } else { "restore" }, false);
    }

    /// Loads the site's editor to change one field in it.
    fn change_offer(&mut self, path: String, id: String, what: What, goal: Goal, many: bool) {
        let ticket = self.get_page(Page::Offers, &offers::editor_path(&path, &id));
        self.offers.errands.insert(ticket, Errand { path, id, step: Step::Load(what, goal), many });
    }

    /// Opens the site's own form for an offer.
    fn open_editor(&mut self, path: &str, id: &str) {
        self.offers.stale = true;
        if path.starts_with("chips/") {
            self.go(&format!("{path}/trade"));
        } else {
            self.go(&offers::editor_path(path, id));
        }
    }

    /// The answers to `get_page` and `post` calls of this page.
    pub(super) fn offers_doc(&mut self, ctx: &egui::Context, ticket: u32, answer: Result<Doc, String>) {
        let Some(Errand { path, id, step: Step::Load(what, goal), many }) = self.offers.errands.remove(&ticket) else { return };
        if many && self.offers.run.as_ref().is_none_or(|r| r.stopped) {
            return self.one_done(ctx, None);
        }
        let doc = match answer {
            Ok(doc) => doc,
            Err(e) => return self.failed(ctx, many, e),
        };
        let form = offers::editor(&doc);
        let old = form.and_then(|f| offers::current(f, &id, what.field())).unwrap_or_default().to_owned();
        let new = match &goal {
            Goal::To(new) => Some(new.clone()),
            Goal::Percent(p) => offers::number(&old).filter(|v| *v > 0.0).map(|v| offers::plain(offers::by_percent(v, *p))),
        };
        let ready = new.and_then(|new| {
            let form = form?;
            Some((form.action.clone(), offers::change(form, &id, what.field(), &new)?, new))
        });
        let Some((action, fields, new)) = ready else {
            let odd = t(
                "The editor of this offer looks different, so nothing was changed",
                "Редактор цієї пропозиції має інший вигляд, тому нічого не змінено",
            );
            self.failed(ctx, many, odd.into());
            // Not away from what the user is doing somewhere else by now.
            if !many && self.page == Page::Offers {
                self.open_editor(&path, &id);
            }
            return;
        };
        if many && offers::number(&old) == offers::number(&new) {
            return self.one_done(ctx, Some(Ok(())));
        }
        // What was clicked must be what gets replaced.
        let listed = self.offers.list.offers.iter().find(|o| o.id == id).map(|o| o.price.clone()).unwrap_or_default();
        let (a, b) = (offers::number(&old), offers::number(&listed));
        if !many && what == What::Price && a.zip(b).is_none_or(|(a, b)| (a - b).abs() > 0.0051) {
            self.offers.ask = Some(Ask::Differs { id, action, fields, listed, old, new });
            return;
        }
        self.save_offer(path, id, what, &action, fields, new, many);
    }

    #[allow(clippy::too_many_arguments)]
    fn save_offer(
        &mut self,
        path: String,
        id: String,
        what: What,
        action: &str,
        fields: Vec<(String, String)>,
        new: String,
        many: bool,
    ) {
        let ticket = self.post(Page::Offers, action, fields);
        self.offers.errands.insert(ticket, Errand { path, id, step: Step::Save(what, new), many });
    }

    pub(super) fn offers_posted(&mut self, ctx: &egui::Context, ticket: u32, answer: Result<Posted, String>) {
        let Some(errand) = self.offers.errands.remove(&ticket) else { return };
        let many = errand.many;
        if let Some(why) = answer.map_or_else(Some, |p| offers::refusal(&p)) {
            return self.failed(ctx, many, why);
        }
        let here = errand.path == self.offers.list.path;
        if let Some(o) = self.offers.list.offers.iter_mut().find(|o| here && o.id == errand.id) {
            match &errand.step {
                Step::Switch(on) => o.on = *on,
                Step::Delete(gone) => {
                    o.deleted = *gone;
                    // Restored offers come back as FunPay has them; the list tells.
                    o.on = false;
                }
                Step::Save(What::Price, new) => o.price = offers::with_number(&o.price, new),
                Step::Save(What::Amount, new) => o.amount = new.clone(),
                Step::Load(..) => {}
            }
        }
        if here {
            self.recount();
            // What FunPay made of it, such as another price for buyers.
            if !many && matches!(errand.step, Step::Save(..) | Step::Delete(false)) {
                self.ask_listing();
            }
        }
        if many {
            self.one_done(ctx, Some(Ok(())));
        }
    }

    fn failed(&mut self, ctx: &egui::Context, many: bool, why: String) {
        if many {
            self.one_done(ctx, Some(Err(why)));
        } else {
            self.say(ctx, why);
        }
    }

    // ---- many at once ----

    /// Takes note of an answer; `None` means the offer was left as it is.
    fn one_done(&mut self, ctx: &egui::Context, result: Option<Result<(), String>>) {
        let Some(run) = &mut self.offers.run else { return };
        run.busy = false;
        run.next = Instant::now() + if matches!(run.job, Job::Switch(_)) { SWITCH_PAUSE } else { PRICE_PAUSE };
        match result {
            Some(Ok(())) => {
                run.done += 1;
                run.in_a_row = 0;
            }
            Some(Err(why)) => {
                run.failed.push((run.now.1.clone(), why));
                run.in_a_row += 1;
                run.stopped |= run.in_a_row >= GIVE_UP;
            }
            None => {}
        }
        ctx.request_repaint();
    }

    fn start_run(&mut self, job: Job, queue: VecDeque<(String, String)>) {
        self.offers.edit = None;
        self.offers.run = Some(Run {
            path: self.offers.list.path.clone(),
            job,
            total: queue.len(),
            queue,
            now: Default::default(),
            done: 0,
            failed: vec![],
            in_a_row: 0,
            busy: false,
            stopped: false,
            next: Instant::now(),
        });
    }

    /// Keeps a change of many offers going, whatever page is open.
    pub(super) fn offers_tick(&mut self, ctx: &egui::Context) {
        let Some(run) = &mut self.offers.run else { return };
        if run.busy {
            return;
        }
        if run.stopped || run.queue.is_empty() {
            return self.end_run(ctx);
        }
        let wait = run.next.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        let Some((id, title)) = run.queue.pop_front() else { return };
        run.now = (id.clone(), title);
        run.busy = true;
        let (path, job) = (run.path.clone(), run.job);
        match job {
            Job::Switch(on) => self.switch_offer(id, on, true),
            Job::Percent(p) => self.change_offer(path, id, What::Price, Goal::Percent(p), true),
        }
    }

    fn end_run(&mut self, ctx: &egui::Context) {
        let Some(run) = self.offers.run.take() else { return };
        let done = format!("{} {} {} {}", t("Changed", "Змінено"), run.done, t("of", "з"), run.total);
        let title = if run.stopped && run.in_a_row >= GIVE_UP {
            format!("{done}. {}", t("Stopped after several failures in a row", "Зупинено: кілька невдач поспіль"))
        } else if run.stopped {
            format!("{done}. {}", t("Stopped", "Зупинено"))
        } else {
            done
        };
        if run.failed.is_empty() {
            self.say(ctx, title);
        } else {
            self.offers.ask = Some(Ask::Report { title, failed: run.failed });
        }
        if run.path == self.offers.list.path && matches!(run.job, Job::Percent(_)) {
            self.ask_listing();
        }
    }

    // ---- the page ----

    fn shown_offers(&self) -> Vec<usize> {
        let l = &self.offers;
        let q = l.search.trim().to_lowercase();
        (0..l.list.offers.len()).filter(|&i| matches(&l.list.offers[i], &q, l.show)).collect()
    }

    pub(super) fn offers_page(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        if self.conn == Conn::Online {
            if !self.offers.asked {
                self.ask_sections();
            } else if self.offers.stale && !self.offers.list_loading && !self.offers.list.path.is_empty() {
                self.ask_listing();
            }
        }
        let chips = self.offers.list.path.starts_with("chips/");
        egui::Frame::NONE.inner_margin(egui::Margin { left: 24, right: 20, top: 18, bottom: 8 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                kit::heading(ui, &th, t("My offers", "Мої пропозиції"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let busy = self.offers.loading || self.offers.list_loading;
                    if kit::icon_button(ui, &th, Icon::Refresh, t("Refresh", "Оновити")).clicked() && !busy {
                        self.offers.list.offers.retain(|o| !o.deleted);
                        self.ask_sections();
                        if !self.offers.list.path.is_empty() {
                            self.ask_listing();
                        }
                    }
                    if busy {
                        kit::spinner(ui, &th);
                    }
                    if kit::button(ui, &th, t("Raise", "Підняти"), false).clicked() {
                        self.page = Page::Raise;
                    }
                    if !self.offers.list.path.is_empty() {
                        let add = if chips {
                            t("Prices and amounts", "Ціни й кількість")
                        } else {
                            t("Add an offer", "Додати пропозицію")
                        };
                        if kit::button(ui, &th, add, true).clicked() {
                            let l = &mut self.offers;
                            l.stale = true;
                            let to = if l.list.add.is_empty() { offers::new_path(&l.list.path) } else { l.list.add.clone() };
                            self.go(&to);
                        }
                    }
                });
            });
            if self.offers.sections.is_empty() {
                return;
            }
            // One height for everything in a line keeps it straight.
            ui.spacing_mut().interact_size.y = 32.0;
            ui.add_space(8.0);
            self.section_chooser(ui);
            if self.offers.list.offers.is_empty() {
                return;
            }
            ui.add_space(6.0);
            // The buttons get a line of their own in a narrow window.
            let wide = ui.available_width() > 880.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                kit::field(ui, &th, &mut self.offers.search, t("Name, server or number", "Назва, сервер або номер"), 200.0);
                let choice = [(Show::All, t("All", "Усі")), (Show::On, t("On", "Увімкнені")), (Show::Off, t("Off", "Вимкнені"))];
                kit::choices(ui, &th, &mut self.offers.show, &choice);
                if !chips && wide && self.offers.run.is_none() {
                    self.bulk_buttons(ui);
                }
            });
            if !chips && self.offers.run.is_some() {
                ui.add_space(4.0);
                self.progress(ui);
            } else if !chips && !wide {
                ui.add_space(4.0);
                self.bulk_buttons(ui);
            }
        });
        let shown = self.shown_offers();
        self.offer_table(ui, &shown);
        self.offer_dialogs(ui.ctx(), &shown);
    }

    fn section_chooser(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let mut path = self.offers.list.path.clone();
        let mut elsewhere = false;
        ui.horizontal(|ui| {
            let l = &self.offers;
            let open = l.sections.iter().find(|s| s.path == path).map_or(&l.list.name, |s| &s.name);
            let w = (ui.available_width() - 220.0).clamp(200.0, 380.0);
            egui::ComboBox::from_id_salt("offer-section").width(w).height(420.0).truncate().selected_text(open.as_str()).show_ui(
                ui,
                |ui| {
                    for s in &l.sections {
                        let label = if s.count > 0 { format!("{}   {}", s.name, s.count) } else { s.name.clone() };
                        ui.selectable_value(&mut path, s.path.clone(), label);
                    }
                    ui.separator();
                    elsewhere = ui.button(t("Sell in another section…", "Продавати в іншому розділі…")).clicked();
                },
            );
            let all = l.list.offers.iter().filter(|o| !o.deleted).count();
            if l.listed && all > 0 {
                let on = l.list.offers.iter().filter(|o| o.on).count();
                let mut text = count(all);
                if on < all {
                    text = format!("{text}, {} {}", t("switched off:", "вимкнено:"), all - on);
                }
                ui.add_space(4.0);
                kit::muted(ui, &th, &text);
            }
        });
        if elsewhere {
            self.page = Page::Site;
        } else if path != self.offers.list.path {
            self.open_section(path);
        }
    }

    fn bulk_buttons(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let shown = self.shown_offers();
        let filtered = self.offers.show != Show::All || !self.offers.search.trim().is_empty();
        let list = &self.offers.list.offers;
        let some = |on: bool| shown.iter().any(|&i| list[i].on == on && !list[i].deleted);
        let (any_on, any_off) = (some(true), some(false));
        let name = |all, shown| if filtered { shown } else { all };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_enabled_ui(any_on, |ui| {
                let text = name(t("Switch all off", "Вимкнути всі"), t("Switch shown off", "Вимкнути показані"));
                if kit::button(ui, &th, text, false).clicked() {
                    self.offers.ask = Some(Ask::Switch(false));
                }
            });
            ui.add_enabled_ui(any_off, |ui| {
                let text = name(t("Switch all on", "Увімкнути всі"), t("Switch shown on", "Увімкнути показані"));
                if kit::button(ui, &th, text, false).clicked() {
                    self.offers.ask = Some(Ask::Switch(true));
                }
            });
            ui.add_enabled_ui(any_on || any_off, |ui| {
                if kit::button(ui, &th, t("Change prices…", "Змінити ціни…"), false).clicked() {
                    self.offers.ask = Some(Ask::Prices { down: true, percent: "5".into() });
                }
            });
        });
    }

    fn progress(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let Some(run) = &mut self.offers.run else { return };
        let passed = run.total - run.queue.len() - usize::from(run.busy);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let what = match run.job {
                Job::Switch(true) => t("Switching on", "Вмикаємо"),
                Job::Switch(false) => t("Switching off", "Вимикаємо"),
                Job::Percent(_) => t("Changing prices", "Змінюємо ціни"),
            };
            let mut text = format!("{what}: {passed} {} {}", t("of", "з"), run.total);
            if !run.failed.is_empty() {
                text = format!("{text}, {} {}", t("failed:", "не вдалося:"), run.failed.len());
            }
            ui.label(egui::RichText::new(text).font(bold(13.0)).color(c(th.text)));
            let (rect, _) = ui.allocate_exact_size(vec2(180.0, 6.0), Sense::hover());
            let round = CornerRadius::same(th.radius.min(3.0) as u8);
            ui.painter().rect_filled(rect, round, c(th.panel.mix(th.text, 0.12)));
            let w = rect.width() * passed as f32 / run.total.max(1) as f32;
            ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(w, rect.height())), round, c(th.accent));
            ui.add_enabled_ui(!run.stopped, |ui| {
                if kit::button(ui, &th, t("Stop", "Зупинити"), false).clicked() {
                    run.stopped = true;
                }
            });
            kit::muted(ui, &th, t("Keep this window open", "Не закривайте вікно"));
        });
    }

    fn offer_table(&mut self, ui: &mut Ui, shown: &[usize]) {
        const ROW: f32 = 50.0;
        let th = self.theme.clone();
        let l = &self.offers;
        if l.sections.is_empty() {
            if let Some(why) = l.error.clone() {
                empty(ui, &th, t("Couldn't load your offers", "Не вдалося завантажити пропозиції"), &why);
            } else if l.asked && !l.loading {
                let hint = t("Choose a game in the catalog to sell something.", "Виберіть гру в каталозі, щоб щось продати.");
                empty(ui, &th, t("You have no offers yet", "У вас ще немає пропозицій"), hint);
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    if kit::button(ui, &th, t("Open the catalog", "Відкрити каталог"), true).clicked() {
                        self.page = Page::Site;
                    }
                });
            }
            return;
        }
        if let Some(why) = l.list_error.clone() {
            empty(ui, &th, t("Couldn't load this section", "Не вдалося завантажити цей розділ"), &why);
            if l.list.offers.is_empty() {
                return;
            }
        }
        if shown.is_empty() {
            if l.listed && l.list.offers.is_empty() {
                empty(ui, &th, t("No offers in this section", "У цьому розділі немає пропозицій"), "");
            } else if l.listed {
                empty(ui, &th, t("Nothing matches the filter", "За фільтром нічого не знайдено"), "");
            }
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let list = std::mem::take(&mut self.offers.list.offers);
        let amounts = list.iter().any(|o| !o.amount.is_empty());
        // Switch, title, right edges of amount and price, the buttons.
        let cols = |rect: Rect| {
            let r = rect.right() - 24.0;
            let price = r - 76.0;
            (rect.left() + 24.0, rect.left() + 74.0, if amounts { price - 124.0 } else { price }, price)
        };
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        {
            let (_, title, amount, price) = cols(head);
            let p = ui.painter();
            let put = |x: f32, side, text: &str| p.text(pos2(x, head.center().y), side, text, regular(13.0), c(th.muted));
            put(title, egui::Align2::LEFT_CENTER, t("Offer", "Пропозиція"));
            if amounts {
                put(amount, egui::Align2::RIGHT_CENTER, t("In stock", "Наявність"));
            }
            put(price, egui::Align2::RIGHT_CENTER, t("Price", "Ціна"));
        }
        let area = egui::ScrollArea::vertical().id_salt(("offers", &self.offers.list.path)).auto_shrink([false, false]);
        area.show_rows(ui, ROW, shown.len(), |ui, range| {
            for i in range {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                if let Some(o) = shown.get(i).and_then(|&i| list.get(i)) {
                    self.offer_row(ui, &th, rect, cols(rect), o, amounts);
                }
            }
        });
        // A new list may have arrived only between frames, never while drawing.
        self.offers.list.offers = list;
    }

    fn offer_row(&mut self, ui: &mut Ui, th: &Theme, rect: Rect, cols: (f32, f32, f32, f32), o: &Offer, amounts: bool) {
        let (left, title, amount, price) = cols;
        let path = self.offers.list.path.clone();
        let chips = path.starts_with("chips/");
        let running = self.offers.run.as_ref().is_some_and(|r| r.path == path);
        let busy = self.offers.errands.values().any(|e| e.id == o.id && e.path == path);
        let can = !busy && !running && self.conn == Conn::Online;
        let id = |what: &str| egui::Id::unique(("offer", what, &o.id));
        let hovered = ui.rect_contains_pointer(rect);
        let inner = rect.shrink2(vec2(14.0, 0.0));
        if hovered {
            ui.painter().rect_filled(inner, CornerRadius::ZERO, c(th.raised));
        }
        ui.painter().hline(rect.left() + 24.0..=rect.right() - 24.0, rect.top(), Stroke::new(1.0, c(th.line)));
        let mid = rect.center().y;
        let ink = c(if o.on { th.text } else { th.muted });

        if !o.deleted && !chips {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            if !can {
                child.disable();
            }
            let place = Rect::from_center_size(pos2(left + 18.0, mid), vec2(40.0, 28.0));
            if switch(&child, th, place, id("on"), o.on, &o.title).clicked() {
                self.switch_offer(o.id.clone(), !o.on, false);
            }
        } else if chips {
            let (color, word) = if o.on { (kit::good(th), t("on", "увімк.")) } else { (c(th.muted), t("off", "вимк.")) };
            ui.painter().text(pos2(left, mid), egui::Align2::LEFT_CENTER, word, regular(12.5), color);
        }

        // Title and note; a click opens the editor.
        let room = (if amounts { amount - 80.0 } else { price - 110.0 }) - title;
        let mut note = o.note.clone();
        let mut add = |s: &str| {
            if !note.is_empty() {
                note.push_str(", ");
            }
            note.push_str(s);
        };
        if o.auto {
            add(t("automatic delivery", "автовидача"));
        }
        if o.deleted {
            add(t("deleted", "видалено"));
        }
        let name = if o.title.is_empty() { t("Without a name", "Без назви") } else { &o.title };
        let g = kit::one_line(ui.painter(), name, regular(14.0), ink, room);
        let tip = if g.elided { name } else { t("Edit", "Редагувати") };
        let two = !note.is_empty();
        let y = if two { rect.top() + 7.0 } else { mid - g.size().y / 2.0 };
        let place = Rect::from_min_size(pos2(title, y), g.size());
        if o.deleted {
            ui.painter().hline(place.x_range(), place.center().y + 1.0, Stroke::new(1.0, ink));
        }
        ui.painter().galley(place.min, g, ink);
        if two {
            let g = kit::one_line(ui.painter(), &note, regular(12.0), c(th.muted), room);
            ui.painter().galley(pos2(title, rect.top() + 27.0), g, c(th.muted));
        }
        if !o.deleted {
            let place = Rect::from_min_max(pos2(title, rect.top()), pos2(title + room, rect.bottom()));
            let r = ui.interact(place, id("title"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            if r.on_hover_text(tip).clicked() {
                self.open_editor(&path, &o.id);
            }
        }

        if amounts && !(o.deleted && o.amount.is_empty()) {
            let unset = t("not set", "не вказано");
            let (text, font) = if o.amount.is_empty() { (unset, regular(12.5)) } else { (&*o.amount, regular(14.0)) };
            let ink = if o.amount.is_empty() { c(th.muted) } else { ink };
            self.number_cell(ui, th, o, What::Amount, pos2(amount, mid), text, font, ink, can);
        }
        if busy {
            let place = Rect::from_center_size(pos2(price - 8.0, mid), Vec2::splat(16.0));
            ui.new_child(egui::UiBuilder::new().max_rect(place)).add(egui::Spinner::new().size(16.0).color(c(th.muted)));
        } else {
            self.number_cell(ui, th, o, What::Price, pos2(price, mid), &o.price, bold(14.0), ink, can);
        }

        let right = Rect::from_min_max(pos2(price + 14.0, mid - 14.0), pos2(rect.right() - 20.0, mid + 14.0));
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("offer-buttons", &o.id)).max_rect(right).layout(layout));
        child.spacing_mut().item_spacing.x = 2.0;
        if !can {
            child.disable();
        }
        if o.deleted {
            if kit::icon_button(&mut child, th, Icon::Undo, t("Restore", "Відновити")).clicked() {
                self.delete_offer(o.id.clone(), false);
            }
            return;
        }
        if !chips && kit::icon_button(&mut child, th, Icon::Trash, t("Delete", "Видалити")).clicked() {
            self.offers.ask = Some(Ask::Delete(o.clone()));
        }
        if kit::icon_button(&mut child, th, Icon::Note, t("Edit", "Редагувати")).clicked() {
            self.open_editor(&path, &o.id);
        }
    }

    /// A price or an amount: a click turns it into a field, Enter saves it.
    #[allow(clippy::too_many_arguments)]
    fn number_cell(
        &mut self,
        ui: &mut Ui,
        th: &Theme,
        o: &Offer,
        what: What,
        right: egui::Pos2,
        text: &str,
        font: egui::FontId,
        ink: Color32,
        can: bool,
    ) {
        let edit = self.offers.edit.take_if(|e| e.id == o.id && e.what == what);
        let Some(mut edit) = edit.filter(|_| can) else {
            let g = kit::one_line(ui.painter(), text, font, ink, 106.0);
            let place = Rect::from_min_size(pos2(right.x - g.size().x, right.y - g.size().y / 2.0), g.size());
            let chips = self.offers.list.path.starts_with("chips/");
            if can && !o.deleted {
                let area = Rect::from_min_max(place.min - vec2(6.0, 7.0), place.max + vec2(6.0, 7.0));
                let r = ui.interact(area, egui::Id::unique(("offer", what.field(), &o.id)), Sense::click());
                let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
                if r.hovered() || r.has_focus() {
                    ui.painter().rect_stroke(area, kit::round(th), Stroke::new(1.0, c(th.muted)), StrokeKind::Inside);
                }
                let tip = match what {
                    What::Price => t("Change the price", "Змінити ціну"),
                    What::Amount => t("Change the amount", "Змінити кількість"),
                };
                if r.on_hover_text(tip).clicked() {
                    if chips {
                        let path = self.offers.list.path.clone();
                        self.open_editor(&path, &o.id);
                    } else {
                        let now = if what == What::Price { &o.price } else { &o.amount };
                        let text =
                            offers::number(now).map(|v| if what == What::Price { v.to_string() } else { format!("{v:.0}") });
                        self.offers.edit = Some(Edit { id: o.id.clone(), what, text: text.unwrap_or_default(), fresh: true });
                    }
                }
            }
            ui.painter().galley(place.min, g, ink);
            return;
        };
        let place = Rect::from_min_max(pos2(right.x - 92.0, right.y - 15.0), pos2(right.x + 8.0, right.y + 15.0));
        let id = egui::Id::unique(("offer-number", &o.id));
        let field = egui::TextEdit::singleline(&mut edit.text)
            .id(id)
            .font(bold(14.0))
            .align(egui::Align2::RIGHT_CENTER)
            .margin(vec2(8.0, 5.0));
        // A child, so that the rows below stay where they are.
        let r = ui.new_child(egui::UiBuilder::new().max_rect(place)).put(place, field);
        kit::edit_menu(&r);
        if edit.fresh {
            edit.fresh = false;
            r.request_focus();
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let all =
                egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(edit.text.chars().count()));
            state.cursor.set_char_range(Some(all));
            egui::TextEdit::store_state(ui.ctx(), id, state);
            self.offers.edit = Some(edit);
            return;
        }
        if !r.lost_focus() {
            r.on_hover_text(t("Enter saves, Esc cancels", "Enter зберігає, Esc скасовує"));
            self.offers.edit = Some(edit);
            return;
        }
        // Only Enter saves; a click elsewhere must not change a price.
        if !ui.input(|i| i.key_pressed(Key::Enter)) {
            return;
        }
        let new = if what == What::Price { offers::typed_price(&edit.text) } else { offers::typed_amount(&edit.text) };
        let Some(new) = new else {
            self.say(ui.ctx(), t("Enter a number, for example 99.50", "Введіть число, наприклад 99.50"));
            self.offers.edit = Some(Edit { fresh: true, ..edit });
            return;
        };
        let old = if what == What::Price { &o.price } else { &o.amount };
        if offers::number(&new) != offers::number(old) {
            let path = self.offers.list.path.clone();
            self.change_offer(path, o.id.clone(), what, Goal::To(new), false);
        }
    }

    // ---- questions ----

    fn offer_dialogs(&mut self, ctx: &egui::Context, shown: &[usize]) {
        let Some(mut ask) = self.offers.ask.take() else { return };
        let th = self.theme.clone();
        let mut yes = false;
        let width = (ctx.content_rect().width() - 80.0).min(if matches!(ask, Ask::Prices { .. }) { 600.0 } else { 440.0 });
        let list = &self.offers.list.offers;
        let m = egui::Modal::new(egui::Id::unique("offers-ask")).frame(kit::dialog(&th)).show(ctx, |ui| {
            ui.set_width(width);
            let text = |ui: &mut Ui, s: &str| {
                ui.add(egui::Label::new(egui::RichText::new(s).font(regular(14.0)).color(c(th.text))).wrap());
            };
            // What the main button says; empty leaves only "Close".
            let main = match &mut ask {
                Ask::Delete(o) => {
                    kit::heading(ui, &th, t("Delete this offer?", "Видалити пропозицію?"));
                    ui.add_space(4.0);
                    text(ui, &format!("{} ({})", o.title, o.price));
                    let note = t(
                        "Buyers will no longer see it. Until you refresh this page, the arrow in its row brings it back.",
                        "Покупці її більше не побачать. Поки ви не оновите сторінку, її можна відновити стрілкою в рядку.",
                    );
                    kit::muted(ui, &th, note);
                    t("Delete", "Видалити").to_owned()
                }
                Ask::Switch(on) => {
                    let n = shown.iter().filter(|&&i| list[i].on != *on && !list[i].deleted).count();
                    let head = if *on { t("Switch on", "Увімкнути") } else { t("Switch off", "Вимкнути") };
                    kit::heading(ui, &th, &format!("{head}: {}?", count(n)));
                    ui.add_space(4.0);
                    let what = if *on {
                        t("Buyers will see them again.", "Покупці знову їх побачать.")
                    } else {
                        t("Buyers won't see them until you switch them on again.", "Покупці не бачитимуть їх, доки ви знову їх не ввімкнете.")
                    };
                    let time = t("One per second, about", "По одній на секунду, приблизно");
                    text(ui, &format!("{what} {time} {}.", takes(n, 1)));
                    if n > 0 { head.to_owned() } else { String::new() }
                }
                Ask::Prices { down, percent } => {
                    kit::heading(ui, &th, t("Change prices", "Змінити ціни"));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        kit::choices(ui, &th, down, &[(true, t("Lower by", "Знизити на")), (false, t("Raise by", "Підвищити на"))]);
                        kit::field(ui, &th, percent, "5", 60.0);
                        ui.label("%");
                    });
                    match percent_of(*down, percent) {
                        Some(p) => self.price_preview(ui, &th, shown, p),
                        None => {
                            kit::muted(ui, &th, t("Enter a percentage.", "Введіть відсоток."));
                            String::new()
                        }
                    }
                }
                Ask::Differs { listed, old, new, .. } => {
                    kit::heading(ui, &th, t("Another price in the editor", "У редакторі інша ціна"));
                    ui.add_space(4.0);
                    let words = [("{list}", &**listed), ("{old}", &**old), ("{new}", &**new)];
                    let s = t(
                        "The list shows {list}, but FunPay's editor holds {old}. The price may have changed, or the list includes the fee. {old} will be replaced with {new}.",
                        "У списку {list}, а в редакторі FunPay {old}. Можливо, ціна змінилася або у списку її показано з комісією. Замість {old} буде збережено {new}.",
                    );
                    text(ui, &fill(s, &words));
                    format!("{} {new}", t("Save", "Зберегти"))
                }
                Ask::Report { title, failed } => {
                    kit::heading(ui, &th, title);
                    ui.add_space(4.0);
                    text(ui, t("These offers were not changed:", "Ці пропозиції не змінено:"));
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        for (name, why) in failed.iter() {
                            text(ui, name);
                            ui.add(egui::Label::new(egui::RichText::new(why).size(13.0).color(kit::bad(&th))).wrap());
                            ui.add_space(4.0);
                        }
                    });
                    String::new()
                }
            };
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if !main.is_empty() && kit::button(ui, &th, &main, true).clicked() {
                    yes = true;
                    ui.close();
                }
                let no = if main.is_empty() { t("Close", "Закрити") } else { t("Cancel", "Скасувати") };
                if kit::button(ui, &th, no, false).clicked() {
                    ui.close();
                }
            });
        });
        if yes {
            self.agreed(ask, shown);
        } else if !m.should_close() {
            self.offers.ask = Some(ask);
        }
    }

    /// Old and new prices of what is shown; returns the text of the main button.
    fn price_preview(&self, ui: &mut Ui, th: &Theme, shown: &[usize], percent: f64) -> String {
        const ROW: f32 = 26.0;
        let list = &self.offers.list.offers;
        let rows: Vec<(&Offer, f64, f64)> = shown
            .iter()
            .filter(|&&i| !list[i].deleted)
            .filter_map(|&i| Some((&list[i], repriced(&list[i], percent)?)))
            .map(|(o, (a, b))| (o, a, b))
            .collect();
        let n = rows.iter().filter(|r| r.1 != r.2).count();
        ui.add_space(6.0);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let area = egui::ScrollArea::vertical().id_salt("new-prices").max_height(ROW * 9.0).auto_shrink([false, true]);
            area.show_rows(ui, ROW, rows.len(), |ui, range| {
                for (o, old, new) in rows.get(range).unwrap_or_default() {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                    let p = ui.painter();
                    p.hline(rect.x_range(), rect.top(), Stroke::new(1.0, c(th.line)));
                    let y = rect.center().y;
                    let right = rect.right() - 10.0;
                    let same = old == new;
                    let to = if same {
                        t("no change", "без змін").to_owned()
                    } else {
                        offers::with_number(&o.price, &offers::plain(*new))
                    };
                    let ink = c(if same { th.muted } else { th.text });
                    p.text(pos2(right, y), egui::Align2::RIGHT_CENTER, to, if same { regular(13.0) } else { bold(14.0) }, ink);
                    kit::icon(p, Rect::from_center_size(pos2(right - 122.0, y), Vec2::splat(12.0)), Icon::Next, c(th.muted));
                    p.text(pos2(right - 138.0, y), egui::Align2::RIGHT_CENTER, &o.price, regular(14.0), c(th.muted));
                    let g = kit::one_line(p, &o.title, regular(14.0), c(th.text), rect.width() - 268.0);
                    p.galley(pos2(rect.left(), y - g.size().y / 2.0), g, c(th.text));
                }
            });
        });
        ui.add_space(6.0);
        let note = t(
            "The percentage is counted from the price in FunPay's editor. If that isn't the one in the list, the result will differ a little.",
            "Відсоток рахується від ціни в редакторі FunPay. Якщо вона не така, як у списку, результат трохи відрізнятиметься.",
        );
        kit::muted(ui, th, note);
        if n == 0 {
            return String::new();
        }
        let time = t("One by one, about", "По черзі, приблизно");
        kit::muted(ui, th, &format!("{time} {}. {}", takes(n, 3), t("You can stop at any time.", "Можна будь-коли зупинити.")));
        format!("{}: {n}", t("Change prices", "Змінити ціни"))
    }

    fn agreed(&mut self, ask: Ask, shown: &[usize]) {
        let list = &self.offers.list.offers;
        let some = |want: &dyn Fn(&Offer) -> bool| -> VecDeque<(String, String)> {
            let all = shown.iter().filter_map(|&i| list.get(i));
            all.filter(|o| !o.deleted && want(o)).map(|o| (o.id.clone(), o.title.clone())).collect()
        };
        match ask {
            Ask::Delete(o) => self.delete_offer(o.id, true),
            Ask::Switch(on) => {
                let queue = some(&|o| o.on != on);
                self.start_run(Job::Switch(on), queue);
            }
            Ask::Prices { down, percent } => {
                if let Some(p) = percent_of(down, &percent) {
                    let queue = some(&|o| repriced(o, p).is_some_and(|(old, new)| old != new));
                    self.start_run(Job::Percent(p), queue);
                }
            }
            Ask::Differs { id, action, fields, new, .. } => {
                let path = self.offers.list.path.clone();
                self.save_offer(path, id, What::Price, &action, fields, new, false);
            }
            Ask::Report { .. } => {}
        }
    }
}

/// The typed percentage with its sign; no price may drop by all of it.
fn percent_of(down: bool, text: &str) -> Option<f64> {
    let p: f64 = offers::typed_price(text.trim().trim_end_matches('%'))?.parse().ok()?;
    let most = if down { 99.0 } else { 1000.0 };
    (p <= most).then_some(if down { -p } else { p })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages() {
        assert_eq!(percent_of(true, " 5% "), Some(-5.0));
        assert_eq!(percent_of(false, "7,5"), Some(7.5));
        for (down, bad) in [(true, "100"), (false, "1001"), (true, ""), (true, "-5"), (true, "0")] {
            assert_eq!(percent_of(down, bad), None, "{bad}");
        }
    }

    #[test]
    fn filters() {
        let o = Offer { id: "11".into(), title: "Меч".into(), note: "Kazzak".into(), on: true, ..Offer::default() };
        assert!(matches(&o, "kaz", Show::On) && matches(&o, "меч", Show::All) && matches(&o, "", Show::All));
        assert!(!matches(&o, "", Show::Off) && !matches(&o, "лук", Show::All));
        // What was just deleted is neither on nor off.
        let gone = Offer { on: false, deleted: true, ..o };
        assert!(matches(&gone, "", Show::All) && !matches(&gone, "", Show::Off));
    }

    #[test]
    fn sections_stay_known() {
        let s = |path: &str, count| Section { path: path.into(), name: path.into(), count };
        let all = with_known(vec![s("lots/1", 3)], &[s("lots/1", 0), s("lots/2", 7)]);
        assert_eq!(all, [s("lots/1", 3), s("lots/2", 0)]);
    }

    #[test]
    fn counting_words() {
        assert_eq!(count(1), "1 offer");
        assert_eq!(count(5), "5 offers");
        assert_eq!((takes(5, 1), takes(61, 1), takes(60, 3)), ("5 s".into(), "2 min".into(), "3 min".into()));
    }
}
