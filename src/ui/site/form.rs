//! Forms of a page: what was typed, what is sent, and the fields themselves.
use super::*;

const WIDTH: f32 = 560.0;
/// Lists longer than this get a search field.
const MANY: usize = 12;

/// The state of one field.
#[derive(Clone, Default)]
pub(super) struct Typed {
    /// The text, the chosen value, or the numbers of pictures with commas.
    pub text: String,
    pub on: bool,
    /// The request a picture is uploaded with, and its file.
    pub upload: Option<(u32, String)>,
    /// Pictures uploaded from here: their numbers and files.
    pub pictures: Vec<(String, String)>,
}

/// A form with what the user has entered.
#[derive(Default)]
pub(super) struct Filled {
    pub fields: Vec<Typed>,
    pub errors: Vec<(String, String)>,
    pub error: String,
    /// The request it was sent with.
    pub sent: Option<u32>,
}

impl Filled {
    pub fn new(form: &Form) -> Self {
        let typed = |f: &Field| {
            let text = match &f.kind {
                // Like in a browser, a list always has something chosen.
                FieldKind::Choice(list) if !list.iter().any(|o| o.0 == f.value) => {
                    list.first().map(|o| o.0.clone()).unwrap_or_default()
                }
                _ => f.value.clone(),
            };
            Typed { text, on: f.on, ..Typed::default() }
        };
        Self { fields: form.fields.iter().map(typed).collect(), ..Self::default() }
    }

    fn fits(&self, form: &Form) -> bool {
        self.fields.len() == form.fields.len()
    }

    pub fn forget_secrets(&mut self, form: &Form) {
        for (f, typed) in form.fields.iter().zip(&mut self.fields) {
            if f.kind == FieldKind::Secret {
                typed.text.clear();
            }
        }
    }

    /// What FunPay said about a field.
    fn fault(&self, name: &str) -> Option<&str> {
        self.errors.iter().find(|e| same_field(&e.0, name)).map(|e| e.1.as_str())
    }
}

/// FunPay names `fields[price]` just `price` in its answers.
fn same_field(said: &str, name: &str) -> bool {
    !said.is_empty() && (said == name || said == name.trim_end_matches("[]") || name.contains(&format!("[{said}]")))
}

/// What a field would send now.
fn value<'a>(f: &'a Field, typed: &'a Typed) -> &'a str {
    match f.kind {
        FieldKind::Check if !typed.on => "",
        FieldKind::Check if f.value.is_empty() => "1",
        FieldKind::Check => &f.value,
        _ => &typed.text,
    }
}

/// Whether a field is shown and sent: the one it depends on must be, too, and
/// have a fitting value.
fn in_play(form: &Form, filled: &Filled, i: usize, deep: u8) -> bool {
    let Some((name, values)) = &form.fields[i].needs else { return true };
    let others: Vec<usize> = (0..form.fields.len()).filter(|&j| j != i && form.fields[j].name == *name).collect();
    // Better one field too many than one that can never be reached.
    others.is_empty()
        || deep > 0
            && others.iter().any(|&j| {
                let now = value(&form.fields[j], &filled.fields[j]);
                values.iter().any(|v| v == now) && in_play(form, filled, j, deep - 1)
            })
}

fn shown<'a>(form: &'a Form, filled: &'a Filled) -> impl Iterator<Item = usize> + 'a {
    (0..form.fields.len()).filter(|&i| in_play(form, filled, i, 8))
}

/// Everything a browser would send for this form.
pub(super) fn answers(form: &Form, filled: &Filled, pressed: Option<&Button>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = shown(form, filled)
        .map(|i| (&form.fields[i], &filled.fields[i]))
        .filter(|(f, typed)| !f.name.is_empty() && (f.kind != FieldKind::Check || typed.on))
        .map(|(f, typed)| (f.name.clone(), value(f, typed).to_owned()))
        .collect();
    if let Some(b) = pressed.filter(|b| !b.name.is_empty()) {
        out.retain(|f| f.0 != b.name);
        out.push((b.name.clone(), b.value.clone()));
    }
    out
}

