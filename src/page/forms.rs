//! Forms and the buttons that the site's script turns into requests.
use super::*;

impl Reader {
    pub(super) fn form(&mut self, e: El<'_, '_>) {
        self.flush();
        let action = match e.attr("action").filter(|a| !a.trim().is_empty()) {
            // The filters of a table work without a request.
            Some(a) if a.trim_start().starts_with("javascript:") => String::new(),
            Some(a) => target(&a, &self.path),
            None => self.path.clone(),
        };
        let post = e.attr_raw("method").is_some_and(|m| m.eq_ignore_ascii_case("post"))
            || has_any(&e, &["form-ajax-simple", "form-offer-editor", "js-form-payment", "details-editor", "form-two-factor"]);
        let ids: Vec<&str> = e.find_all("", "").filter(takes_input).filter_map(|x| x.attr_raw("id")).collect();
        let labels = e.find_all("label", "").filter_map(|l| {
            let id = l.attr_raw("for").filter(|id| !id.is_empty() && ids.contains(id))?;
            Some((id.to_owned(), self.words(&l)))
        });
        let labels = labels.collect();
        if action.contains("orders/new")
            && let Some(price) = e.find_all("option", "").next().and_then(|o| o.attr("data-content"))
            && let Some(price) = Doc::parse(&price).find("", "payment-value").map(|p| one_line(&p.text()))
        {
            self.put(Block::Param(t("Price", "Ціна").to_owned(), strong(&price)));
        }
        self.form = Some(Draft { form: Form { action, get: !post, ..Form::default() }, labels, ..Draft::default() });
        if e.has_class("form-phone-verification") {
            self.phone_steps(e);
        }
        self.walk(e.children(), &Span::default());
        self.flush();
        let Some(mut d) = self.form.take() else { return };
        self.finish(&e, &mut d);
        if d.form.fields.iter().any(|f| f.kind != FieldKind::Hidden) || !d.form.buttons.is_empty() {
            self.put(Block::Form(d.form));
        }
        for b in d.after {
            self.put(b);
        }
    }

    pub(super) fn finish(&self, e: &El<'_, '_>, d: &mut Draft) {
        let f = &mut d.form;
        // The editor keeps the numbers of the pictures in a hidden field.
        let is_picture = |f: &Field| matches!(f.kind, FieldKind::Picture(_));
        if let Some(at) = f.fields.iter().position(|f| f.name == "fields[images]" && f.kind == FieldKind::Hidden) {
            if let Some(p) = f.fields.iter().position(is_picture) {
                let value = f.fields[at].value.clone();
                if !value.is_empty() {
                    f.fields[p].value = value;
                }
                f.fields.remove(at);
            } else {
                f.fields[at].kind = FieldKind::Picture("file/addOfferImage".into());
                f.fields[at].label = t("Pictures", "Зображення").to_owned();
            }
        }
        let value = |n: &str| f.fields.iter().find(|f| f.name == n).map(|f| f.value.as_str());
        let old = value("offer_id").is_some_and(|v| !matches!(v, "" | "0"));
        if old && value("deleted").is_some() && !f.buttons.iter().any(|b| b.name == "deleted") {
            let text = t("Delete", "Видалити").to_owned();
            let sure = sure(&f.action, &text, "deleted");
            f.buttons.push(Button { text, name: "deleted".into(), value: "1".into(), sure, ..Button::default() });
        }
        let shown = f.fields.iter().any(|f| f.kind != FieldKind::Hidden);
        if shown && !f.action.is_empty() && !f.buttons.iter().any(|b| b.name != "deleted") {
            let text = if f.get { t("Show", "Показати") } else { t("Send", "Надіслати") }.to_owned();
            f.buttons.insert(0, Button { sure: sure(&f.action, &text, ""), text, main: true, ..Button::default() });
        }
        if f.action.contains("orders/new")
            && let Some(s) = e.find_all("select", "").find(|s| s.attr_raw("name") == Some("method"))
            && let Some(field) = f.fields.iter_mut().find(|f| f.name == "method")
        {
            let on_balance = |cy: &str| {
                let sum = s.attr(&format!("data-balance-total-{cy}")).filter(|v| v.parse().is_ok_and(|v: f64| v > 0.0))?;
                Some(format!("{sum} {}", s.attr(&format!("data-balance-unit-{cy}")).unwrap_or_default()))
            };
            let sums: Vec<String> = ["rub", "usd", "eur"].iter().filter_map(|c| on_balance(c)).collect();
            if !sums.is_empty() {
                add_line(&mut field.help, &format!("{}: {}", t("On your balance", "На балансі"), sums.join(", ")));
            }
        }
    }

