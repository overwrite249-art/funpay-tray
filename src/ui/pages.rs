use super::kit::{self, Icon, bold, c, regular};
use super::*;
use crate::config::{Lang, Template};
use crate::theme::{Rgb, Talk};

/// `9240` seconds to `2 h 34 min`.
fn span(secs: i64) -> String {
    let m = (secs.max(0) + 59) / 60;
    let (h, m) = (m / 60, m % 60);
    let (hs, ms) = (t("h", "год"), t("min", "хв"));
    match (h, m) {
        (0, m) => format!("{m} {ms}"),
        (h, 0) => format!("{h} {hs}"),
        (h, m) => format!("{h} {hs} {m} {ms}"),
    }
}

impl App {
    // ---- raising ----

    pub(super) fn raise_page(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        if !self.raise_asked && self.conn == Conn::Online {
            self.raise_asked = true;
            if self.raise.is_empty() {
                self.raise_busy = true;
                tell(&FromUi::RefreshLots);
            }
        }
        scroll_page(ui, "raise", |ui| {
            kit::heading(ui, &th, t("Raise offers", "Підняття пропозицій"));
            ui.add_space(6.0);
            kit::check(
                ui,
                &th,
                &mut self.cfg.auto_raise,
                t("Raise my offers automatically", "Піднімати мої пропозиції автоматично"),
                t(
                    "They go back to the top as soon as FunPay allows it, also while this window is closed.",
                    "Вони повертаються нагору, щойно FunPay дозволяє, навіть коли це вікно закрите.",
                ),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!self.raise_busy && !self.raise.is_empty(), |ui| {
                    if kit::button(ui, &th, t("Raise now", "Підняти зараз"), true).clicked() {
                        self.raise_busy = true;
                        tell(&FromUi::RaiseNow);
                    }
                });
                ui.add_enabled_ui(!self.raise_busy, |ui| {
                    if kit::button(ui, &th, t("Reload my offers", "Оновити список"), false).clicked() {
                        self.raise_busy = true;
                        tell(&FromUi::RefreshLots);
                    }
                });
                if self.raise_busy {
                    kit::spinner(ui, &th);
                }
            });
            if let Some(e) = &self.raise_error {
                ui.label(egui::RichText::new(e).color(kit::bad(&th)));
            }
            if self.raise.is_empty() {
                if !self.raise_busy && self.raise_error.is_none() {
                    ui.add_space(8.0);
                    kit::muted(
                        ui,
                        &th,
                        t("You have no offers that can be raised.", "У вас немає пропозицій, які можна підняти."),
                    );
                }
                return;
            }
            let now = now_unix();
            for g in self.raise.clone() {
                kit::section(ui, &th, "", |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&g.game).font(bold(14.5)).color(c(th.text)));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (when, color) = match g.next_at {
                                Some(at) if at > now => {
                                    (format!("{} {}", t("again in", "знову через"), span(at - now)), th.muted)
                                }
                                _ => (t("can be raised", "можна підняти").to_owned(), th.accent),
                            };
                            ui.label(egui::RichText::new(when).size(14.0).color(c(color)));
                        });
                    });
                    if !g.last.is_empty() {
                        kit::muted(ui, &th, &g.last);
                    }
                    for (id, name) in &g.nodes {
                        let mut on = !self.cfg.raise_skip.contains(id);
                        if kit::check(ui, &th, &mut on, name, "").changed() {
                            if on {
                                self.cfg.raise_skip.retain(|x| x != id);
                            } else {
                                self.cfg.raise_skip.push(*id);
                            }
                        }
                    }
                });
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(20));
        });
    }

    // ---- themes ----

    pub(super) fn themes_page(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        scroll_page(ui, "themes", |ui| {
            kit::heading(ui, &th, t("Themes", "Теми"));
            ui.add_space(6.0);
            let all: Vec<Theme> = Theme::presets().into_iter().chain(self.cfg.themes.iter().cloned()).collect();
            let gap = 12.0;
            let cols = ((ui.available_width() + gap) / (164.0 + gap)).floor().max(1.0);
            let w = (ui.available_width() - gap * (cols - 1.0)) / cols;
            for row in all.chunks(cols as usize) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for item in row {
                        if theme_card(ui, &th, item, item.name == self.cfg.theme, w).clicked() {
                            self.cfg.theme = item.name.clone();
                        }
                    }
                });
                ui.add_space(2.0);
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if kit::button(ui, &th, t("New theme", "Нова тема"), false).clicked() {
                    let mut new = (*th).clone();
                    new.name = self.free_name(t("My theme", "Моя тема"));
                    self.cfg.theme = new.name.clone();
                    self.cfg.themes.push(new);
                }
                if kit::button(ui, &th, t("Copy theme code", "Копіювати код теми"), false).clicked() {
                    ui.ctx().copy_text(th.to_code());
                    self.say(
                        &ui.ctx().clone(),
                        t("Theme code copied. Send it to a friend", "Код теми скопійовано. Надішліть його другу"),
                    );
                }
                let paste = kit::button(ui, &th, t("Paste theme code", "Вставити код теми"), false);
                if paste.clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("await-theme"), true));
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                }
                self.take_pasted_theme(ui.ctx());
            });
            if self.theme_code_error {
                let text = t("The clipboard doesn't hold a theme code.", "У буфері обміну немає коду теми.");
                ui.label(egui::RichText::new(text).color(kit::bad(&th)));
            }
            self.theme_editor(ui);
        });
    }

    fn take_pasted_theme(&mut self, ctx: &egui::Context) {
        let id = egui::Id::unique("await-theme");
        if !ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
            return;
        }
        let pasted =
            ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Paste(s) = e { Some(s.clone()) } else { None }));
        let Some(text) = pasted else { return };
        ctx.data_mut(|d| d.insert_temp(id, false));
        match Theme::from_code(&text) {
            Some(mut new) => {
                new.name = self.free_name(&new.name);
                // Someone else's picture path means nothing here.
                new.picture.clear();
                self.cfg.theme = new.name.clone();
                self.cfg.themes.push(new);
                self.theme_code_error = false;
            }
            None => self.theme_code_error = true,
        }
    }

    fn theme_editor(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let mut e = (*th).clone();
        let own = !Theme::is_preset(&th.name);
        let title = if own { String::new() } else { format!("{}: {}", t("Adjust", "Налаштувати"), th.label()) };
        kit::section(ui, &th, &title, |ui| {
            if own {
                ui.horizontal(|ui| {
                    // Typing a taken or empty name must not fight the user, so apply it on leaving the field.
                    let id = egui::Id::unique(("theme-name", &th.name));
                    let mut name = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| th.name.clone());
                    let r = kit::field(ui, &th, &mut name, t("Name", "Назва"), 200.0);
                    if r.lost_focus() {
                        ui.data_mut(|d| d.remove::<String>(id));
                        e.name = name;
                    } else if r.changed() {
                        ui.data_mut(|d| d.insert_temp(id, name));
                    }
                    if kit::button(ui, &th, t("Delete this theme", "Видалити тему"), false).clicked() {
                        self.cfg.themes.retain(|x| x.name != th.name);
                        self.cfg.theme = Theme::default().name;
                    }
                });
            } else {
                kit::muted(
                    ui,
                    &th,
                    t("Your changes go into a copy; the original stays.", "Зміни потраплять у копію, оригінал залишиться."),
                );
            }
            ui.add_space(4.0);
            egui::Grid::new("colors").num_columns(6).spacing(vec2(10.0, 7.0)).min_col_width(0.0).show(ui, |ui| {
                let list: [(&str, &mut Rgb); 11] = [
                    (t("Accent: unread, paid, buttons", "Акцент: нове, оплата, кнопки"), &mut e.accent),
                    (t("Text", "Текст"), &mut e.text),
                    (t("Quiet text", "Другорядний текст"), &mut e.muted),
                    (t("Background", "Тло"), &mut e.panel),
                    (t("Top bar and fields", "Верхня панель і поля"), &mut e.base),
                    (t("Buttons, chosen row", "Кнопки, вибраний рядок"), &mut e.raised),
                    (t("Lines", "Лінії"), &mut e.line),
                    (t("My messages", "Мої повідомлення"), &mut e.mine),
                    (t("Their bubbles", "Чужі бульбашки"), &mut e.theirs),
                    (t("Chat background, top", "Тло чату, верх"), &mut e.wall_top),
                    (t("Chat background, bottom", "Тло чату, низ"), &mut e.wall_bottom),
                ];
                for (i, (label, v)) in list.into_iter().enumerate() {
                    let mut rgb = [v.0, v.1, v.2];
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        *v = Rgb(rgb[0], rgb[1], rgb[2]);
                    }
                    ui.label(egui::RichText::new(label).size(14.0).color(c(th.text)));
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
            if e.text.contrast(e.panel) < 4.0 || e.text.contrast(e.mine) < 4.0 || e.text.contrast(e.theirs) < 4.0 {
                let text = t("Text will be hard to read on these colors.", "На таких кольорах текст буде важко читати.");
                ui.label(egui::RichText::new(text).color(kit::bad(&th)));
            }
            ui.add_space(6.0);
            let percent = |v: f64, _: std::ops::RangeInclusive<usize>| format!("{:.0}%", v * 100.0);
            kit::row(ui, &th, t("Messages", "Повідомлення"), |ui| {
                let items = [
                    (Talk::Site, t("Like the site", "Як на сайті")),
                    (Talk::Log, t("Columns", "Колонки")),
                    (Talk::Bubbles, t("Bubbles", "Бульбашки")),
                ];
                kit::choices(ui, &th, &mut e.talk, &items);
            });
            kit::row(ui, &th, t("Corners", "Кути"), |ui| {
                ui.add(egui::Slider::new(&mut e.radius, 0.0..=24.0).integer());
            });
            kit::row(ui, &th, t("Interface size", "Розмір інтерфейсу"), |ui| {
                // Applied on release: resizing under a held slider makes it jump.
                let id = egui::Id::unique("scale");
                let mut v = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(e.scale);
                let r = ui.add(egui::Slider::new(&mut v, 0.8..=1.5).step_by(0.05).custom_formatter(percent));
                if r.dragged() {
                    ui.data_mut(|d| d.insert_temp(id, v));
                } else {
                    ui.data_mut(|d| d.remove::<f32>(id));
                    e.scale = v;
                }
            });
            kit::row(ui, &th, t("Chat pattern", "Візерунок чату"), |ui| {
                let names = [t("None", "Немає"), t("Dots", "Крапки"), t("Grid", "Сітка"), t("Waves", "Хвилі"), t("Rain", "Дощ")];
                egui::ComboBox::from_id_salt("pattern").selected_text(names[e.pattern as usize]).show_ui(ui, |ui| {
                    for (p, n) in Pattern::ALL.into_iter().zip(names) {
                        ui.selectable_value(&mut e.pattern, p, n);
                    }
                });
                if e.pattern != Pattern::None {
                    ui.add(egui::Slider::new(&mut e.pattern_strength, 0.0..=1.0).custom_formatter(percent));
                }
            });
            kit::row(ui, &th, t("Chat picture", "Зображення в чаті"), |ui| {
                if kit::button(ui, &th, t("Choose a file…", "Обрати файл…"), false).clicked() {
                    self.pick(Pick::Picture);
                }
                if !e.picture.is_empty() {
                    ui.add(egui::Slider::new(&mut e.picture_dim, 0.0..=1.0).custom_formatter(percent))
                        .on_hover_text(t("How much to dim it", "Наскільки приглушити"));
                    if kit::icon_button(ui, &th, Icon::Close, t("Remove", "Прибрати")).clicked() {
                        e.picture.clear();
                    }
                }
            });
            ui.add_space(4.0);
            kit::check(ui, &th, &mut e.round, t("Round pictures of people", "Круглі аватари"), "");
            kit::check(ui, &th, &mut e.bevel, t("Raised edges, like old software", "Об'ємні краї, як у старих програмах"), "");
            kit::check(ui, &th, &mut e.mono, t("Monospace font", "Моноширинний шрифт"), "");
        });
        // Skip if the active theme was switched or deleted in this same frame.
        if e != *th && self.cfg.theme == th.name {
            self.edit_theme(|slot| {
                let keep = slot.name.clone();
                *slot = e;
                if !own {
                    slot.name = keep;
                }
            });
        }
    }

    // ---- settings ----

    pub(super) fn settings_page(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        scroll_page(ui, "settings", |ui| {
            kit::heading(ui, &th, t("Settings", "Налаштування"));
            ui.add_space(6.0);
            kit::check(
                ui,
                &th,
                &mut self.cfg.stay_online,
                t("Stay online while the PC is on", "Бути онлайн, поки ПК увімкнено"),
                t(
                    "Starts with Windows, hidden in the tray. FunPay shows you as online while the app runs.",
                    "Запускається разом із Windows, прихований у треї. Поки застосунок працює, FunPay показує вас онлайн.",
                ),
            );
            kit::check(
                ui,
                &th,
                &mut self.cfg.hotkey,
                t("Open the window with Ctrl+Alt+F from anywhere", "Відкривати вікно клавішами Ctrl+Alt+F звідусіль"),
                "",
            );
            kit::check(
                ui,
                &th,
                &mut self.cfg.ranks,
                t("Color buyers by their number of orders", "Фарбувати покупців за кількістю замовлень"),
                "",
            );
            ui.horizontal(|ui| {
                ui.add_space(26.0);
                ui.spacing_mut().item_spacing.x = 16.0;
                for (n, text) in [(1, t("1 order", "1 замовлення")), (2, "2–4"), (5, "5–9"), (10, "10+")] {
                    let color = self.theme.rank(n).unwrap_or(th.text);
                    ui.label(egui::RichText::new(text).font(bold(14.0)).color(c(color)));
                }
            });
            ui.add_space(6.0);
            kit::row(ui, &th, t("Look for messages every", "Шукати повідомлення кожні"), |ui| {
                let unit = t(" s", " с");
                ui.add(egui::Slider::new(&mut self.cfg.poll_secs, 2.0..=30.0).integer().suffix(unit));
            });
            kit::row(ui, &th, t("Language", "Мова"), |ui| {
                let mut lang = self.cfg.lang;
                let items = [
                    (Lang::Ukrainian, "Українська"),
                    (Lang::English, "English"),
                    (Lang::Auto, t("As in Windows", "Як у Windows")),
                ];
                if kit::choices(ui, &th, &mut lang, &items) {
                    self.cfg.lang = lang;
                    self.cfg.apply_lang();
                }
            });
            kit::check(
                ui,
                &th,
                &mut self.cfg.translate_site,
                t("Ask FunPay for this language too", "Отримувати цією мовою і дані з FunPay"),
                t(
                    "Translates game names, statuses and FunPay's own messages. Changes the language of your account on the site.",
                    "Перекладає назви ігор, статуси та повідомлення самого FunPay. Змінює мову вашого акаунта на сайті.",
                ),
            );
            self.alert_settings(ui);
            self.auto_settings(ui);
            self.template_settings(ui);
            self.update_settings(ui);
            self.account_settings(ui);
        });
    }

    fn alert_settings(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        kit::section(
            ui,
            &th,
            t("When a message comes and I'm not in the app", "Коли приходить повідомлення, а я не в застосунку"),
            |ui| {
                kit::check(ui, &th, &mut self.cfg.notify, t("Show a Windows notification", "Показати сповіщення Windows"), "");
                kit::check(
                    ui,
                    &th,
                    &mut self.cfg.notify_text,
                    t("Include the message text", "Показувати текст повідомлення"),
                    "",
                );
                kit::row(ui, &th, t("Sound", "Звук"), |ui| {
                    let before = self.cfg.sound.clone();
                    let known = crate::sound::BUILT_IN.iter().find(|b| b.0 == before);
                    let label = known.map_or_else(
                        || {
                            std::path::Path::new(&before)
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default()
                        },
                        |b| t(b.1, b.2).to_owned(),
                    );
                    egui::ComboBox::from_id_salt("sound").width(150.0).selected_text(label).show_ui(ui, |ui| {
                        for (key, en, uk) in crate::sound::BUILT_IN {
                            ui.selectable_value(&mut self.cfg.sound, key.to_owned(), t(en, uk));
                        }
                        if ui
                            .selectable_label(known.is_none(), t("Your file (.wav, .mp3)…", "Власний файл (.wav, .mp3)…"))
                            .clicked()
                        {
                            self.pick(Pick::Sound);
                        }
                    });
                    let play = kit::icon_button(ui, &th, Icon::Play, t("Play", "Відтворити")).clicked();
                    if play || self.cfg.sound != before {
                        self.flush_cfg();
                        tell(&FromUi::PlaySound);
                    }
                });
                kit::row(ui, &th, t("Sound for a new order", "Звук нового замовлення"), |ui| {
                    let label = crate::sound::BUILT_IN
                        .iter()
                        .find(|b| b.0 == self.cfg.order_sound)
                        .map_or(t("The same", "Такий самий"), |b| t(b.1, b.2));
                    egui::ComboBox::from_id_salt("order-sound").width(150.0).selected_text(label).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.cfg.order_sound, String::new(), t("The same", "Такий самий"));
                        for (key, en, uk) in crate::sound::BUILT_IN {
                            ui.selectable_value(&mut self.cfg.order_sound, key.to_owned(), t(en, uk));
                        }
                    });
                });
                kit::row(ui, &th, t("Volume", "Гучність"), |ui| {
                    let r = ui.add(
                        egui::Slider::new(&mut self.cfg.volume, 0.0..=1.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    );
                    if r.drag_stopped() {
                        self.flush_cfg();
                        tell(&FromUi::PlaySound);
                    }
                });
                kit::row(ui, &th, t("Remind if I haven't read it", "Нагадати, якщо не прочитано"), |ui| {
                    let (never, min) = (t("Never", "Ніколи"), t("min", "хв"));
                    let names = [1, 5, 15, 30].map(|n| format!("{n} {min}"));
                    let items = [
                        (0, never),
                        (1, names[0].as_str()),
                        (5, names[1].as_str()),
                        (15, names[2].as_str()),
                        (30, names[3].as_str()),
                    ];
                    kit::choices(ui, &th, &mut self.cfg.remind_min, &items);
                });
                ui.horizontal(|ui| {
                    kit::check(ui, &th, &mut self.cfg.quiet, t("Quiet hours, no sound", "Тихі години, без звуку"), "");
                });
                if self.cfg.quiet {
                    kit::row(ui, &th, t("From and until", "Від і до"), |ui| {
                        ui.spacing_mut().slider_width = 110.0;
                        for hour in [&mut self.cfg.quiet_hours.0, &mut self.cfg.quiet_hours.1] {
                            ui.add(egui::Slider::new(hour, 0..=23).custom_formatter(|v, _| format!("{v:.0}:00")));
                            ui.add_space(8.0);
                        }
                    });
                }
                ui.add_space(2.0);
                if kit::button(ui, &th, t("Try it", "Перевірити"), false).clicked() {
                    self.flush_cfg();
                    tell(&FromUi::TestAlert);
                }
            },
        );
    }

    fn auto_settings(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        kit::section(ui, &th, t("Messages the app sends by itself", "Автоматичні повідомлення"), |ui| {
            kit::muted(
                ui,
                &th,
                t(
                    "Sent in your name while the app runs. The chat stays unread for you. {name} is the buyer, {order} the order number, {item} the item.",
                    "Надсилаються від вашого імені, поки застосунок працює. Чат лишається для вас непрочитаним. {name}: ім'я покупця, {order}: номер замовлення, {item}: товар.",
                ),
            );
            for (auto, label, note) in [
                (
                    &mut self.cfg.greet,
                    t("When someone writes for the first time", "Коли хтось пише вперше"),
                    t("Each person gets it only once.", "Кожна людина отримає його лише раз."),
                ),
                (&mut self.cfg.on_paid, t("When an order is paid", "Коли оплатили замовлення"), ""),
                (&mut self.cfg.on_done, t("When the buyer confirms the order", "Коли покупець підтвердив замовлення"), ""),
            ] {
                kit::check(ui, &th, &mut auto.on, label, note);
                if auto.on {
                    ui.horizontal(|ui| {
                        ui.add_space(28.0);
                        let w = ui.available_width() - 40.0;
                        ui.push_id(label, |ui| kit::field(ui, &th, &mut auto.text, t("Text", "Текст"), w));
                    });
                }
            }
            if self.cfg.on_done.on {
                ui.horizontal(|ui| {
                    ui.add_space(28.0);
                    kit::muted(
                        ui,
                        &th,
                        t(
                            "Buyers who already left you a review get this instead. Leave it empty to send them nothing.",
                            "Хто вже залишав вам відгук, отримає натомість це. Порожнє поле: нічого не надсилати.",
                        ),
                    );
                });
                ui.horizontal(|ui| {
                    ui.add_space(28.0);
                    let w = ui.available_width() - 40.0;
                    let hint = t("Nothing is sent", "Нічого не надсилається");
                    ui.push_id("reviewed", |ui| kit::field(ui, &th, &mut self.cfg.on_done_reviewed, hint, w));
                });
            }
        });
    }

    fn update_settings(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        kit::section(ui, &th, t("Updates", "Оновлення"), |ui| {
            kit::check(
                ui,
                &th,
                &mut self.cfg.auto_update,
                t("Update by itself", "Оновлювати автоматично"),
                t(
                    "Looks for a new version on GitHub every 6 hours and installs it while this window is closed.",
                    "Шукає нову версію на GitHub кожні 6 годин і встановлює її, поки це вікно закрите.",
                ),
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let busy = matches!(self.update, Update::Checking | Update::Loading(_));
                ui.add_enabled_ui(!busy, |ui| {
                    if matches!(self.update, Update::Ready(_)) {
                        if kit::button(ui, &th, t("Update now", "Оновити зараз"), true).clicked() {
                            self.flush_cfg();
                            tell(&FromUi::InstallUpdate);
                        }
                    } else if kit::button(ui, &th, t("Check now", "Перевірити зараз"), false).clicked() {
                        self.update = Update::Checking;
                        tell(&FromUi::CheckUpdate);
                    }
                });
                let mine = env!("CARGO_PKG_VERSION");
                let text = match &self.update {
                    Update::Idle => format!("{} {mine}", t("You have version", "У вас версія")),
                    Update::Checking => t("Checking…", "Перевіряємо…").to_owned(),
                    Update::Latest => format!("{} {mine}", t("You have the latest version,", "У вас найновіша версія,")),
                    Update::Loading(v) => format!("{} {v}…", t("Downloading", "Завантажуємо")),
                    Update::Ready(v) => format!("{} {v}", t("Ready to install:", "Готова до встановлення:")),
                    Update::Failed(why) => format!("{}: {why}", t("Couldn't update", "Не вдалося оновити")),
                };
                kit::muted(ui, &th, &text);
            });
        });
    }

    fn template_settings(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        kit::section(ui, &th, t("Message templates", "Шаблони повідомлень"), |ui| {
            kit::muted(
                ui,
                &th,
                t(
                    "Shown above the message field. {name} becomes the other person's name, {me} becomes yours.",
                    "Показуються над полем повідомлення. {name} стане ім'ям співрозмовника, {me} вашим.",
                ),
            );
            let mut gone = None;
            for (i, tpl) in self.cfg.templates.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.push_id(i, |ui| {
                        kit::field(ui, &th, &mut tpl.name, t("Name", "Назва"), 110.0);
                        let w = ui.available_width() - 54.0;
                        kit::field(ui, &th, &mut tpl.text, t("Text", "Текст"), w);
                        if kit::icon_button(ui, &th, Icon::Close, t("Delete", "Видалити")).clicked() {
                            gone = Some(i);
                        }
                    });
                });
            }
            if let Some(i) = gone {
                self.cfg.templates.remove(i);
            }
            if kit::button(ui, &th, t("Add a template", "Додати шаблон"), false).clicked() {
                self.cfg.templates.push(Template { name: String::new(), text: String::new() });
            }
        });
    }

    fn account_settings(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        let name = if self.me.name.is_empty() { t("Account", "Акаунт").to_owned() } else { self.me.name.clone() };
        kit::section(ui, &th, &name, |ui| {
            kit::muted(
                ui,
                &th,
                t(
                    "The key is stored encrypted for your Windows user and is sent only to funpay.com.",
                    "Ключ зберігається зашифрованим для вашого користувача Windows і надсилається лише на funpay.com.",
                ),
            );
            if matches!(self.conn, Conn::BadKey | Conn::Blocked) {
                self.key_form(ui, 420.0);
            }
            if kit::button(ui, &th, t("Sign out", "Вийти з акаунта"), false).clicked() {
                tell(&FromUi::Logout);
            }
            ui.add_space(10.0);
            let about = format!(
                "FunPay Tray {}. {}",
                env!("CARGO_PKG_VERSION"),
                t("Unofficial, not made by FunPay.", "Неофіційний застосунок, не від FunPay."),
            );
            kit::muted(ui, &th, &about);
        });
    }

    // ---- sign-in ----

    fn key_form(&mut self, ui: &mut Ui, width: f32) {
        let th = self.theme.clone();
        ui.horizontal(|ui| {
            let edit = egui::TextEdit::singleline(&mut self.key_input)
                .password(!self.key_visible)
                .hint_text(egui::RichText::new("golden_key").color(c(th.muted)))
                .font(regular(14.0))
                .margin(vec2(10.0, 7.0))
                .desired_width(width - 160.0);
            let r = ui.add(edit);
            kit::edit_menu(&r);
            kit::bevel(ui.painter(), r.rect, &th, false);
            // Checked before taking the focus back below, which would hide it.
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            // Ready for Ctrl+V without a click first.
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            if kit::button(ui, &th, t("Paste", "Вставити"), false).clicked() {
                self.key_input.clear();
                kit::paste_into(ui.ctx(), r.id);
            }
            let ready = self.key_input.trim().len() >= 8;
            ui.add_enabled_ui(ready, |ui| {
                let go = kit::button(ui, &th, t("Sign in", "Увійти"), true).clicked();
                if (go || enter) && ready {
                    tell(&FromUi::Login(std::mem::take(&mut self.key_input)));
                }
            });
        });
        kit::check(ui, &th, &mut self.key_visible, t("Show the key", "Показати ключ"), "");
    }

    pub(super) fn login_page(&mut self, ui: &mut Ui) {
        let th = self.theme.clone();
        ui.painter().rect_filled(ui.max_rect(), CornerRadius::ZERO, c(th.panel));
        egui::Frame::NONE.inner_margin(egui::Margin { left: 44, right: 24, top: 40, bottom: 20 }).show(ui, |ui| {
            ui.set_max_width(520.0);
            ui.label(egui::RichText::new(t("Connect your FunPay account", "Підключіть акаунт FunPay")).font(bold(24.0)).color(c(th.text)));
            ui.add(
                egui::Label::new(
                    egui::RichText::new(t(
                        "FunPay has no sign-in for apps, so this one uses the key your browser already has.",
                        "FunPay не має входу для застосунків, тому потрібен ключ, який уже є у вашому браузері.",
                    ))
                    .size(14.5)
                    .color(c(th.muted)),
                )
                .wrap(),
            );
            ui.add_space(12.0);
            for (i, step) in [
                t("Sign in to funpay.com in your browser.", "Увійдіть на funpay.com у браузері."),
                t(
                    "Press F12 and open Application, then Cookies, then funpay.com. In Firefox it's under Storage.",
                    "Натисніть F12 і відкрийте Application, далі Cookies, далі funpay.com. У Firefox це в Storage.",
                ),
                t("Copy the value of golden_key and paste it here.", "Скопіюйте значення golden_key і вставте сюди."),
            ]
            .into_iter()
            .enumerate()
            {
                ui.horizontal_top(|ui| {
                    ui.label(egui::RichText::new(format!("{}.", i + 1)).font(bold(14.5)).color(c(th.text)));
                    ui.add(egui::Label::new(egui::RichText::new(step).size(14.5).color(c(th.text))).wrap());
                });
            }
            ui.add_space(10.0);
            let problem = match self.conn {
                Conn::BadKey => t("FunPay didn't accept this key. Copy it again while you're signed in.", "FunPay не прийняв цей ключ. Скопіюйте його ще раз, поки ви в акаунті."),
                Conn::Blocked => t("FunPay reports this account as blocked.", "FunPay повідомляє, що акаунт заблоковано."),
                _ => "",
            };
            if !problem.is_empty() {
                ui.label(egui::RichText::new(problem).font(bold(14.0)).color(kit::bad(&th)));
            }
            self.key_form(ui, 440.0);
            ui.add_space(8.0);
            kit::muted(
                ui,
                &th,
                t(
                    "The key opens your account like a password. Never send it to anyone. Here it's stored encrypted and goes only to funpay.com.",
                    "Ключ відкриває акаунт, як пароль. Нікому його не надсилайте. Тут він зберігається зашифрованим і йде лише на funpay.com.",
                ),
            );
            ui.add_space(4.0);
            if kit::button(ui, &th, t("Open funpay.com", "Відкрити funpay.com"), false).clicked() {
                platform::open_url("https://funpay.com/");
            }
        });
    }
}