/// The visible part of a form for a last look: labels and what was entered.
pub(super) fn summary<'a>(form: &'a Form, filled: &'a Filled) -> Vec<(&'a str, &'a str)> {
    let said = |i: usize| {
        let (f, typed) = (&form.fields[i], &filled.fields[i]);
        let value = match &f.kind {
            FieldKind::Choice(list) => list.iter().find(|o| o.0 == typed.text)?.1.as_str(),
            FieldKind::Line => typed.text.as_str(),
            _ => return None,
        };
        let name = if f.label.is_empty() { &f.hint } else { &f.label };
        (!value.trim().is_empty() && !name.is_empty()).then_some((name.as_str(), value.trim()))
    };
    shown(form, filled).filter_map(said).take(6).collect()
}

/// The address a form leads to that only asks for a page.
pub(super) fn address(action: &str, fields: &[(String, String)]) -> String {
    let mut out = action.to_owned();
    // The session's own token has no business in an address.
    for (name, value) in fields.iter().filter(|f| f.0 != "csrf_token") {
        out.push(if out.contains('?') { '&' } else { '?' });
        out.push_str(&format!("{}={}", crate::api::encode(name), crate::api::encode(value)));
    }
    out
}

/// What the filters over a table ask for. `tags` are the names its rows know.
pub(super) fn wishes(form: &Form, filled: &Filled, tags: &HashSet<String>) -> Vec<Wish> {
    let mut out = vec![];
    for i in shown(form, filled) {
        let (f, typed) = (&form.fields[i], &filled.fields[i]);
        let (name, text) = (bare(&f.name).to_owned(), typed.text.trim());
        match f.kind {
            FieldKind::Check if typed.on => out.push(Wish::Is(name, "1".into())),
            FieldKind::Choice(_) if !text.is_empty() => out.push(Wish::Is(name, text.to_lowercase())),
            FieldKind::Line if !text.is_empty() && tags.contains(&name) => {
                let (from, to) = text.split_once([':', '-', '\u{2013}']).unwrap_or((text, text));
                let (from, to) = (number(from).unwrap_or(f64::MIN), number(to).unwrap_or(f64::MAX));
                out.push(Wish::Between(name, from, to));
            }
            FieldKind::Line if !plain(text).is_empty() => out.push(Wish::Says(plain(text))),
            _ => {}
        }
    }
    out
}

/// The host a payment goes to, or `None` if the address is not a safe one.
pub(super) fn pay_host(form: &Form) -> Option<&str> {
    let rest = form.action.trim().strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#', '\\']).next()?.rsplit('@').next()?.split(':').next()?;
    (host.contains('.') && host.chars().all(|ch| ch.is_alphanumeric() || ch == '.' || ch == '-')).then_some(host)
}

/// A page that sends a payment form on by itself, for the browser.
pub(super) fn payment_page(form: &Form) -> Option<String> {
    pay_host(form)?;
    let safe = |s: &str| {
        let mut out = String::with_capacity(s.len());
        for ch in s.chars() {
            match ch {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&#39;"),
                '\n' | '\r' => out.push_str(&format!("&#{};", ch as u32)),
                ch => out.push(ch),
            }
        }
        out
    };
    let fields: String = answers(form, &Filled::new(form), None)
        .iter()
        .map(|(name, value)| format!("<input type=\"hidden\" name=\"{}\" value=\"{}\">\n", safe(name), safe(value)))
        .collect();
    let method = if form.get { "get" } else { "post" };
    let go = t("Go to payment", "Перейти до оплати");
    // A field may be called `submit`, so the method comes from the prototype.
    Some(format!(
        "<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>FunPay</title></head><body>\n\
         <form id=\"pay\" method=\"{method}\" action=\"{}\">\n{fields}<button>{go}</button></form>\n\
         <script>HTMLFormElement.prototype.submit.call(document.getElementById(\"pay\"))</script>\n</body></html>\n",
        safe(form.action.trim())
    ))
}