    /// Hidden parts of a form: fields that need an answer are shown all the same,
    /// because the site's script would show them in time; the rest is sent along.
    pub(super) fn veiled(&mut self, e: El<'_, '_>, st: &Span) {
        let Some(d) = &mut self.form else { return };
        let was = std::mem::replace(&mut d.veiled, true);
        let line = std::mem::take(&mut self.line);
        if takes_input(&e) {
            self.input(e, None);
        } else {
            self.tag(e, st);
        }
        self.flush();
        self.line = line;
        if let Some(d) = &mut self.form {
            d.veiled = was;
        }
    }

    /// Whether `e` is a part of the form that is more than text.
    pub(super) fn form_part(&mut self, e: El<'_, '_>, st: &Span) -> bool {
        if let Some(list) = e.attr("data-fields") {
            self.conditions(e, &list);
        }
        let Some(d) = &mut self.form else { return false };
        if has_any(&e, &["form-control-feedback", "input-group-addon"]) {
            let unit = self.words(&e);
            let Some(d) = &mut self.form else { return true };
            if let Some(f) = d.group.last.and_then(|i| d.form.fields.get_mut(i))
                && !unit.is_empty()
                && !f.label.contains(&unit)
            {
                f.label = if f.label.is_empty() { unit } else { format!("{}, {unit}", f.label) };
            } else if !unit.is_empty() && !d.group.label.contains(&unit) {
                d.group.label = format!("{}, {unit}", d.group.label).trim_start_matches(", ").to_owned();
            }
            return true;
        }
        if e.has_class("help-block") {
            let text = join(&self.spans(&e));
            let Some(d) = &mut self.form else { return true };
            if text.is_empty() || d.veiled {
                return true;
            }
            if let Some(f) = d.group.last.and_then(|i| d.form.fields.get_mut(i)) {
                add_line(&mut f.help, &text);
            } else if d.form.buttons.is_empty() && d.group.inside {
                add_line(&mut d.group.help, &text);
            } else {
                self.flush();
                self.put(Block::Text(muted(&text)));
            }
            return true;
        }
        if has_any(&e, &["form-group", "lot-field"]) {
            let needs = e.attr("data-id").and_then(|id| d.needs.get(&id).cloned()).flatten();
            self.group(e, needs, st);
            return true;
        }
        let step = |c: &str| c.strip_prefix("page-").map(str::to_owned);
        if e.has_class("page") && d.form.fields.iter().any(|f| f.name == "mode") {
            let mode = e.attr_raw("class").and_then(|c| c.split_ascii_whitespace().find_map(step));
            let was = std::mem::take(&mut d.veiled);
            self.group(e, mode.map(|m| ("mode".to_owned(), vec![m])), st);
            if let Some(d) = &mut self.form {
                d.veiled = was;
            }
            return true;
        }
        false
    }

    pub(super) fn group(&mut self, e: El<'_, '_>, needs: Option<(String, Vec<String>)>, st: &Span) {
        self.flush();
        let Some(d) = &mut self.form else { return };
        let outer = d.group.clone();
        d.group = Group {
            inside: true,
            // The outer name belongs to every language of a text.
            label: if outer.used { String::new() } else { outer.label.clone() },
            needs: needs.or_else(|| outer.needs.clone()),
            ..Group::default()
        };
        self.walk(e.children(), st);
        self.flush();
        let Some(d) = &mut self.form else { return };
        let inner = std::mem::replace(&mut d.group, outer);
        d.group.last = d.group.last.or(inner.last.filter(|_| d.group.inside));
        d.group.used |= inner.used;
        if inner.last.is_none() && !inner.used && inner.label != d.group.label && !inner.label.is_empty() {
            // It was no label but a text, now that there is no field.
            self.put(Block::Text(plain(&inner.label)));
        }
    }

