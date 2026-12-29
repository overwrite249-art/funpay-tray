//! The withdrawal dialog of the Finances page. FunPay checks everything and
//! returns a preview; only the button under that preview moves money.
use super::kit::{self, bold, c, regular};
use super::*;
use crate::withdraw::{Answer, Desk};

/// Wait this long after the last key before asking for the other sum.
const PAUSE: f64 = 0.4;

#[derive(Default)]
pub(super) struct Withdrawal {
    open: bool,
    desk: Option<Desk>,
    currency: usize,
    channel: usize,
    wallet: String,
    /// What leaves the balance and what arrives.
    sums: [String; 2],
    /// Which of the two was typed; the other one is calculated.
    typed: usize,
    bank: String,
    code: String,
    preview: Option<Answer>,
    error: String,
    /// Tickets of the outstanding requests: the form and the calculation.
    sent: Option<u32>,
    calc: Option<u32>,
    calc_at: Option<f64>,
}

type Fields = Vec<(String, String)>;

impl Withdrawal {
    fn fields(&self, preview: bool) -> Option<Fields> {
        let desk = self.desk.as_ref()?;
        let cur = desk.currencies.get(self.currency)?;
        let ch = cur.channels.get(self.channel)?;
        let mut f: Fields = desk.hidden.clone();
        let mut put = |k: &str, v: &str| f.push((k.to_owned(), v.to_owned()));
        put("currency_id", &cur.id);
        put("ext_currency_id", &ch.id);
        put("wallet", self.wallet.trim());
        put(["amount_int", "amount_ext"][self.typed], &self.sums[self.typed].replace(',', ".").replace([' ', '\u{a0}'], ""));
        put("preview", if preview { "1" } else { "" });
        put("twofactor_code", self.code.trim());
        if let Some((name, _)) = desk.banks.as_ref().filter(|_| ch.id == "fps") {
            put(name, &self.bank);
        }
        Some(f)
    }

    fn pick(&mut self, currency: usize, channel: Option<usize>) {
        let Some(cur) = self.desk.as_ref().and_then(|d| d.currencies.get(currency)) else { return };
        self.currency = currency;
        self.channel = channel.or_else(|| cur.channels.iter().position(|x| x.chosen)).unwrap_or(0);
        self.wallet = cur.channels.get(self.channel).and_then(|x| x.saved.first().cloned()).unwrap_or_default();
        self.sums = Default::default();
        self.error.clear();
    }
}

impl App {
    pub(super) fn open_withdrawal(&mut self) {
        self.cash = Withdrawal { open: true, ..Default::default() };
        tell(&FromUi::Desk);
    }

    pub(super) fn got_desk(&mut self, answer: Result<Option<Desk>, String>) {
        match answer {
            Ok(Some(d)) if !d.currencies.is_empty() => {
                self.cash.bank =
                    d.banks.as_ref().and_then(|b| b.1.iter().find(|o| !o.0.is_empty())).map(|o| o.0.clone()).unwrap_or_default();
                self.cash.desk = Some(d);
                self.cash.pick(0, None);
            }
            Ok(_) => {
                self.cash.error = t("There is nothing to withdraw right now.", "Зараз немає чого виводити.").into();
            }
            Err(e) => self.cash.error = e,
        }
    }

    pub(super) fn got_cash(&mut self, ctx: &egui::Context, ticket: u32, answer: Result<Answer, String>) {
        let w = &mut self.cash;
        if w.calc == Some(ticket) {
            w.calc = None;
            if let Ok(a) = answer {
                let sum = [&a.amount_int, &a.amount_ext][1 - w.typed].clone();
                w.sums[1 - w.typed] = sum;
            }
            return;
        }
        if w.sent != Some(ticket) {
            return;
        }
        w.sent = None;
        match answer {
            Err(e) => w.error = e,
            Ok(a) if !a.error.is_empty() => w.error = a.error,
            Ok(a) if a.done => {
                self.cash = Withdrawal::default();
                self.say(ctx, t("The withdrawal is on its way", "Виведення створено"));
                self.reload_money();
            }
            Ok(a) => {
                w.error.clear();
                w.preview = Some(a);
            }
        }
    }