/// A list to choose from, with a search field if it is long.
fn choice(ui: &mut Ui, th: &Theme, list: &[(String, String)], now: &mut String, width: f32, prompt: &str) {
    let (rect, r) = ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
    let name = list.iter().find(|o| o.0 == *now).map_or("", |o| o.1.trim());
    let (name, empty) = if name.is_empty() { (prompt, true) } else { (name, now.is_empty()) };
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&r));
    let edge = c(if open || r.has_focus() { th.text } else { th.line.mix(th.text, if r.hovered() { 0.35 } else { 0.0 }) });
    let p = ui.painter();
    p.rect(rect, kit::round(th), c(th.base), Stroke::new(1.0, edge), StrokeKind::Inside);
    kit::bevel(p, rect, th, false);
    let ink = c(if empty { th.muted } else { th.text });
    let g = kit::one_line(p, name, regular(14.0), ink, width - 38.0);
    p.galley(pos2(rect.left() + 10.0, rect.center().y - g.size().y / 2.0), g, ink);
    let at = pos2(rect.right() - 16.0, rect.center().y);
    p.line(vec![at + vec2(-4.0, -2.0), at + vec2(0.0, 2.0), at + vec2(4.0, -2.0)], Stroke::new(1.4, c(th.muted)));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, name));
    let id = r.id.with("find");
    egui::Popup::from_toggle_button_response(&r)
        .width(width.max(200.0))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(width.max(200.0));
            let mut find: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
            if list.len() > MANY {
                let field = kit::field(ui, th, &mut find, t("Search", "Пошук"), f32::INFINITY);
                if ui.memory(|m| m.focused().is_none_or(|f| f == r.id)) {
                    field.request_focus();
                }
                ui.add_space(2.0);
            }
            let want = find.to_lowercase();
            let hits: Vec<_> = list.iter().filter(|o| want.is_empty() || o.1.to_lowercase().contains(&want)).collect();
            if hits.is_empty() {
                kit::muted(ui, th, t("Nothing found", "Нічого не знайдено"));
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut done = !want.is_empty() && !hits.is_empty() && ui.input(|i| i.key_pressed(Key::Enter));
            if done {
                *now = hits[0].0.clone();
            }
            egui::ScrollArea::vertical().max_height(290.0).show_rows(ui, 28.0, hits.len(), |ui, range| {
                for (value, name) in &hits[range] {
                    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                    let on = value == now;
                    if r.hovered() || r.has_focus() {
                        ui.painter().rect_filled(rect, kit::round(th), c(th.raised));
                    }
                    let font = if on { bold(14.0) } else { regular(14.0) };
                    let name = if name.trim().is_empty() { t("Not chosen", "Не вибрано") } else { name.trim() };
                    let g = kit::one_line(ui.painter(), name, font, c(th.text), rect.width() - 16.0);
                    ui.painter().galley(pos2(rect.left() + 8.0, rect.center().y - g.size().y / 2.0), g, c(th.text));
                    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
                    if r.clicked() {
                        *now = value.clone();
                        done = true;
                    }
                }
            });
            if done {
                find.clear();
                ui.close();
            }
            ui.data_mut(|d| d.insert_temp(id, find));
        });
}