    /// `[{"id":"type","type":5,"conditions":[]}, ...]`: which field depends on
    /// which. The way conditions are written is a guess, so every likely one is
    /// understood, and a field with an unclear one is always shown.
    pub(super) fn conditions(&mut self, e: El<'_, '_>, json: &str) {
        let Ok(Value::Array(list)) = serde_json::from_str::<Value>(json) else { return };
        let name = |id: &str| {
            let field = e.find_all("", "").find(|x| x.attr("data-id").as_deref() == Some(id))?;
            let own = field.find_all("", "").find(|x| takes_input(x) && x.attr_raw("name").is_some_and(|n| !n.is_empty()));
            own?.attr("name")
        };
        let of = |f: &Value| Some((scalar(&f["id"])?, needs(&f["conditions"], &name)));
        let found: Vec<_> = list.iter().filter_map(of).collect();
        if let Some(d) = &mut self.form {
            d.needs.extend(found);
        }
    }

    pub(super) fn label(&mut self, e: El<'_, '_>) {
        let fields: Vec<El<'_, '_>> = e.find_all("", "").filter(takes_input).collect();
        let text = self.words(&e);
        if !fields.is_empty() {
            fields.into_iter().for_each(|x| self.input(x, Some(&text)));
            return;
        }
        let Some(d) = &mut self.form else { return };
        if text.is_empty() || e.attr("for").is_some_and(|id| d.labels.contains_key(&id)) {
            return;
        }
        d.group.label = text;
        d.group.used = false;
    }