/// A theme as a tiny picture of the app.
fn theme_card(ui: &mut Ui, th: &Theme, item: &Theme, on: bool, w: f32) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(w, 118.0), Sense::click());
    let p = ui.painter();
    let view = Rect::from_min_size(rect.min, vec2(w, 92.0));
    let bar = |x: f32, y: f32, bw: f32, bh: f32, color: Rgb| {
        p.rect_filled(Rect::from_min_size(view.min + vec2(x, y), vec2(bw, bh)), CornerRadius::ZERO, c(color));
    };
    let split = (w * 0.36).round();
    bar(0.0, 0.0, w, 92.0, item.panel);
    kit::gradient(p, Rect::from_min_max(view.min + vec2(split, 13.0), view.max), c(item.wall_top), c(item.wall_bottom));
    bar(0.0, 0.0, w, 13.0, item.base);
    bar(6.0, 5.0, 16.0, 3.0, item.text);
    bar(28.0, 5.0, 14.0, 3.0, item.muted);
    bar(split, 13.0, 1.0, 79.0, item.line);
    for i in 0..4 {
        let y = 13.0 + i as f32 * 20.0;
        if i == 0 {
            bar(0.0, y, split, 20.0, item.raised);
        }
        let slot = Rect::from_min_size(view.min + vec2(5.0, y + 4.0), Vec2::splat(12.0));
        let rank = item.rank([2, 0, 10, 1][i]).unwrap_or(item.line);
        let r = if item.round { 6.0 } else { item.radius.min(3.0) };
        p.rect(
            slot,
            CornerRadius::same(r as u8),
            c(item.raised.mix(item.text, 0.08)),
            Stroke::new(1.0, c(rank)),
            StrokeKind::Inside,
        );
        bar(22.0, y + 5.0, split * 0.32, 3.0, if rank == item.line { item.text } else { rank });
        bar(22.0, y + 12.0, split - 30.0, 2.0, item.muted);
    }
    let room = w - split;
    if item.talk == Talk::Bubbles {
        let bubble = |x: f32, y: f32, bw: f32, fill: Rgb| {
            let b = Rect::from_min_size(view.min + vec2(split + x, y), vec2(bw, 16.0));
            let r = CornerRadius::same(item.radius.min(8.0) as u8);
            p.rect(b, r, c(fill), Stroke::new(1.0, c(item.line)), StrokeKind::Inside);
            p.rect_filled(Rect::from_min_size(b.min + vec2(6.0, 7.0), vec2(bw - 12.0, 2.5)), CornerRadius::ZERO, c(item.text));
        };
        bubble(6.0, 21.0, room * 0.56, item.theirs);
        bubble(room * 0.36 - 6.0, 42.0, room * 0.64, item.mine);
    } else {
        for (i, (mine, len)) in [(false, 0.5), (true, 0.62), (false, 0.4), (false, 0.55)].into_iter().enumerate() {
            let y = 20.0 + i as f32 * 12.0;
            if mine {
                bar(split + 1.0, y - 3.0, room - 1.0, 12.0, item.mine);
            }
            bar(split + 6.0, y + 1.0, room * 0.16, 2.5, if mine { item.muted } else { item.rank(2).unwrap_or(item.text) });
            bar(split + 10.0 + room * 0.18, y + 1.0, room * len, 2.5, item.text);
        }
    }
    bar(split + 6.0, 80.0, room * 0.4, 2.5, item.muted);
    bar(w - 24.0, 76.0, 18.0, 10.0, item.accent);
    let (width, edge) = if on {
        (2.0, th.accent)
    } else if r.hovered() || r.has_focus() {
        (1.0, th.text)
    } else {
        (1.0, th.line)
    };
    p.rect_stroke(view, CornerRadius::ZERO, Stroke::new(width, c(edge)), StrokeKind::Outside);
    let font = if on { bold(14.0) } else { regular(14.0) };
    let g = kit::one_line(p, item.label(), font, c(th.text), w);
    p.galley(pos2(rect.left(), view.bottom() + 5.0), g, c(th.text));
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &item.name));
    r
}

#[cfg(test)]
mod tests {
    #[test]
    fn spans() {
        assert_eq!(super::span(9240), "2 h 34 min");
        assert_eq!(super::span(7200), "2 h");
        assert_eq!(super::span(10), "1 min");
    }
}