impl Draw<'_> {
    pub(super) fn form(&mut self, ui: &mut Ui, key: u64, form: &Form) {
        // The app's own window for messages does that better.
        if form.action.starts_with("chat/message") {
            return;
        }
        let mut filled = self.forms.remove(&key).filter(|f| f.fits(form)).unwrap_or_else(|| Filled::new(form));
        if self.filter == Some(key) {
            self.filters(ui, form, &mut filled);
        } else {
            self.sheet(ui, key, form, &mut filled);
        }
        self.forms.insert(key, filled);
    }

    /// The filters over a table: one row of small controls that work at once.
    fn filters(&mut self, ui: &mut Ui, form: &Form, filled: &mut Filled) {
        let th = self.th;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
            for i in shown(form, filled).collect::<Vec<_>>() {
                let (f, typed) = (&form.fields[i], &mut filled.fields[i]);
                let hint = if f.hint.is_empty() { &f.label } else { &f.hint };
                let width = match f.kind {
                    FieldKind::Hidden | FieldKind::Picture(_) => continue,
                    FieldKind::Check => ui.painter().layout_no_wrap(f.label.clone(), regular(14.0), c(th.text)).size().x + 32.0,
                    _ => 170.0,
                };
                // The room is taken first, because only that moves on to the next line.
                let (rect, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
                let inside = if f.kind == FieldKind::Check { rect.shrink2(vec2(0.0, 5.0)) } else { rect };
                let mut ui = ui.new_child(egui::UiBuilder::new().id_salt(i).max_rect(inside));
                match &f.kind {
                    FieldKind::Choice(list) => choice(&mut ui, th, list, &mut typed.text, width, &f.label),
                    FieldKind::Check => drop(kit::check(&mut ui, th, &mut typed.on, &f.label, "")),
                    _ => drop(kit::field(&mut ui, th, &mut typed.text, hint, width)),
                }
            }
            let clean = Filled::new(form);
            let touched = |a: &Typed, b: &Typed| a.on != b.on || a.text != b.text;
            if filled.fields.iter().zip(&clean.fields).any(|(a, b)| touched(a, b))
                && kit::icon_button(ui, th, Icon::Close, t("Clear the filters", "Скинути фільтри")).clicked()
            {
                *filled = clean;
            }
        });
    }

    /// An ordinary form, one field below the other.
    fn sheet(&mut self, ui: &mut Ui, key: u64, form: &Form, filled: &mut Filled) {
        let th = self.th;
        let width = ui.available_width().min(WIDTH);
        let busy = filled.sent.is_some() || filled.fields.iter().any(|x| x.upload.is_some());
        ui.spacing_mut().item_spacing = vec2(10.0, 5.0);
        if !form.title.is_empty() {
            ui.label(egui::RichText::new(&form.title).font(bold(14.5)).color(c(th.text)));
        }
        let mut press = None;
        let visible: Vec<usize> = shown(form, filled).filter(|&i| form.fields[i].kind != FieldKind::Hidden).collect();
        for &i in &visible {
            let f = &form.fields[i];
            ui.push_id(("field", i), |ui| {
                ui.set_max_width(width);
                if f.kind == FieldKind::Check {
                    ui.add_enabled_ui(!f.locked, |ui| kit::check(ui, th, &mut filled.fields[i].on, &f.label, &f.help));
                } else {
                    if !f.label.is_empty() {
                        ui.label(egui::RichText::new(&f.label).size(13.0).color(c(th.muted)));
                    }
                    let entered = self.field(ui, (key, i), f, &mut filled.fields[i], width);
                    if entered && form.get && !busy {
                        press = Some(0);
                    }
                    if !f.help.is_empty() {
                        kit::muted(ui, th, &f.help);
                    }
                }
                if let Some(why) = filled.fault(&f.name) {
                    ui.add(egui::Label::new(egui::RichText::new(why).size(13.0).color(kit::bad(th))).wrap());
                }
            });
            ui.add_space(7.0);
        }
        // What is wrong with fields that cannot be seen, and with the whole.
        let seen = |name: &str| visible.iter().any(|&i| same_field(name, &form.fields[i].name));
        let mut wrong: Vec<&str> = filled.errors.iter().filter(|e| !seen(&e.0)).map(|e| e.1.as_str()).collect();
        wrong.extend(Some(filled.error.as_str()).filter(|e| !e.is_empty() && !wrong.contains(e)));
        for why in wrong {
            ui.add(egui::Label::new(egui::RichText::new(why).font(bold(13.5)).color(kit::bad(th))).wrap());
        }
        if !form.buttons.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (i, b) in form.buttons.iter().enumerate() {
                    if ui.add_enabled_ui(!busy, |ui| kit::button(ui, th, &b.text, b.main)).inner.clicked() {
                        press = Some(i);
                    }
                }
                if filled.sent.is_some() {
                    kit::spinner(ui, th);
                }
            });
        }
        if let Some(i) = press {
            self.acts.push(Act::Press(key, i));
        }
    }

    /// Any field but a checkbox. Returns `true` when Enter was pressed in it.
    fn field(&mut self, ui: &mut Ui, at: (u64, usize), f: &Field, typed: &mut Typed, width: f32) -> bool {
        let th = self.th;
        if let FieldKind::Picture(_) = f.kind {
            self.pictures(ui, at, f, typed);
            return false;
        }
        if f.locked {
            let text = match &f.kind {
                FieldKind::Choice(list) => list.iter().find(|o| o.0 == typed.text).map_or("", |o| o.1.as_str()),
                FieldKind::Secret => "••••••••",
                _ => typed.text.as_str(),
            };
            let text = if text.trim().is_empty() { t("Empty", "Порожньо") } else { text };
            ui.add(egui::Label::new(egui::RichText::new(text).size(14.0).color(c(th.text))).wrap().selectable(true));
            return false;
        }
        if let FieldKind::Choice(list) = &f.kind {
            choice(ui, th, list, &mut typed.text, width.min(400.0), &f.hint);
            return false;
        }
        let long = f.kind == FieldKind::Long;
        let rows = typed.text.lines().count().clamp(4, 12);
        let edit = if long {
            egui::TextEdit::multiline(&mut typed.text).desired_rows(rows)
        } else {
            egui::TextEdit::singleline(&mut typed.text).password(f.kind == FieldKind::Secret)
        };
        let edit = edit
            .hint_text(egui::RichText::new(&f.hint).color(c(th.muted)))
            .font(regular(14.0))
            .margin(vec2(10.0, 7.0))
            .desired_width(if long { width } else { width.min(400.0) });
        let r = ui.add(edit);
        kit::bevel(ui.painter(), r.rect, th, false);
        kit::edit_menu(&r);
        !long && r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
    }

    /// The pictures of a field, with a button for one more.
    fn pictures(&mut self, ui: &mut Ui, (key, i): (u64, usize), f: &Field, typed: &mut Typed) {
        const SIDE: f32 = 76.0;
        let th = self.th;
        let numbers: Vec<String> = typed.text.split(',').map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned).collect();
        let mut drop = None;
        let shelf = |ui: &mut Ui| {
            for number in &numbers {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(SIDE), Sense::hover());
                let file = typed.pictures.iter().find(|x| x.0 == *number).map(|x| format!("file:{}", x.1));
                match file.and_then(|file| self.images.get(ui.ctx(), &file, 160)) {
                    Some(tex) => kit::paint_cover(ui.painter(), rect, &tex, Color32::WHITE),
                    None => {
                        ui.painter().rect_filled(rect, kit::round(th), c(th.raised));
                        let name = kit::one_line(ui.painter(), number, regular(12.5), c(th.muted), SIDE - 8.0);
                        ui.painter().galley(rect.center() - name.size() / 2.0, name, c(th.muted));
                    }
                }
                if !f.locked {
                    let corner = Rect::from_min_size(rect.right_top() + vec2(-24.0, 4.0), Vec2::splat(20.0));
                    let r = ui.interact(corner, ui.scope_id().with(("drop", number)), Sense::click());
                    ui.painter().rect_filled(corner, kit::round(th), c(if r.hovered() { th.raised } else { th.panel }));
                    kit::icon(ui.painter(), corner.shrink(3.0), Icon::Close, c(th.text));
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Remove", "Прибрати")));
                    if r.on_hover_text(t("Remove", "Прибрати")).clicked() {
                        drop = Some(number.clone());
                    }
                }
            }
        };
        if !numbers.is_empty() {
            ui.horizontal_wrapped(shelf);
        }
        if let Some(gone) = drop {
            typed.text = numbers.iter().filter(|n| **n != gone).cloned().collect::<Vec<_>>().join(",");
        }
        if f.locked {
            return;
        }
        ui.horizontal(|ui| {
            let text = t("Choose a picture…", "Вибрати зображення…");
            if ui.add_enabled_ui(typed.upload.is_none(), |ui| kit::button(ui, th, text, false)).inner.clicked() {
                self.acts.push(Act::Pick(key, i));
            }
            if typed.upload.is_some() {
                kit::spinner(ui, th);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(name: &str, kind: FieldKind, value: &str) -> Field {
        Field { name: name.into(), kind, value: value.into(), ..Field::default() }
    }

    fn list(values: &[&str]) -> FieldKind {
        FieldKind::Choice(values.iter().map(|v| ((*v).into(), v.to_uppercase())).collect())
    }

    fn sent(form: &Form, filled: &Filled, pressed: Option<&Button>) -> String {
        answers(form, filled, pressed).iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
    }

    #[test]
    fn sends_what_a_browser_would() {
        let mut form = Form {
            fields: vec![
                field("csrf_token", FieldKind::Hidden, ""),
                field("title", FieldKind::Line, "a & b"),
                field("type", list(&["lot", "chip"]), "nothing like it"),
                field("active", FieldKind::Check, "on"),
                field("auto", FieldKind::Check, ""),
                field("", FieldKind::Line, "disabled"),
                field("pics", FieldKind::Picture("file/x".into()), "1,2"),
            ],
            ..Form::default()
        };
        form.fields[4].on = true;
        let filled = Filled::new(&form);
        assert_eq!(sent(&form, &filled, None), "csrf_token=&title=a & b&type=lot&auto=1&pics=1,2");
        let b = Button { name: "deleted".into(), value: "1".into(), ..Button::default() };
        assert!(sent(&form, &filled, Some(&b)).ends_with("&deleted=1"));
        assert_eq!(sent(&form, &filled, Some(&Button::default())), sent(&form, &filled, None));
        // The button's value replaces a hidden field of the same name.
        form.fields[0].name = "deleted".into();
        assert_eq!(sent(&form, &filled, Some(&b)).matches("deleted").count(), 1);
    }

    #[test]
    fn conditions_follow_each_other() {
        let needs = |f: Field, name: &str, v: &str| Field { needs: Some((name.into(), vec![v.into()])), ..f };
        let form = Form {
            fields: vec![
                field("game", list(&["a", "b"]), "a"),
                needs(field("server", list(&["x", "y"]), "y"), "game", "b"),
                needs(field("guild", FieldKind::Line, "g"), "server", "y"),
                needs(field("loose", FieldKind::Line, "l"), "no such field", "1"),
                needs(field("ring", FieldKind::Line, "r"), "ring", "r"),
            ],
            ..Form::default()
        };
        let mut filled = Filled::new(&form);
        assert_eq!(sent(&form, &filled, None), "game=a&loose=l&ring=r");
        filled.fields[0].text = "b".into();
        assert_eq!(sent(&form, &filled, None), "game=b&server=y&guild=g&loose=l&ring=r");
    }

    #[test]
    fn addresses_never_hold_the_token() {
        let f = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        let fields = [f("csrf_token", "secret"), f("query", "a&b ї"), f("n", "")];
        assert_eq!(address("users/", &fields), "users/?query=a%26b%20%D1%97&n=");
        assert_eq!(address("lots/1/?x=1", &fields[1..2]), "lots/1/?x=1&query=a%26b%20%D1%97");
    }

    #[test]
    fn filters_become_wishes() {
        let mut form = Form {
            fields: vec![
                field("f-type", list(&["", "Одежда"]), "Одежда"),
                field("f-hero", list(&["", "Axe"]), ""),
                field("online", FieldKind::Check, "on"),
                field("f-mmr", FieldKind::Line, "1 000:"),
                field("desc", FieldKind::Line, " Immortal, set "),
            ],
            ..Form::default()
        };
        form.fields[2].on = true;
        let tags = HashSet::from(["mmr".to_owned()]);
        let want = [
            Wish::Is("type".into(), "одежда".into()),
            Wish::Is("online".into(), "1".into()),
            Wish::Between("mmr".into(), 1000.0, f64::MAX),
            Wish::Says("immortalset".into()),
        ];
        assert_eq!(wishes(&form, &Filled::new(&form), &tags), want);
    }

    #[test]
    fn errors_find_their_fields() {
        assert!(same_field("price", "price"));
        assert!(same_field("summary", "fields[summary][uk]"));
        assert!(same_field("node_ids", "node_ids[]"));
        assert!(!same_field("", "price"));
        assert!(!same_field("sum", "fields[summary][uk]"));
    }

    #[test]
    fn payments_go_to_safe_addresses_only() {
        let mut form = Form {
            action: "https://pay.example.com/start?a=1&b=2".into(),
            fields: vec![field("sig\"n", FieldKind::Hidden, "\"><script>x</script>'\n")],
            ..Form::default()
        };
        let page = payment_page(&form).unwrap_or_default();
        assert!(page.contains("method=\"post\" action=\"https://pay.example.com/start?a=1&amp;b=2\""));
        assert!(page.contains("name=\"sig&quot;n\" value=\"&quot;&gt;&lt;script&gt;x&lt;/script&gt;&#39;&#10;\""));
        assert_eq!(page.matches("<script>").count(), 1);
        assert_eq!(pay_host(&form), Some("pay.example.com"));
        form.action = "https://funpay.com@evil.io:443/x".into();
        assert_eq!(pay_host(&form), Some("evil.io"));
        for bad in ["http://pay.example.com/", "javascript:alert(1)", "https://", "/local", "https://a b.com/"] {
            form.action = bad.into();
            assert!(payment_page(&form).is_none(), "{bad}");
        }
    }
}