    pub(super) fn input(&mut self, e: El<'_, '_>, label: Option<&str>) {
        let kind = if e.tag() == "input" { e.attr("type").unwrap_or_default().to_ascii_lowercase() } else { e.tag().to_owned() };
        let attr = |k: &str| e.attr(k).unwrap_or_default();
        if self.form.is_none() {
            // An address to copy, for example.
            if !matches!(kind.as_str(), "hidden" | "checkbox" | "radio" | "file" | "select") && !hidden(&e) {
                self.line.push(Span { text: format!(" {} ", attr("value")), bold: true, ..Span::default() });
            }
            return;
        }
        if matches!(kind.as_str(), "submit" | "image") {
            return self.button(e);
        }
        if matches!(kind.as_str(), "button" | "reset" | "file") || has_any(&e, &["range-min", "range-max"]) {
            return;
        }
        let text = if e.tag() == "textarea" { e.text() } else { String::new() };
        let options = if e.tag() == "select" { self.options(e) } else { vec![] };
        let Some(d) = &mut self.form else { return };
        let name = attr("name");
        let range = e.has_class("range-value");
        if kind == "hidden" && !range {
            if !name.is_empty() {
                let mut f = secret(&name, attr("value"));
                f.needs = d.group.needs.clone();
                // The steps of the phone form can be chosen by hand.
                if !(name == "mode" && d.form.fields.iter().any(|f| f.name == "mode")) {
                    d.form.fields.push(f);
                }
            }
            return;
        }
        let checked = e.attr_raw("checked").is_some();
        let hint = attr("placeholder");
        let mut f = Field {
            label: label.map(str::to_owned).unwrap_or_default(),
            locked: ["disabled", "readonly"].iter().any(|k| e.attr_raw(k).is_some()),
            needs: d.group.needs.clone(),
            ..Field::default()
        };
        // Browsers do not send what is disabled, and without a name it is not sent.
        f.name = if e.attr_raw("disabled").is_some() { String::new() } else { name.clone() };
        if kind == "radio" {
            let own = label.map(str::to_owned).or_else(|| d.labels.get(&attr("id")).cloned()).unwrap_or_else(|| attr("value"));
            let option = (attr("value"), own);
            let same = |f: &&mut Field| f.name == name && matches!(f.kind, FieldKind::Choice(_));
            if let Some(old) = d.form.fields.iter_mut().find(same) {
                if let FieldKind::Choice(list) = &mut old.kind {
                    list.push(option);
                }
                if checked {
                    old.value = attr("value");
                }
                return;
            }
            f.label.clear();
            f.value = if checked { attr("value") } else { String::new() };
            f.kind = FieldKind::Choice(vec![option]);
        } else if kind == "checkbox" {
            // The filters of a table compare with `1`.
            let on = if d.form.action.is_empty() { "1" } else { "on" };
            f.value = e.attr("value").filter(|v| !v.is_empty()).unwrap_or_else(|| on.into());
            f.on = checked;
            f.kind = FieldKind::Check;
        } else if kind == "select" {
            let picked = |o: &&El<'_, '_>| o.attr_raw("selected").is_some();
            let all: Vec<El<'_, '_>> = e.find_all("option", "").collect();
            let value = |o: &El<'_, '_>| o.attr("value").unwrap_or_else(|| one_line(&o.text()));
            if e.attr_raw("multiple").is_some() {
                for (o, (value, text)) in all.iter().zip(options) {
                    let on = o.attr_raw("selected").is_some();
                    d.form.fields.push(Field { label: text, value, on, kind: FieldKind::Check, ..f.clone() });
                }
                return;
            }
            f.value = all.iter().find(picked).or(all.first()).map(value).unwrap_or_default();
            f.kind = FieldKind::Choice(options);
        } else {
            f.value = if e.tag() == "textarea" { text.strip_prefix('\n').unwrap_or(&text).to_owned() } else { attr("value") };
            f.kind = match kind.as_str() {
                "textarea" => FieldKind::Long,
                "password" => FieldKind::Secret,
                _ => FieldKind::Line,
            };
            f.hint = hint.clone();
            if range {
                f.hint = t("from:to", "від:до").to_owned();
            }
        }
        if f.label.is_empty() {
            f.label = d.labels.get(&attr("id")).cloned().unwrap_or_default();
        }
        if f.label.is_empty() && (!d.group.used || hint.is_empty()) {
            f.label = d.group.label.clone();
            d.group.used = true;
        }
        if f.label.is_empty() {
            let prompt = match &f.kind {
                FieldKind::Choice(list) => list.first().filter(|o| o.0.is_empty()).map(|o| o.1.clone()),
                _ => None,
            };
            f.label = prompt.or_else(|| e.attr("aria-label")).or_else(|| e.attr("title")).unwrap_or_default();
        }
        if d.veiled && f.label.is_empty() && f.hint.is_empty() || (e.tag() == "input" && hidden(&e)) {
            // Nobody is meant to see it, like the trap for browsers' autofill.
            if !f.name.is_empty() && (f.kind != FieldKind::Check || f.on) {
                d.form.fields.push(Field { needs: f.needs, ..secret(&f.name, f.value) });
            }
            return;
        }
        if f.label.is_empty() && f.hint.is_empty() {
            f.label = name.clone();
        }
        if let Some(lang) = ["ru", "en", "uk"].iter().find(|l| name.ends_with(&format!("[{l}]"))) {
            let mark = format!("({})", lang.to_uppercase());
            if !f.label.contains(&mark) {
                f.label = format!("{} {mark}", f.label).trim_start().to_owned();
            }
        }
        if !d.heading.is_empty() {
            f.label = format!("{}: {}", std::mem::take(&mut d.heading), f.label);
        }
        f.help = std::mem::take(&mut d.group.help);
        if e.has_class("js-linked-lists-from") {
            let more = |o: El<'_, '_>| {
                let v: Value = serde_json::from_str(&o.attr("data-options")?).ok()?;
                let list = v.as_object()?.iter().filter_map(|(k, v)| Some((k.clone(), scalar(v)?))).collect();
                Some((o.attr("value").unwrap_or_default(), list))
            };
            d.linked = (name.clone(), e.find_all("option", "").filter_map(more).collect());
        } else if e.has_class("js-linked-lists-to") && !d.linked.1.is_empty() {
            let (from, lists) = std::mem::take(&mut d.linked);
            for (value, list) in lists {
                let first = list.first().map(|o| o.0.clone()).unwrap_or_default();
                let keeps = list.iter().any(|o| o.0 == f.value);
                let value_now = if keeps { f.value.clone() } else { first };
                let needs = Some((from.clone(), vec![value]));
                d.form.fields.push(Field {
                    name: name.clone(),
                    locked: false,
                    value: value_now,
                    kind: FieldKind::Choice(list),
                    needs,
                    ..f.clone()
                });
            }
            d.group.last = d.form.fields.len().checked_sub(1);
            return;
        }
        d.form.fields.push(f);
        d.group.last = Some(d.form.fields.len() - 1);
    }