    fn cash_request(&mut self, action: &str, preview: bool) -> Option<u32> {
        let fields = self.cash.fields(preview)?;
        let ticket = self.ticket(Page::Finances);
        tell(&FromUi::Cash { ticket, action: action.to_owned(), fields });
        Some(ticket)
    }

    pub(super) fn withdrawal(&mut self, ctx: &egui::Context) {
        if !self.cash.open {
            return;
        }
        let th = self.theme.clone();
        let now = ctx.input(|i| i.time);
        if let Some(at) = self.cash.calc_at {
            if now >= at {
                self.cash.calc_at = None;
                self.cash.calc = self.cash_request("withdraw/calc", true);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(at - now));
            }
        }
        let mut send = None;
        let m = egui::Modal::new(egui::Id::unique("withdraw")).frame(kit::dialog(&th)).show(ctx, |ui| {
            ui.set_width(430.0);
            kit::heading(ui, &th, t("Withdraw money", "Виведення коштів"));
            ui.add_space(6.0);
            if self.cash.desk.is_none() {
                if self.cash.error.is_empty() {
                    kit::spinner(ui, &th);
                }
            } else if self.cash.preview.is_some() {
                self.cash_preview(ui, &mut send);
            } else {
                self.cash_form(ui, now, &mut send);
            }
            if !self.cash.error.is_empty() {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(&self.cash.error).font(bold(13.0)).color(kit::bad(&th)));
            }
        });
        if let Some(preview) = send
            && self.cash.sent.is_none()
        {
            let action = self.cash.desk.as_ref().map(|d| d.action.clone()).unwrap_or_default();
            self.cash.error.clear();
            self.cash.sent = self.cash_request(&action, preview);
        }
        // Never lose sight of a request that may move money.
        if m.should_close() && self.cash.sent.is_none() {
            self.cash.open = false;
        }
    }

    fn cash_form(&mut self, ui: &mut Ui, now: f64, send: &mut Option<bool>) {
        let th = self.theme.clone();
        let w = &mut self.cash;
        let desk = w.desk.clone().unwrap_or_default();
        let (mut currency, mut channel) = (w.currency, w.channel);
        const WIDE: f32 = 230.0;
        if desk.currencies.len() > 1 {
            kit::row(ui, &th, t("From the balance in", "З балансу в"), |ui| {
                let name = &desk.currencies[currency].name;
                egui::ComboBox::from_id_salt("cash-currency").width(WIDE).selected_text(name).show_ui(ui, |ui| {
                    for (i, x) in desk.currencies.iter().enumerate() {
                        ui.selectable_value(&mut currency, i, &x.name);
                    }
                });
            });
        }
        let cur = &desk.currencies[w.currency];
        kit::row(ui, &th, t("Where to", "Куди"), |ui| {
            let name = cur.channels.get(channel).map_or("", |x| x.name.as_str());
            egui::ComboBox::from_id_salt("cash-channel").width(WIDE).height(320.0).selected_text(name).show_ui(ui, |ui| {
                for (i, x) in cur.channels.iter().enumerate() {
                    ui.selectable_value(&mut channel, i, &x.name);
                }
            });
        });
        if currency != w.currency {
            w.pick(currency, None);
            return;
        }
        if channel != w.channel {
            w.pick(currency, Some(channel));
        }
        let Some(ch) = cur.channels.get(w.channel) else { return };
        if !ch.fee.is_empty() {
            kit::muted(ui, &th, &ch.fee);
        }
        let mut changed = false;
        let name = if ch.wallet.is_empty() { t("Wallet or card", "Гаманець або картка") } else { &ch.wallet };
        kit::row(ui, &th, name, |ui| {
            changed |= kit::field(ui, &th, &mut w.wallet, "", WIDE - 30.0).changed();
            if !ch.saved.is_empty() {
                ui.menu_button("…", |ui| {
                    for s in &ch.saved {
                        if ui.button(s).clicked() {
                            w.wallet = s.clone();
                            changed = true;
                            ui.close();
                        }
                    }
                });
            }
        });
        if let Some((_, banks)) = desk.banks.as_ref().filter(|_| ch.id == "fps") {
            kit::row(ui, &th, t("Bank", "Банк"), |ui| {
                let name = banks.iter().find(|b| b.0 == w.bank).map_or("", |b| b.1.as_str());
                egui::ComboBox::from_id_salt("cash-bank").width(WIDE).selected_text(name).show_ui(ui, |ui| {
                    for (v, name) in banks {
                        ui.selectable_value(&mut w.bank, v.clone(), name);
                    }
                });
            });
        }
        let labels = [t("Amount", "Сума"), t("You receive", "Ви отримаєте")];
        for i in 0..2 {
            let unit = if i == 0 { &cur.unit } else { &ch.unit };
            kit::row(ui, &th, &format!("{}, {unit}", labels[i]), |ui| {
                if kit::field(ui, &th, &mut w.sums[i], "0", WIDE - 30.0).changed() {
                    w.typed = i;
                    w.sums[1 - i].clear();
                    changed = true;
                }
            });
        }
        if changed && !w.sums[w.typed].trim().is_empty() {
            w.calc_at = Some(now + PAUSE);
        }
        ui.add_space(8.0);
        let ready = w.sent.is_none() && !w.wallet.trim().is_empty() && !w.sums[w.typed].trim().is_empty();
        ui.horizontal(|ui| {
            ui.add_enabled_ui(ready, |ui| {
                if kit::button(ui, &th, t("Next", "Далі"), true).clicked() {
                    *send = Some(true);
                }
            });
            if kit::button(ui, &th, t("Cancel", "Скасувати"), false).clicked() {
                ui.close();
            }
            if w.sent.is_some() {
                kit::spinner(ui, &th);
            }
        });
    }

    fn cash_preview(&mut self, ui: &mut Ui, send: &mut Option<bool>) {
        let th = self.theme.clone();
        let w = &mut self.cash;
        let Some(p) = w.preview.clone() else { return };
        let channel = w.desk.as_ref().and_then(|d| d.currencies.get(w.currency)?.channels.get(w.channel)).cloned();
        let lines = [
            (t("Where to", "Куди"), channel.map(|x| x.name).unwrap_or_default()),
            (t("Wallet or card", "Гаманець або картка"), p.wallet),
            (t("Bank", "Банк"), p.bank),
            (t("Leaves the balance", "Спишеться з балансу"), p.amount_int),
            (t("You receive", "Ви отримаєте"), p.amount_ext),
        ];
        for (name, value) in lines.iter().filter(|l| !l.1.is_empty()) {
            kit::row(ui, &th, name, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(value).font(bold(14.0)).color(c(th.text))).wrap());
            });
        }
        if p.code {
            kit::row(ui, &th, t("Authenticator code", "Код автентифікатора"), |ui| {
                kit::field(ui, &th, &mut w.code, "000000", 120.0);
            });
        }
        ui.add_space(4.0);
        let note = t("Check the address: FunPay sends the money there.", "Перевірте реквізити: FunPay надішле кошти саме туди.");
        ui.label(egui::RichText::new(note).font(regular(13.0)).color(c(th.muted)));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let ready = w.sent.is_none() && (!p.code || !w.code.trim().is_empty());
            ui.add_enabled_ui(ready, |ui| {
                if kit::button(ui, &th, t("Withdraw", "Вивести"), true).clicked() {
                    *send = Some(false);
                }
            });
            ui.add_enabled_ui(w.sent.is_none(), |ui| {
                if kit::button(ui, &th, t("Back", "Назад"), false).clicked() {
                    w.preview = None;
                    w.error.clear();
                }
            });
            if w.sent.is_some() {
                kit::spinner(ui, &th);
            }
        });
    }
}