    pub(super) fn options(&mut self, e: El<'_, '_>) -> Vec<(String, String)> {
        let mut leads = vec![];
        let list = e.find_all("option", "").map(|o| {
            let mut text = one_line(&o.text());
            // Payment methods show their price this way.
            if let Some(rich) = o.attr("data-content") {
                let doc = Doc::parse(&rich);
                let get = |c: &str| doc.find("", c).map(|x| one_line(&x.text())).filter(|x| !x.is_empty());
                text = match (get("payment-title"), get("payment-value")) {
                    (Some(a), Some(b)) => format!("{a}: {b}"),
                    (Some(a), None) => a,
                    _ if text.is_empty() => one_line(&Doc::plain(&rich)),
                    _ => text,
                };
            }
            if let Some(url) = o.attr("data-url") {
                leads.push(Link { text: text.clone(), to: target(&url, &self.path), on: false });
            }
            (o.attr("value").unwrap_or_else(|| text.clone()), text)
        });
        let list = list.collect();
        leads.retain(|l| !l.to.is_empty());
        // Choosing these opens another page.
        if !leads.is_empty() {
            match &mut self.form {
                Some(d) => d.after.push(Block::Links(leads)),
                None => self.out.push(Block::Links(leads)),
            }
        }
        list
    }

    pub(super) fn button(&mut self, e: El<'_, '_>) {
        let text = if e.tag() == "input" { e.attr("value").unwrap_or_default() } else { self.words(&e) };
        let kind = e.attr("type").unwrap_or_else(|| "submit".into()).to_ascii_lowercase();
        let deletes = e.attrs().any(|(_, v)| v.contains("delete"));
        let Some(d) = &mut self.form else { return };
        let has_mark = d.form.fields.iter().any(|f| f.name == "deleted");
        let mut b = Button {
            text,
            name: e.attr("name").unwrap_or_default(),
            value: e.attr("value").filter(|_| e.tag() == "button").unwrap_or_default(),
            main: e.has_class("btn-primary"),
            sure: String::new(),
        };
        if deletes && has_mark {
            // The site's script sets this mark and sends the form.
            (b.name, b.value, b.main) = ("deleted".into(), "1".into(), false);
        } else if !matches!(kind.as_str(), "submit" | "image") {
            return;
        }
        if b.text.is_empty() {
            b.text = e.attr("title").unwrap_or_else(|| t("Send", "Надіслати").to_owned());
        }
        b.sure = sure(&d.form.action, &b.text, &b.name);
        if d.form.buttons.iter().all(|o| (&o.text, &o.name, &o.value) != (&b.text, &b.name, &b.value)) {
            d.form.buttons.push(b);
        }
        // What follows explains the button, not a field.
        d.group.last = None;
    }

    /// All fields of a form that is never shown itself.
    pub(super) fn hidden_form(&self, e: El<'_, '_>) -> Form {
        let fields = e.find_all("input", "").filter_map(|i| Some(secret(&i.attr("name")?, i.attr("value").unwrap_or_default())));
        Form { action: self.href_of(&e, "action"), fields: fields.collect(), ..Form::default() }
    }

    pub(super) fn href_of(&self, e: &El<'_, '_>, attr: &str) -> String {
        e.attr(attr).map(|h| target(&h, &self.path)).unwrap_or_default()
    }

    // ---- what the site's script sends without a form ----

    /// A small form with fixed fields and one button.
    pub(super) fn small(&mut self, action: &str, fields: &[(&str, String)], text: String, main: bool) {
        if text.is_empty() || action.is_empty() {
            return;
        }
        let mut list = vec![secret("csrf_token", String::new())];
        list.extend(fields.iter().filter(|f| f.0 != "csrf_token").map(|(k, v)| secret(k, v.clone())));
        let button = Button { sure: sure(action, &text, ""), text, main, ..Button::default() };
        self.flush();
        self.put(Block::Form(Form { action: action.to_owned(), fields: list, buttons: vec![button], ..Form::default() }));
    }

    /// `form-ajax-simple`: `data-fields` go to `data-action`.
    pub(super) fn deed(&mut self, e: El<'_, '_>) {
        let action = self.href_of(&e, "data-action");
        let raw = e.attr("data-fields").unwrap_or_default();
        let mut fields: Vec<(String, String)> = vec![];
        match serde_json::from_str::<Value>(&raw) {
            Ok(Value::Object(o)) => {
                for (k, v) in o {
                    let v = match v {
                        Value::Bool(b) => b.to_string(),
                        v => scalar(&v).unwrap_or_default(),
                    };
                    fields.push((k, v));
                }
            }
            _ => fields.extend(raw.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_owned(), v.to_owned()))),
        }
        let fields: Vec<(&str, String)> = fields.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        self.small(&action, &fields, self.link_text(&e), e.has_class("btn-primary"));
    }

    pub(super) fn notice(&mut self, e: El<'_, '_>) {
        let on = e.attr_raw("data-active") == Some("1");
        let channel = e.attr("data-channel").unwrap_or_default();
        self.small("account/noticeChannel", &[("channel", channel), ("active", (!on).to_string())], self.words(&e), false);
    }

    pub(super) fn transaction(&mut self, e: El<'_, '_>) {
        let id = e.attr("data-id").unwrap_or_default();
        for b in e.find_all("button", "") {
            let action = b.attr("data-action").unwrap_or_default();
            self.small("users/transactionAction", &[("id", id.clone()), ("action", action)], self.words(&b), false);
        }
    }

    /// A row of positions of which one is chosen. `user` is set for the trade lock.
    pub(super) fn switch(&mut self, e: El<'_, '_>, user: i64) {
        let radios: Vec<El<'_, '_>> = e.find_all("", "megaswitch-radio").collect();
        let options = radios.iter().map(|r| (r.attr("data-value").unwrap_or_default(), self.words(r))).collect();
        let now = radios.iter().find(|r| r.has_class("active")).and_then(|r| r.attr("data-value")).unwrap_or_default();
        let (action, name) = match user {
            0 => (self.href_of(&e, "data-url"), "response"),
            _ => ("trade/tradeLockSettings".to_owned(), "mode"),
        };
        if radios.is_empty() || action.is_empty() {
            return;
        }
        let mut fields = vec![secret("csrf_token", String::new())];
        if user != 0 {
            fields.push(secret("userId", user.to_string()));
        }
        if let Some(Value::Object(o)) = e.attr("data-params").and_then(|p| serde_json::from_str(&p).ok()) {
            fields.extend(o.iter().filter_map(|(k, v)| Some(secret(k, scalar(v)?))));
        }
        fields.push(Field { name: name.to_owned(), value: now, kind: FieldKind::Choice(options), ..Field::default() });
        let button = Button { text: t("Save", "Зберегти").to_owned(), ..Button::default() };
        self.flush();
        self.put(Block::Form(Form { action, fields, buttons: vec![button], ..Form::default() }));
    }

    pub(super) fn avatar(&mut self, _: El<'_, '_>) {
        let field = Field {
            name: "file".into(),
            label: t("Profile picture", "Фото профілю").to_owned(),
            kind: FieldKind::Picture("file/avatar".into()),
            ..Field::default()
        };
        self.flush();
        self.put(Block::Form(Form { fields: vec![field], ..Form::default() }));
    }

    /// The pictures of an offer: the field holds their numbers, `12,34`.
    pub(super) fn pictures(&mut self, e: El<'_, '_>) {
        self.flush();
        let ids: Vec<String> =
            e.find_all("", "").filter_map(|x| x.attr("data-file-id")).filter(|i| i != "0" && !i.is_empty()).collect();
        let own =
            e.find_all("input", "").find(|i| i.attr_raw("type") != Some("file") && i.attr("name").is_some_and(|n| !n.is_empty()));
        let value = own.and_then(|i| i.attr("value")).filter(|v| !v.is_empty()).unwrap_or_else(|| ids.join(","));
        let Some(d) = &mut self.form else { return };
        d.form.fields.push(Field {
            name: own.and_then(|i| i.attr("name")).unwrap_or_else(|| "fields[images]".into()),
            label: if d.group.label.is_empty() {
                t("Pictures", "Зображення").to_owned()
            } else {
                d.group.label.clone()
            },
            help: std::mem::take(&mut d.group.help),
            value,
            kind: FieldKind::Picture("file/addOfferImage".into()),
            needs: d.group.needs.clone(),
            ..Field::default()
        });
        d.group.used = true;
        d.group.last = Some(d.form.fields.len() - 1);
    }

    /// Buttons of which one is chosen; a hidden field takes the value.
    pub(super) fn radio_box(&mut self, e: El<'_, '_>) {
        self.flush();
        let options: Vec<(String, String)> =
            e.find_all("button", "").map(|b| (b.attr("value").unwrap_or_default(), self.words(&b))).collect();
        let field = e.find_all("input", "").find(|i| i.attr("name").is_some_and(|n| !n.is_empty()));
        let Some(d) = &mut self.form else { return };
        let Some(field) = field.filter(|_| !options.is_empty()) else { return };
        d.form.fields.push(Field {
            name: field.attr("name").unwrap_or_default(),
            label: d.group.label.clone(),
            help: std::mem::take(&mut d.group.help),
            value: field.attr("value").unwrap_or_default(),
            kind: FieldKind::Choice(options),
            needs: d.group.needs.clone(),
            ..Field::default()
        });
        d.group.used = true;
        d.group.last = Some(d.form.fields.len() - 1);
    }

    /// Confirming a phone number goes in steps, which `mode` tells apart.
    pub(super) fn phone_steps(&mut self, e: El<'_, '_>) {
        let step = |p: El<'_, '_>| {
            p.attr_raw("class")?.split_ascii_whitespace().find_map(|c| c.strip_prefix("page-")).map(str::to_owned)
        };
        let name = |s: String| {
            let text = match s.as_str() {
                "phone" => t("Phone number", "Номер телефону").to_owned(),
                "code" => t("The code I got", "Код, який надійшов").to_owned(),
                other => other.to_owned(),
            };
            (s, text)
        };
        let steps: Vec<(String, String)> = e.find_all("", "page").filter_map(step).map(name).collect();
        let now = e.find_all("input", "").find(|i| i.attr_raw("name") == Some("mode")).and_then(|i| i.attr("value"));
        let (Some(d), Some(now)) = (&mut self.form, now) else { return };
        if steps.len() > 1 {
            let label = t("Step", "Крок").to_owned();
            d.form.fields.push(Field {
                name: "mode".into(),
                label,
                value: now,
                kind: FieldKind::Choice(steps),
                ..Field::default()
            });
        }
    }

    pub(super) fn captcha(&mut self) {
        if std::mem::replace(&mut self.asked_captcha, true) {
            return;
        }
        self.flush();
        let mut spans = plain(&format!("{} ", captcha_text()));
        let link = absolute(format!("/{}", self.path));
        spans.push(Span { text: t("Open the page", "Відкрити сторінку").to_owned(), link, ..Span::default() });
        self.put(Block::Note(true, spans));
    }

    /// Withdrawing money. The site's script builds this form from `data-data`.
    pub(super) fn withdraw(&mut self, e: El<'_, '_>) {
        self.flush();
        let data: Value = e.attr("data-data").and_then(|d| serde_json::from_str(&d).ok()).unwrap_or_default();
        let (Some(form), Some(currencies)) = (e.find("form", ""), data["currencies"].as_object()) else {
            return self.block(e, &Span::default());
        };
        let known = ["preview", "currency_id", "ext_currency_id", "wallet", "amount_int", "amount_ext", "twofactor_code"];
        let mut fields: Vec<Field> = vec![];
        for i in form.find_all("input", "").filter(|i| i.attr_raw("type") == Some("hidden")) {
            let name = i.attr("name").unwrap_or_default();
            if !known.contains(&name.as_str()) && !name.is_empty() {
                fields.push(secret(&name, i.attr("value").unwrap_or_default()));
            }
        }
        let usable: Vec<(&String, &Value)> =
            currencies.iter().filter(|c| c.1["channels"].as_array().is_some_and(|l| !l.is_empty())).collect();
        if usable.is_empty() {
            return self.put(Block::Text(muted(t("There is nothing to withdraw yet", "Поки що немає чого виводити"))));
        }
        let now = form.find_all("", "").find(|x| x.attr_raw("name") == Some("currency_id"));
        let now = now.and_then(|x| {
            x.attr("value").or_else(|| x.find_all("option", "").find(|o| o.attr_raw("selected").is_some())?.attr("value"))
        });
        let named = |id: &str, v: &Value| (id.to_owned(), v["name"].as_str().unwrap_or(id).to_owned());
        fields.push(Field {
            name: "currency_id".into(),
            label: t("From the balance in", "З балансу в").to_owned(),
            value: now.filter(|n| usable.iter().any(|c| c.0 == n)).unwrap_or_else(|| usable[0].0.clone()),
            kind: FieldKind::Choice(usable.iter().map(|(id, v)| named(id, v)).collect()),
            ..Field::default()
        });
        let mut ways: Vec<String> = vec![];
        for (id, v) in &usable {
            let channels: Vec<&Value> = v["channels"].as_array().into_iter().flatten().collect();
            let code = |c: &Value| scalar(&c["extCurrency"]).unwrap_or_default();
            let fee = |c: &&Value| {
                let info = c["feeInfo"].as_str().map(one_line).filter(|i| !i.is_empty());
                let name = c["name"].as_str().unwrap_or_default();
                (code(c), info.map_or_else(|| name.to_owned(), |i| format!("{name} ({i})")))
            };
            let first = channels.iter().find(|c| c["selected"].as_bool() == Some(true)).or(channels.first());
            ways.extend(channels.iter().map(|c| code(c)));
            fields.push(Field {
                name: "ext_currency_id".into(),
                label: t("Where to", "Куди").to_owned(),
                value: first.map(|c| code(c)).unwrap_or_default(),
                kind: FieldKind::Choice(channels.iter().map(fee).collect()),
                needs: (usable.len() > 1).then(|| ("currency_id".to_owned(), vec![(*id).clone()])),
                ..Field::default()
            });
        }
        ways.sort();
        ways.dedup();
        for way in &ways {
            let ext = &data["extCurrencies"][way.as_str()];
            let saved: Vec<&str> = ext["wallets"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let mut help = String::new();
            if saved.len() > 1 {
                help = format!("{}: {}", t("Saved", "Збережені"), saved.join(", "));
            }
            fields.push(Field {
                name: "wallet".into(),
                label: ext["walletName"].as_str().unwrap_or(t("Wallet", "Гаманець")).to_owned(),
                value: saved.first().copied().unwrap_or_default().to_owned(),
                help,
                needs: (ways.len() > 1).then(|| ("ext_currency_id".to_owned(), vec![way.clone()])),
                ..Field::default()
            });
        }
        if let Some(bank) = form.find("", "form-group-fps-bank").and_then(|g| g.find("select", "")) {
            let list = self.options(bank);
            fields.push(Field {
                name: bank.attr("name").unwrap_or_default(),
                label: t("Bank", "Банк").to_owned(),
                value: list.first().map(|o| o.0.clone()).unwrap_or_default(),
                kind: FieldKind::Choice(list),
                needs: Some(("ext_currency_id".into(), vec!["fps".into()])),
                ..Field::default()
            });
        }
        // The site sends one of the two amounts and works out the other.
        fields.push(Field {
            name: "amount_int".into(),
            label: t("Amount to take from the balance", "Скільки списати з балансу").to_owned(),
            ..Field::default()
        });
        if form.find_all("input", "").any(|i| i.attr_raw("name") == Some("twofactor_code")) {
            fields.push(Field {
                name: "twofactor_code".into(),
                label: t("Two-factor code", "Код двофакторної автентифікації").to_owned(),
                help: t("Only if it is switched on", "Лише якщо її увімкнено").to_owned(),
                ..Field::default()
            });
        }
        let action = self.href_of(&form, "action");
        let go = t("Withdraw", "Вивести").to_owned();
        let buttons = vec![
            Button {
                text: t("Check", "Перевірити").to_owned(), name: "preview".into(), value: "1".into(), ..Button::default()
            },
            Button { sure: sure("withdraw", &go, ""), text: go, name: "preview".into(), main: true, ..Button::default() },
        ];
        let title = t("Withdraw money", "Вивести гроші").to_owned();
        self.put(Block::Form(Form { action, title, fields, buttons, ..Form::default() }));
    }
}
