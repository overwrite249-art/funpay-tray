//! Turns FunPay's HTML into `site::Page`.
//!
//! It knows FunPay's class names, but does not depend on knowing a page: what
//! means nothing to it still comes out as text, links and forms in their order.
mod forms;

use crate::html::{Doc, El, Part, decode};
use crate::i18n::{reviews, t};
use crate::model::clean_text;
use crate::parse::{absolute, css_url, int, message};
use crate::site::*;
use serde_json::Value;
use std::collections::HashMap;

/// More rows than this only cost memory; the page says how many are left out.
const ROWS: usize = 400;
/// Marks the end of a block inside collected text; `\n` is a real `<br>`.
const SOFT: char = '\r';
/// Things without meaning here, or a second copy for small screens.
const SKIP: &[&str] = &[
    "hidden",
    "visible-xs",
    "visible-xxs",
    "visible-xs-block",
    "visible-xs-inline-block",
    "sr-only",
    "caret",
    "cd",
    "chat-promo",
    "dyn-table-continue",
    "glyphicon",
    "js-chat-top",
    "lazyload-more",
    "nav-abc",
    "payment-logo",
    "popover-content",
    "rules-test",
    "tc-go",
    "tc-visible-inside",
    "banner-cookie-consent",
    "modal-cookie-consent",
];
const MUTED: &[&str] = &[
    "text-muted",
    "text-light",
    "help-block",
    "label",
    "media-user-status",
    "tc-date-left",
    "tc-payment-number",
    "chat-msg-date",
    "seller-promo-note",
];
const BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "center",
    "div",
    "dd",
    "dl",
    "dt",
    "fieldset",
    "figure",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "legend",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "tr",
    "ul",
];

pub fn read(html: &str, path: &str) -> Page {
    // Some addresses answer with JSON that carries the HTML.
    if let Some(v) = object(html) {
        let a = from_json(&v, path);
        let words = if a.error.is_empty() { &a.message } else { &a.error };
        let note = || Block::Note(!a.error.is_empty(), vec![Span { text: words.clone(), ..Span::default() }]);
        return a.page.unwrap_or_else(|| Page {
            path: path.to_owned(),
            blocks: if words.is_empty() { vec![] } else { vec![note()] },
            ..Page::default()
        });
    }
    convert(html, path)
}

/// What FunPay answered to a form: JSON as its own script reads it, or HTML.
pub fn answer(text: &str, path: &str) -> Posted {
    match object(text) {
        Some(v) => from_json(&v, path),
        None if text.trim().is_empty() => Posted::default(),
        None => match pay_form(text) {
            Some(pay) => Posted { pay: Some(pay), ..Posted::default() },
            None => Posted { page: Some(convert(text, path)), ..Posted::default() },
        },
    }
}

fn object(text: &str) -> Option<Value> {
    text.trim_start().starts_with('{').then(|| serde_json::from_str(text).ok()).flatten()
}

fn from_json(v: &Value, path: &str) -> Posted {
    let yes = |k: &str| match &v[k] {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty() && s != "0",
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    };
    let words = |s: &str| clean_text(&Doc::plain(s));
    let text = |k: &str| v[k].as_str().map(words).unwrap_or_default();
    let errors: Vec<(String, String)> = match &v["errors"] {
        Value::Array(list) => list
            .iter()
            .filter_map(|e| Some((scalar(&e[0]).unwrap_or_default(), words(e[1].as_str().or_else(|| e.as_str())?))))
            .collect(),
        Value::Object(o) => o.iter().filter_map(|(k, e)| Some((k.clone(), words(e.as_str()?)))).collect(),
        _ => vec![],
    };
    let mut p = Posted { errors, file: int(&v["fileId"]), ..Posted::default() };
    if yes("twofactor_error") {
        p.error = text("twofactor_msg");
    }
    let refused = yes("error") || yes("twofactor_error") || !p.errors.is_empty();
    if refused && p.error.is_empty() {
        p.error = message(v).map(|m| words(&m)).filter(|m| !m.is_empty()).unwrap_or_else(|| {
            let check = t("Check the marked fields", "Перевірте позначені поля");
            if p.errors.is_empty() { t("FunPay refused this", "FunPay відмовив") } else { check }.to_owned()
        });
    }
    if yes("captcha") {
        p.error = captcha_text().to_owned();
    }
    if let Some(url) = v["url"].as_str().filter(|u| !u.is_empty()) {
        p.to = match target(url, path) {
            to if to.is_empty() && local(url).is_some() => absolute("/".into()),
            to => to,
        };
    }
    if p.error.is_empty() {
        p.message = text("msg");
        p.pay = v["form"].as_str().and_then(pay_form);
        // Setting up two-factor sign-in: the key for the authenticator app.
        if let Some(key) = v["secretFormatted"].as_str().or_else(|| v["secret"].as_str()) {
            p.message = format!("{}: {key}", t("Key for the authenticator app", "Ключ для застосунку автентифікації"));
        }
        // A withdrawal that FunPay has only worked out so far.
        if let (Some(from), Some(to)) = (scalar(&v["amount_int"]), scalar(&v["amount_ext"]))
            && p.to.is_empty()
        {
            let wallet = text("wallet");
            p.message = match crate::i18n::is_ukrainian() {
                true => format!("З балансу спишеться {from}, на {wallet} надійде {to}"),
                false => format!("{from} leaves your balance, {to} arrives at {wallet}"),
            };
        }
        if v["mode"].as_str() == Some("code") {
            p.message = t("FunPay has sent a code. Enter it here.", "FunPay надіслав код. Введіть його тут.").to_owned();
        }
    }
    let html = |k: &str| v[k].as_str().or_else(|| v[k]["desktop"].as_str()).filter(|h| h.contains('<'));
    p.page = ["content", "modal", "html", "data"].iter().find_map(|k| html(k)).map(|h| convert(h, path));
    if p.page.is_none() && yes("methods") {
        p.page = Some(Page { path: path.to_owned(), blocks: vec![Block::Table(methods(&v["methods"]))], ..Page::default() });
    }
    let silent = p.to.is_empty() && p.error.is_empty() && p.page.is_none() && p.pay.is_none();
    p.again = silent && path.trim_matches('/') == "orders/new";
    p
}

fn scalar(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned).or_else(|| v.is_number().then(|| v.to_string()))
}

/// What buyers pay by each payment method, from `lots/calc` and `chips/calc`.
fn methods(v: &Value) -> Table {
    let list: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(o) => o.values().collect(),
        _ => vec![],
    };
    let row = |m: &&Value| {
        let price = format!("{} {}", scalar(&m["price"])?, m["unit"].as_str().unwrap_or_default());
        let name = Cell { text: m["name"].as_str()?.to_owned(), ..Cell::default() };
        Some(Row { cells: vec![name, Cell { text: price.trim().to_owned(), right: true, ..Cell::default() }], ..Row::default() })
    };
    Table { rows: list.iter().filter_map(row).collect(), ..Table::default() }
}

/// A form that leads to another site, such as a payment provider's.
fn pay_form(html: &str) -> Option<Form> {
    let doc = Doc::parse(html);
    let far = |f: &El<'_, '_>| f.attr("action").is_some_and(|a| a.trim().starts_with("https://") && local(&a).is_none());
    let form = doc.find_all("form", "").find(far)?;
    let fields = form.find_all("", "").filter(|e| matches!(e.tag(), "input" | "textarea" | "select")).filter_map(|e| {
        let name = e.attr("name").filter(|n| !n.is_empty())?;
        let value = if e.tag() == "textarea" { e.text() } else { e.attr("value").unwrap_or_default() };
        Some(Field { name, value, kind: FieldKind::Hidden, ..Field::default() })
    });
    Some(Form {
        action: form.attr("action")?.trim().to_owned(),
        get: !form.attr_raw("method").is_some_and(|m| m.eq_ignore_ascii_case("post")),
        fields: fields.collect(),
        buttons: vec![Button {
            text: t("Go to payment", "Перейти до оплати").to_owned(), main: true, ..Button::default()
        }],
        ..Form::default()
    })
}

/// Where a link leads: a path on FunPay, a full address elsewhere, or nothing.
fn target(href: &str, path: &str) -> String {
    let h = href.trim();
    if h.starts_with('?') {
        return format!("{}{h}", path.split('?').next().unwrap_or_default());
    }
    match local(h) {
        // Only another place on the same page.
        Some(p) if h.contains('#') && p.trim_end_matches('/') == path.trim_end_matches('/') => String::new(),
        Some(p) => p,
        None if h.starts_with("https://") || h.starts_with("http://") => h.to_owned(),
        None if h.starts_with("//") => format!("https:{h}"),
        None => String::new(),
    }
}

fn captcha_text() -> &'static str {
    t(
        "FunPay asks to prove here that you are not a robot. That only works in the browser.",
        "FunPay просить тут підтвердити, що ви не робот. Це можливо лише в браузері.",
    )
}

fn has_any(e: &El<'_, '_>, list: &[&str]) -> bool {
    e.attr_raw("class").is_some_and(|c| c.split_ascii_whitespace().any(|x| list.contains(&x)))
}

fn hidden(e: &El<'_, '_>) -> bool {
    e.has_class("hidden") || e.attr_raw("style").is_some_and(|s| s.replace(' ', "").contains("display:none"))
}

fn skip(e: &El<'_, '_>) -> bool {
    matches!(e.tag(), "script" | "style" | "noscript" | "template" | "header" | "footer" | "svg" | "iframe" | "canvas" | "audio")
        || has_any(e, SKIP)
        || hidden(e)
}

fn takes_input(e: &El<'_, '_>) -> bool {
    matches!(e.tag(), "input" | "select" | "textarea")
}

/// `ratingN` or `rating-N` anywhere in an element's stars.
fn stars(e: El<'_, '_>) -> Option<u8> {
    let number = |c: &str| c.strip_prefix("rating")?.trim_start_matches('-').parse().ok().filter(|n| (1..=5).contains(n));
    let of = |x: El<'_, '_>| x.attr_raw("class")?.split_ascii_whitespace().find_map(number);
    of(e).or_else(|| e.find_all("", "").find_map(of))
}

fn stars_text(n: u8) -> String {
    format!("{n} ★")
}

/// Joins pieces of text and leaves only the white space people see.
fn tidy(raw: Vec<Span>) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let (mut hard, mut soft, mut space) = (0, false, false);
    for s in raw {
        let mut text = String::new();
        for c in s.text.chars() {
            match c {
                '\n' => hard += 1,
                SOFT => soft = true,
                '\u{2060}'..='\u{2064}' | '\u{200b}' | '\u{feff}' | '\u{ad}' => {}
                c if c.is_whitespace() => space = true,
                c => {
                    let gap = match (hard, soft, space) {
                        (2.., ..) => "\n\n",
                        (1, ..) | (0, true, _) => "\n",
                        (0, false, true) => " ",
                        _ => "",
                    };
                    (hard, soft, space) = (0, false, false);
                    match out.last_mut() {
                        // Not into a link, where it would be underlined.
                        Some(last) if text.is_empty() && last.link.is_empty() => last.text.push_str(gap),
                        None if text.is_empty() => {}
                        _ => text.push_str(gap),
                    }
                    text.push(c);
                }
            }
        }
        if text.is_empty() {
            continue;
        }
        out.push(Span { text, ..s });
    }
    join_same(out)
}

fn join_same(spans: Vec<Span>) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::with_capacity(spans.len());
    for s in spans {
        match out.last_mut() {
            Some(l) if (l.bold, l.muted, &l.link) == (s.bold, s.muted, &s.link) => l.text.push_str(&s.text),
            _ => out.push(s),
        }
    }
    out
}

fn join(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn plain(text: &str) -> Vec<Span> {
    vec![Span { text: text.to_owned(), ..Span::default() }]
}

fn muted(text: &str) -> Vec<Span> {
    vec![Span { text: text.to_owned(), muted: true, ..Span::default() }]
}

fn strong(text: &str) -> Vec<Span> {
    vec![Span { text: text.to_owned(), bold: true, ..Span::default() }]
}

fn secret(name: &str, value: String) -> Field {
    // The service puts the session's own token in.
    let value = if name == "csrf_token" { String::new() } else { value };
    Field { name: name.to_owned(), value, kind: FieldKind::Hidden, ..Field::default() }
}

/// What to ask before a form goes out that moves money, deletes or publishes.
fn sure(action: &str, button: &str, name: &str) -> String {
    let a = action.to_ascii_lowercase();
    let has = |w: &str| a.contains(w);
    let text = if name == "deleted" || has("delete") {
        t("Delete this for good?", "Видалити назавжди?")
    } else if has("refund") {
        t(
            "Return all the money for this order to the buyer? This cannot be undone.",
            "Повернути покупцю всі гроші за це замовлення? Скасувати це не можна.",
        )
    } else if has("orders/new") {
        t(
            "Place this order? FunPay takes the money from your balance or leads to the payment page.",
            "Оформити це замовлення? FunPay спише гроші з балансу або відкриє сторінку оплати.",
        )
    } else if has("orders/complete") || has("orders/confirm") {
        t(
            "Confirm that everything was received? The seller gets the money, and this cannot be undone.",
            "Підтвердити, що все отримано? Продавець отримає гроші, скасувати це не можна.",
        )
    } else if has("withdraw") || has("payout") {
        t("Withdraw this money from your balance?", "Вивести ці гроші з балансу?")
    } else if has("offersave") || has("saveoffers") {
        t("Save? Buyers see the changes at once.", "Зберегти? Покупці одразу побачать зміни.")
    } else if has("payment") || has("premium") || has("/pay") {
        t("Go on to the payment?", "Перейти до оплати?")
    } else if has("transactionaction") || has("deal/") {
        return format!("{}: “{button}”?", t("Do this with the money", "Виконати дію з грошима"));
    } else {
        ""
    };
    text.to_owned()
}

/// A form while its fields are being collected.
#[derive(Default)]
struct Draft {
    form: Form,
    group: Group,
    /// Text of `<label for=...>` by the id of its field.
    labels: HashMap<String, String>,
    /// A heading inside the form, for the next field.
    heading: String,
    /// When a field of `lot-fields` is shown.
    needs: HashMap<String, Option<(String, Vec<String>)>>,
    /// Options of `js-linked-lists-to`: the first list's name, and per value of it.
    linked: Linked,
    /// Inside something hidden, where texts are only templates.
    veiled: bool,
    /// What stands between and below the fields.
    after: Vec<Block>,
}

/// The `form-group` around a field.
#[derive(Clone, Default)]
struct Group {
    inside: bool,
    label: String,
    used: bool,
    help: String,
    last: Option<usize>,
    needs: Option<(String, Vec<String>)>,
}

/// A field and, for each of its values, the choices another one then has.
type Linked = (String, Vec<(String, Vec<(String, String)>)>);

#[derive(Default)]
struct Reader {
    path: String,
    title: String,
    out: Vec<Block>,
    line: Vec<Span>,
    /// Bullet or number for the next line.
    mark: String,
    depth: usize,
    form: Option<Draft>,
    /// The form that loads more rows; the filter of the reviews uses it too.
    table_form: Option<Form>,
    chat: String,
    chat_name: String,
    me: i64,
    offer: bool,
    rated: bool,
    fragment: bool,
    asked_captcha: bool,
    /// Names of the page's own tabs by the id of their content.
    tabs: Vec<(String, String)>,
}

fn convert(html: &str, path: &str) -> Page {
    let doc = Doc::parse(html);
    let content = doc.elements().find(|e| e.attr_raw("id") == Some("content"));
    let body = doc.find("body", "");
    let data = body.and_then(|b| b.attr("data-app-data")).and_then(|d| serde_json::from_str::<Value>(&d).ok());
    let mut r = Reader {
        path: path.to_owned(),
        me: data.map_or(0, |d| int(if d.is_array() { &d[0]["userId"] } else { &d["userId"] })),
        offer: ["lots/offer?", "chips/offer?"].iter().any(|p| path.starts_with(p)),
        fragment: content.is_none() && body.is_none(),
        ..Reader::default()
    };
    let more = doc.find_all("button", "dyn-table-continue").next().map(|b| r.words(&b)).unwrap_or_default();
    let st = Span::default();
    r.table_form = doc.find("form", "dyn-table-form").map(|f| r.hidden_form(f));
    match content.or(body) {
        Some(c) => r.walk(c.children(), &st),
        None => r.walk(doc.children(), &st),
    }
    // Dialogs may stand beside the content.
    if let Some(c) = content {
        for m in doc.after(&c).filter(|e| e.has_class("modal")) {
            r.element(m, &st);
        }
    }
    r.flush();
    let next = |f: &Form| f.fields.iter().any(|f| f.name == "continue" && !f.value.is_empty());
    // An answer with further rows may carry only the mark for the next ones.
    let bare = || {
        let mark = doc.find_all("input", "").find(|i| i.attr_raw("name") == Some("continue"))?;
        Some(Form { action: path.to_owned(), fields: vec![secret("continue", mark.attr("value")?)], ..Form::default() })
    };
    let more = r.table_form.take().or_else(bare).filter(next).map(|mut f| {
        let text = if more.is_empty() { t("Show more", "Показати ще").to_owned() } else { more };
        f.buttons = vec![Button { text, ..Button::default() }];
        f
    });
    if r.title.is_empty()
        && let Some(title) = doc.find("title", "")
    {
        let title = one_line(&title.text());
        r.title = title.trim_end_matches("/ FunPay").trim().to_owned();
    }
    while r.out.last() == Some(&Block::Line) {
        r.out.pop();
    }
    Page { path: r.path, title: r.title, blocks: r.out, more, chat: r.chat, chat_name: r.chat_name }
}

impl Reader {
    // ---- text ----

    /// The text of an element, with links and emphasis.
    fn spans(&self, e: &El<'_, '_>) -> Vec<Span> {
        let mut raw = vec![];
        self.inline(e.children(), &Span::default(), &mut raw);
        tidy(raw)
    }

    fn words(&self, e: &El<'_, '_>) -> String {
        one_line(&join(&self.spans(e)))
    }

    fn style(&self, e: &El<'_, '_>, st: &Span) -> Span {
        let mut s = st.clone();
        s.bold |= matches!(e.tag(), "b" | "strong" | "th") || e.has_class("text-bold");
        s.muted |= e.tag() == "small" || has_any(e, MUTED);
        let href = if e.tag() == "a" { "href" } else { "data-href" };
        if (e.tag() == "a" || e.has_class("pseudo-a"))
            && let Some(h) = e.attr(href)
        {
            s.link = target(&h, &self.path);
        }
        s
    }

    fn inline<'d, 'a: 'd>(&self, parts: impl Iterator<Item = Part<'d, 'a>>, st: &Span, out: &mut Vec<Span>) {
        for p in parts {
            match p {
                Part::Text(s) => out.push(Span { text: decode(s).replace(['\n', SOFT], " "), ..st.clone() }),
                Part::El(e) => {
                    let mut add = |c: &str| out.push(Span { text: c.to_owned(), ..st.clone() });
                    if e.tag() == "br" {
                        add("\n");
                    }
                    if skip(&e) || matches!(e.tag(), "br" | "img" | "input" | "select" | "textarea" | "button") {
                        continue;
                    }
                    if has_any(&e, &["rating", "rating-stars"]) {
                        if let Some(n) = stars(e) {
                            add(&stars_text(n));
                        }
                        continue;
                    }
                    let edge = match e.tag() {
                        "td" | "th" => " ".to_owned(),
                        tag if BLOCKS.contains(&tag) => SOFT.to_string(),
                        // Badges stand apart without a space in the source.
                        _ if e.has_class("label") => " ".to_owned(),
                        _ => String::new(),
                    };
                    add(&edge);
                    let inner: Vec<_> = e.children().collect();
                    self.inline(Box::new(inner.into_iter()) as Box<dyn Iterator<Item = _>>, &self.style(&e, st), out);
                    out.push(Span { text: edge, ..st.clone() });
                }
            }
        }
    }

    fn flush(&mut self) {
        let mut spans = tidy(std::mem::take(&mut self.line));
        if spans.is_empty() {
            return;
        }
        let mark = std::mem::take(&mut self.mark);
        if !mark.is_empty() {
            spans.splice(0..0, plain(&mark));
            spans = join_same(spans);
        }
        self.put(Block::Text(spans));
    }

    fn put(&mut self, b: Block) {
        let Some(d) = &mut self.form else {
            if !(b == Block::Line && matches!(self.out.last(), None | Some(Block::Line))) {
                self.out.push(b);
            }
            return;
        };
        if d.veiled {
            return;
        }
        let last = d.form.fields.iter().rposition(|f| f.kind != FieldKind::Hidden);
        let open = d.form.buttons.is_empty();
        match b {
            Block::Text(s) if open && s.iter().all(|s| s.link.is_empty()) => {
                let text = join(&s);
                if let Some(f) = d.group.last.or(if d.group.inside { None } else { last }).and_then(|i| d.form.fields.get_mut(i))
                {
                    add_line(&mut f.help, &text);
                } else if d.group.inside && d.group.label.is_empty() {
                    d.group.label = one_line(&text).trim_end_matches(':').to_owned();
                } else if d.group.inside {
                    add_line(&mut d.group.help, &text);
                } else {
                    self.out.push(Block::Text(s));
                }
            }
            Block::Heading(_, s) if open && last.is_some() => d.heading = s,
            Block::Line if last.is_some() => {}
            b if open && last.is_none() => self.out.push(b),
            b => d.after.push(b),
        }
    }

    // ---- blocks ----

    fn walk<'d, 'a: 'd>(&mut self, parts: impl Iterator<Item = Part<'d, 'a>>, st: &Span) {
        let parts: Vec<Part<'d, 'a>> = parts.collect();
        let row = |p: &Part<'d, 'a>| match p {
            Part::El(e) if e.has_class("tc-item") => Some(*e),
            _ => None,
        };
        let mut rows_done = false;
        for p in &parts {
            match p {
                Part::Text(s) => self.line.push(Span { text: decode(s).replace(['\n', SOFT], " "), ..st.clone() }),
                Part::El(_) if row(p).is_some() => {
                    // Further rows come without their table.
                    if !std::mem::replace(&mut rows_done, true) {
                        self.flush();
                        self.rows(None, parts.iter().filter_map(row).collect());
                    }
                }
                Part::El(e) => self.element(*e, st),
            }
        }
    }

    fn block(&mut self, e: El<'_, '_>, st: &Span) {
        self.flush();
        self.walk(e.children(), st);
        self.flush();
    }

    fn element(&mut self, e: El<'_, '_>, st: &Span) {
        let has = |c: &str| e.has_class(c);
        if self.form.is_some() && hidden(&e) && !has_any(&e, &["visible-xs", "visible-xxs"]) {
            return self.veiled(e, st);
        }
        if has("chat") {
            // Also where the site keeps it folded.
            return self.chat_box(e);
        }
        if skip(&e) {
            return;
        }
        if has("modal") {
            // Dialogs count if there is something to fill in.
            if self.fragment || e.find("form", "").is_some() || e.find("", "avatar-editor-container").is_some() {
                self.block(e, st);
            }
        } else if has("modal-title") && self.title.is_empty() && self.fragment {
            self.title = self.words(&e);
        } else if has("promo-game-item") {
            self.game(e);
        } else if has("review-container") {
            self.review(e);
        } else if has("dyn-table-filter") {
            self.filter(e);
        } else if has("dyn-table-form") {
            // Becomes `Page.more`.
        } else if has("tc") && self.form.is_some() && e.find_all("", "").any(|x| takes_input(&x)) {
            self.grid(e);
        } else if has("tc") {
            self.flush();
            let mut rows = vec![];
            tc_rows(e, &mut rows);
            self.rows(e.find("", "tc-header"), rows);
        } else if has("param-item") {
            self.param(e, st);
        } else if has("rating-value") || has("rating-full") {
            self.rating(e, "");
        } else if has("alert") {
            self.flush();
            let spans = self.spans(&e);
            if !spans.is_empty() {
                self.put(Block::Note(has_any(&e, &["alert-danger", "alert-warning"]), spans));
            }
            e.find_all("", "form-ajax-simple").for_each(|b| self.deed(b));
        } else if has("withdraw-box") {
            self.withdraw(e);
        } else if has("avatar-editor-container") {
            self.avatar(e);
        } else if has("attachments-box") && self.form.is_some() {
            self.pictures(e);
        } else if has("lot-field-radio-box") && self.form.is_some() {
            self.radio_box(e);
        } else if has("megaswitch") {
            self.switch(e, 0);
        } else if has("trade-lock-setting-box") {
            let user = e.attr("data-user").map_or(0, |u| u.trim().parse().unwrap_or(0));
            for p in e.children() {
                match p {
                    Part::El(c) if c.has_class("megaswitch") => self.switch(c, user),
                    Part::El(c) if c.find("", "megaswitch").is_some() => {
                        self.block_text_without(c, "megaswitch", st);
                        c.find_all("", "megaswitch").for_each(|s| self.switch(s, user));
                    }
                    Part::El(c) => self.element(c, st),
                    Part::Text(_) => {}
                }
            }
        } else if has("btn-notice-channel") {
            self.notice(e);
        } else if has("transaction-actions") {
            self.transaction(e);
        } else if has("form-ajax-simple") && e.tag() != "form" {
            self.deed(e);
        } else if has("qr-code-box") {
            if let Some(q) = e.attr("data-qr").filter(|q| !q.is_empty()) {
                self.flush();
                self.put(Block::Param(t("In the QR code", "У QR-коді").to_owned(), plain(&q)));
            }
        } else if has_any(&e, &["captcha", "cf-turnstile", "g-recaptcha"]) {
            self.captcha();
        } else if has("avatar-photo") {
            // Faces beside names are only decoration here.
            if let Some(url) = e.attr("style").and_then(|s| css_url(&s)).filter(|_| e.find("img", "").is_none()) {
                self.flush();
                self.put(Block::Image(url, String::new()));
            }
        } else if has("attachments-thumb") {
            let big = e.attr("href").map(|h| target(&h, &self.path)).unwrap_or_default();
            let small = e.attr("style").and_then(|s| css_url(&s)).unwrap_or_else(|| big.clone());
            self.flush();
            self.put(Block::Image(small, big));
        } else if has("media-left") && e.find("img", "").is_some() {
            // As above.
        } else if has("dropdown-toggle") && !e.attr("href").is_some_and(|h| !target(&h, &self.path).is_empty()) {
            // Only opens the menu, whose links follow.
        } else if has_any(
            &e,
            &[
                "counter-list",
                "dropdown-menu",
                "btn-group",
                "pagination",
                "nav",
                "nav-similar-games",
                "breadcrumb",
                "social-login",
            ],
        ) && self.links(e)
        {
            // Done.
        } else {
            self.tag(e, st);
        }
    }

    fn tag(&mut self, e: El<'_, '_>, st: &Span) {
        match e.tag() {
            "br" => self.line.push(Span { text: "\n".into(), ..st.clone() }),
            "h1" if self.title.is_empty() => self.head_line(e),
            _ if has_any(&e, &["promo-game-list-title", "title-mini"]) => {
                self.flush();
                let text = self.words(&e);
                self.put(Block::Heading(2, text));
            }
            tag @ ("h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
                self.flush();
                let spans = self.spans(&e);
                let level = tag.as_bytes()[1] - b'0';
                if spans.iter().any(|s| !s.link.is_empty()) {
                    self.put(Block::Text(spans.into_iter().map(|s| Span { bold: true, ..s }).collect()));
                } else if !spans.is_empty() {
                    self.put(Block::Heading(level, one_line(&join(&spans))));
                }
            }
            "table" => self.table(e),
            "ul" | "ol" => self.list(e, st),
            "dl" => self.pairs(e),
            "hr" => {
                self.flush();
                self.put(Block::Line);
            }
            "img" => {
                self.flush();
                let src = e.attr("src").map(absolute).filter(|s| s.starts_with("https://"));
                if let Some(src) = src.filter(|s| !s.contains("/img/layout/")) {
                    self.put(Block::Image(src, st.link.clone()));
                }
            }
            "a" => self.link(e, st),
            "form" if self.form.is_none() => self.form(e),
            "label" if self.form.is_some() => self.label(e),
            "input" | "select" | "textarea" => self.input(e, None),
            "button" => self.button(e),
            tag => {
                let st = self.style(&e, st);
                let block = BLOCKS.contains(&tag);
                if self.form.is_some() && self.form_part(e, &st) {
                    return;
                }
                if has_any(&e, &["rating", "rating-stars"]) {
                    if let Some(n) = stars(e) {
                        self.flush();
                        self.put(Block::Stars(n));
                    }
                    return;
                }
                if let Some(name) = self.tab_name(&e) {
                    self.flush();
                    self.put(Block::Heading(4, name));
                }
                if block {
                    self.block(e, &st);
                } else {
                    let edge = if e.has_class("label") { " " } else { "" };
                    self.line.push(Span { text: edge.into(), ..st.clone() });
                    self.walk(e.children(), &st);
                    self.line.push(Span { text: edge.into(), ..st });
                }
            }
        }
    }

    fn block_text_without(&mut self, e: El<'_, '_>, class: &str, st: &Span) {
        self.flush();
        for p in e.children() {
            match p {
                Part::El(c) if c.has_class(class) || c.find("", class).is_some() => {}
                Part::El(c) => self.element(c, st),
                Part::Text(s) => self.line.push(Span { text: decode(s), ..st.clone() }),
            }
        }
        self.flush();
    }

    fn tab_name(&self, e: &El<'_, '_>) -> Option<String> {
        let id = e.has_class("tab-pane").then(|| e.attr("id")).flatten()?;
        self.tabs.iter().find(|t| t.0 == id).map(|t| t.1.clone())
    }

    /// The page's title. Badges and what follows a line break stand below it.
    fn head_line(&mut self, e: El<'_, '_>) {
        self.flush();
        let (mut title, mut rest) = (vec![], vec![]);
        for p in e.children() {
            let later = match &p {
                Part::El(c) => c.tag() == "br" || c.tag() == "small" || has_any(c, MUTED),
                Part::Text(_) => false,
            };
            let to = if later || !rest.is_empty() { &mut rest } else { &mut title };
            self.inline(std::iter::once(p), &Span::default(), to);
        }
        self.title = one_line(&join(&tidy(title)));
        let rest = tidy(rest);
        if !rest.is_empty() {
            self.put(Block::Text(rest));
        }
    }

    fn param(&mut self, e: El<'_, '_>, st: &Span) {
        self.flush();
        let head = |c: &El<'_, '_>| matches!(c.tag(), "h3" | "h4" | "h5" | "h6" | "label" | "dt");
        let Some(h) = visible(e).first().copied().filter(head) else { return self.block(e, st) };
        let label = self.words(&h);
        if e.find("", "rating-value").is_some() {
            return self.rating(e, &label);
        }
        let rich = |x: El<'_, '_>| {
            takes_input(&x)
                || matches!(x.tag(), "form" | "table" | "img" | "button")
                || has_any(
                    &x,
                    &["attachments-list", "attachments-box", "tc", "review-container", "form-ajax-simple", "megaswitch"],
                )
        };
        let rest = e.children().skip_while(|p| !matches!(p, Part::El(c) if head(c))).skip(1);
        if !e.find_all("", "").any(rich) {
            let mut raw = vec![];
            self.inline(rest, st, &mut raw);
            let value = tidy(raw);
            if !value.is_empty() {
                self.put(Block::Param(label, value));
            }
            return;
        }
        if self.form.is_some() {
            return self.group(e, None, st);
        }
        self.put(Block::Heading(5, label));
        self.walk(rest, st);
        self.flush();
    }

    fn rating(&mut self, e: El<'_, '_>, label: &str) {
        self.flush();
        let pick = |class: &str| if e.has_class(class) { Some(e) } else { e.find("", class) };
        let count = pick("rating-full-count").or_else(|| e.find("", "text-mini")).map(|c| self.spans(&c));
        // A profile shows the same rating twice.
        if self.rated {
            if let Some(count) = count.filter(|c| !c.is_empty()) {
                self.put(Block::Text(count));
            }
        } else {
            if let Some(v) = pick("rating-value") {
                let mut spans = strong(&self.words(&v));
                if let Some(count) = count.filter(|c| !c.is_empty()) {
                    spans.extend(plain(", "));
                    spans.extend(count.into_iter().map(|s| Span { text: one_line(&s.text), ..s }));
                }
                let label = if label.is_empty() { t("Rating", "Рейтинг") } else { label };
                self.put(Block::Param(label.to_owned(), spans));
            }
            if let Some(full) = pick("rating-full") {
                let share = |n: u8| {
                    let bar = full.find("", &format!("rating-full-item{n}"))?;
                    let style = bar.find_all("", "").find_map(|x| x.attr_raw("style"))?;
                    Some(format!("{} {}%", stars_text(n), style.split_once("width:")?.1.split('%').next()?.trim()))
                };
                let shares: Vec<String> = (1..=5).rev().filter_map(share).collect();
                if !shares.is_empty() {
                    self.put(Block::Text(muted(&shares.join("   "))));
                }
                self.rated = true;
            }
        }
        if let Some(f) = e.find("", "dyn-table-filter") {
            self.filter(f);
        }
    }

    /// Choosing only some of the rows, such as reviews with one star.
    fn filter(&mut self, e: El<'_, '_>) {
        let Some(mut f) = self.table_form.clone() else { return };
        let option = |a: El<'_, '_>| Some((a.attr("data-value")?, self.words(&a)));
        let options: Vec<_> = e.find_all("a", "").filter_map(option).collect();
        f.fields.iter_mut().filter(|f| f.name == "continue").for_each(|f| f.value.clear());
        let Some(field) = f.fields.iter_mut().find(|f| f.name == "filter") else { return };
        if options.is_empty() {
            return;
        }
        field.label = t("Show", "Показати").to_owned();
        field.kind = FieldKind::Choice(options);
        f.buttons = vec![Button { text: t("Apply", "Застосувати").to_owned(), ..Button::default() }];
        self.flush();
        self.put(Block::Form(f));
    }

    fn review(&mut self, e: El<'_, '_>) {
        self.flush();
        let get = |class: &str| e.find("", class).map(|x| self.spans(&x)).unwrap_or_default();
        let mut g = vec![];
        let mut who: Vec<Span> = get("media-user-name").into_iter().map(|s| Span { bold: true, ..s }).collect();
        let order = get("review-item-order");
        if !who.is_empty() && !order.is_empty() {
            who.extend(plain("  "));
        }
        who.extend(order.into_iter().map(|s| Span { text: one_line(&s.text), ..s }));
        if !who.is_empty() {
            g.push(Block::Text(who));
        }
        if let Some(n) = e.find("", "review-item-rating").or_else(|| e.find("", "rating")).and_then(stars) {
            g.push(Block::Stars(n));
        }
        let when = [join(&get("review-item-date")), join(&get("review-item-detail"))].map(|s| one_line(&s));
        let when = when.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        if !when.is_empty() {
            g.push(Block::Text(muted(&when)));
        }
        let text = get("review-item-text");
        if !text.is_empty() {
            g.push(Block::Text(text));
        }
        let mut reply = get("review-compiled-reply");
        if !reply.is_empty() {
            reply.splice(0..0, muted(&format!("{}: ", t("Seller's answer", "Відповідь продавця"))));
            g.push(Block::Text(reply));
        }
        if !g.is_empty() {
            self.put(Block::Group(g));
        }
    }

    /// Leaves the chat to the app's own chat page and only notes with whom it is.
    fn chat_box(&mut self, e: El<'_, '_>) {
        self.flush();
        let num = |v: Option<String>| v.and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0);
        let who = e.find("", "chat-header").and_then(|h| h.find("", "media-user-name"));
        let link =
            who.and_then(|w| w.find("a", "")).and_then(|a| a.attr("href")).map(|h| target(&h, &self.path)).unwrap_or_default();
        let other = match num(e.attr("data-seller")) {
            0 => num(link.strip_prefix("users/").map(|u| u.trim_end_matches('/').to_owned())),
            id => id,
        };
        if self.chat.is_empty() {
            self.chat = e.attr("data-name").unwrap_or_default();
            if self.chat.is_empty() && self.me != 0 && other != 0 && self.me != other {
                self.chat = format!("users-{}-{}", self.me.min(other), self.me.max(other));
            }
            self.chat_name = who.map(|w| self.words(&w)).unwrap_or_default();
        }
        // A profile says it all above the chat already.
        let own = |p: &str| p.split('?').next().unwrap_or_default().trim_end_matches('/').to_owned();
        let Some(who) = who.filter(|_| other != 0 && own(&link) != own(&self.path)) else { return };
        let mut spans = vec![Span { text: self.words(&who), bold: true, link, ..Span::default() }];
        for class in ["media-user-status", "seller-promo-desc"] {
            if let Some(s) = e.find("", class).map(|s| self.words(&s)).filter(|s| !s.is_empty()) {
                spans.extend(muted(&format!(", {s}")));
            }
        }
        let label = if self.offer { t("Seller", "Продавець") } else { t("Chat with", "Чат з") };
        self.put(Block::Param(label.to_owned(), spans));
    }

    /// One group per game, or per region of it, always a heading and its sections.
    fn game(&mut self, e: El<'_, '_>) {
        self.flush();
        let regions: Vec<(String, String)> =
            e.find_all("button", "").filter_map(|b| Some((b.attr("data-id")?, self.words(&b)))).collect();
        let titles: Vec<El<'_, '_>> = e.find_all("", "game-title").collect();
        let lists: Vec<El<'_, '_>> = e.find_all("ul", "").collect();
        for (i, title) in titles.iter().enumerate() {
            let id = title.attr("data-id");
            let mut name = self.words(title);
            if let Some(r) = regions.iter().find(|r| Some(&r.0) == id.as_ref()) {
                name = format!("{name} ({})", r.1);
            }
            let of = |a: El<'_, '_>| Link { text: self.words(&a), to: self.href(&a), on: false };
            let list = lists.iter().find(|l| l.attr("data-id") == id).or_else(|| lists.get(i));
            let mut links: Vec<Link> = list.into_iter().flat_map(|l| l.find_all("a", "")).map(of).collect();
            if links.is_empty() {
                links.extend(title.find("a", "").map(of));
            }
            self.put(Block::Group(vec![Block::Heading(4, name), Block::Links(links)]));
        }
    }

    // ---- links and lists ----

    fn href(&self, a: &El<'_, '_>) -> String {
        a.attr("href").map(|h| target(&h, &self.path)).unwrap_or_default()
    }

    /// Text of a link; pictures with a link have at least a title.
    fn link_text(&self, a: &El<'_, '_>) -> String {
        let text = self.words(a);
        if !text.is_empty() {
            return text;
        }
        let named = ["title", "aria-label"].iter().find_map(|k| a.attr(k)).or_else(|| a.find("img", "")?.attr("alt"));
        let class = || a.attr_raw("class")?.split_ascii_whitespace().find_map(|c| c.strip_prefix("social-login-item-"));
        let name = named.unwrap_or_else(|| class().unwrap_or_default().to_uppercase());
        name.trim().to_owned()
    }

    /// A row of links; `false` if there is more to it than that.
    fn links(&mut self, e: El<'_, '_>) -> bool {
        let act = |x: &El<'_, '_>| x.attr_raw("class").is_some_and(|c| c.split_ascii_whitespace().any(|c| c.ends_with("active")));
        let other = |x: El<'_, '_>| {
            takes_input(&x)
                || has_any(&x, &["form-ajax-simple", "btn-notice-channel", "megaswitch"])
                || (x.tag() == "button" && self.form.is_some())
        };
        if e.find_all("", "").any(other) {
            return false;
        }
        let mut row: Vec<Link> = vec![];
        let mut add = |r: &Self, a: El<'_, '_>, on: bool| {
            let (text, mut to) = (r.link_text(&a), r.href(&a));
            if let Some(id) = a.attr("href").and_then(|h| h.strip_prefix('#').map(str::to_owned)).filter(|id| !id.is_empty()) {
                return Some((id, text));
            }
            if on && to.is_empty() {
                to = r.path.clone();
            }
            let new = |l: &Link| (l.text.as_str(), l.to.as_str()) != (text.as_str(), to.as_str());
            if !text.is_empty() && !to.is_empty() && row.iter().all(new) {
                row.push(Link { text, to, on });
            }
            None
        };
        let items: Vec<El<'_, '_>> = e.find_all("li", "").filter(|l| !skip(l)).collect();
        let mut tabs = vec![];
        for li in &items {
            let links: Vec<El<'_, '_>> = li.find_all("a", "").filter(|a| !skip(a)).collect();
            if links.is_empty() && act(li) {
                add(self, *li, true);
            }
            links.into_iter().for_each(|a| tabs.extend(add(self, a, act(li) || act(&a))));
        }
        if items.is_empty() {
            e.find_all("a", "").filter(|a| !skip(a)).for_each(|a| tabs.extend(add(self, a, act(&a))));
        }
        let own_tabs = !tabs.is_empty();
        self.tabs.extend(tabs);
        if row.is_empty() {
            // Tabs within the page: everything is shown, each part under its name.
            return own_tabs || e.has_class("dropdown-menu");
        }
        self.flush();
        self.put(Block::Links(row));
        true
    }

    fn list(&mut self, e: El<'_, '_>, st: &Span) {
        let items = visible(e);
        let only_link = |li: &El<'_, '_>| {
            let mut links = li.find_all("a", "");
            match links.next() {
                Some(a) => links.next().is_none() && self.words(li) == self.words(&a) && !self.href(&a).is_empty(),
                None => li.has_class("active"),
            }
        };
        let row = has_any(&e, &["list-inline", "list-unstyled"]) || items.len() > 1;
        if row && !items.is_empty() && items.iter().all(only_link) && self.links(e) {
            return;
        }
        self.flush();
        self.depth += 1;
        for (i, li) in items.iter().enumerate() {
            self.mark = "    ".repeat(self.depth - 1);
            if e.tag() == "ol" {
                self.mark.push_str(&format!("{}. ", i + 1));
            } else if !has_any(&e, &["list-unstyled", "list-inline", "attachments-list", "form-messages"]) {
                self.mark.push_str("• ");
            }
            self.element(*li, st);
            self.flush();
        }
        self.mark.clear();
        self.depth -= 1;
    }

    fn pairs(&mut self, e: El<'_, '_>) {
        self.flush();
        let mut label = String::new();
        for x in e.find_all("", "").filter(|x| !skip(x)) {
            match x.tag() {
                "dt" => label = self.words(&x),
                "dd" => {
                    let b = Block::Param(std::mem::take(&mut label), self.spans(&x));
                    self.put(b);
                }
                _ => {}
            }
        }
    }

    fn link(&mut self, e: El<'_, '_>, st: &Span) {
        let to = self.href(&e);
        if e.has_class("btn") || e.has_class("js-back-link") {
            self.flush();
            let text = self.link_text(&e);
            // Without an address it is a job for the site's script.
            if !to.is_empty() && !text.is_empty() {
                self.put(Block::Links(vec![Link { text, to, on: false }]));
            }
            return;
        }
        let st = self.style(&e, st);
        if e.find("img", "").is_some() {
            self.flush();
            self.walk(e.children(), &st);
            return self.flush();
        }
        let mut raw = vec![];
        self.inline(e.children(), &st, &mut raw);
        if raw.iter().all(|s| s.text.trim().is_empty()) {
            raw = vec![Span { text: self.link_text(&e), ..st }];
        }
        // What is a block on the site must not run into its neighbours.
        for s in &mut raw {
            s.text = s.text.replace([SOFT, '\n'], " ");
        }
        self.line.append(&mut raw);
    }

    // ---- tables ----

    fn rows(&mut self, header: Option<El<'_, '_>>, items: Vec<El<'_, '_>>) {
        let key = |e: &El<'_, '_>| -> String {
            let class = e.attr_raw("class").unwrap_or_default();
            let mut names = class.split_ascii_whitespace();
            names.clone().find(|c| c.starts_with("tc-")).or_else(|| names.next()).unwrap_or_default().to_owned()
        };
        let heads: Vec<El<'_, '_>> = header.map(visible).unwrap_or_default();
        let keys: Vec<String> = heads.iter().map(key).collect();
        let mut table = Table { head: heads.iter().map(|h| self.words(h)).collect(), ..Table::default() };
        table.cut = items.len().saturating_sub(ROWS);
        let mut deeds = vec![];
        for item in items.into_iter().take(ROWS) {
            let mut cells: Vec<(String, Cell)> = visible(item)
                .into_iter()
                .filter(|c| !c.has_class("transaction-actions"))
                .map(|c| (key(&c), self.cell(&c)))
                .collect();
            // Every value under its own heading, even if a row lacks some.
            let mut ordered: Vec<Cell> = vec![];
            for k in &keys {
                let at = cells.iter().position(|c| c.0 == *k);
                ordered.push(at.map(|i| cells.remove(i).1).unwrap_or_default());
            }
            ordered.extend(cells.into_iter().map(|c| c.1).filter(|c| !c.text.is_empty() || !c.picture.is_empty()));
            let data = |k: &str| item.attr(k).filter(|v| !v.is_empty());
            let to = [self.href(&item), data("data-href").map(|h| target(&h, &self.path)).unwrap_or_default()];
            let to = to
                .into_iter()
                .find(|t| !t.is_empty())
                .or_else(|| data("data-transaction").map(|id| format!("users/transaction?id={id}")));
            let to = to.or_else(|| item.find_all("a", "").map(|a| self.href(&a)).find(|h| !h.is_empty()));
            let tag = |(k, v): (&str, &str)| Some((k.strip_prefix("data-").filter(|k| *k != "href")?.to_owned(), decode(v)));
            table.rows.push(Row {
                to: to.unwrap_or_default(),
                cells: ordered,
                off: has_any(&item, &["deactivated", "deleted", "transaction-status-cancel"]),
                tags: item.attrs().filter_map(tag).collect(),
            });
            let id = item.find("", "tc-title").or_else(|| item.find("", "tc-order")).map(|x| self.words(&x)).unwrap_or_default();
            deeds.extend(
                item.find_all("", "transaction-actions").chain(item.find_all("", "form-ajax-simple")).map(|d| (id.clone(), d)),
            );
        }
        if table.rows.is_empty() {
            return self.put(Block::Text(muted(t("Nothing here", "Тут порожньо"))));
        }
        self.put(Block::Table(table));
        self.deeds(deeds);
    }

    /// What can be done with single rows, each under the row's name.
    fn deeds(&mut self, list: Vec<(String, El<'_, '_>)>) {
        for (name, e) in list {
            let from = self.out.len();
            self.element(e, &Span::default());
            for b in &mut self.out[from..] {
                if let Block::Form(f) = b
                    && f.title.is_empty()
                {
                    f.title = name.clone();
                }
            }
        }
    }

    fn cell(&self, c: &El<'_, '_>) -> Cell {
        let mut cell = Cell {
            right: has_any(c, &["tc-price", "tc-amount", "tc-sum", "text-right"]),
            bold: c.has_class("text-bold"),
            online: has_any(c, &["online"]) || c.find("", "online").is_some(),
            ..Cell::default()
        };
        let photo = c.find("", "avatar-photo");
        cell.picture = photo
            .and_then(|p| css_url(&p.attr("style")?).or_else(|| p.find("img", "")?.attr("src").map(absolute)))
            .or_else(|| c.find("img", "")?.attr("src").map(absolute))
            .unwrap_or_default();
        if let Some(name) = c.find("", "media-user-name") {
            cell.text = self.words(&name);
            let mut note = vec![];
            note.extend(c.find("", "rating-stars").and_then(stars).map(stars_text));
            note.extend(
                c.find("", "rating-mini-count").and_then(|n| one_line(&n.text()).replace(' ', "").parse().ok()).map(reviews),
            );
            for class in ["media-user-info", "media-user-status"] {
                note.extend(c.find("", class).map(|i| self.words(&i)).filter(|i| !i.is_empty()));
            }
            cell.note = note.join(", ");
            return cell;
        }
        let (small, main): (Vec<Span>, Vec<Span>) = self.spans(c).into_iter().partition(|s| s.muted);
        let flat = |v: Vec<Span>| v.iter().map(|s| one_line(&s.text)).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        (cell.text, cell.note) = (flat(main), flat(small));
        if cell.text.is_empty() {
            std::mem::swap(&mut cell.text, &mut cell.note);
        }
        if c.find("", "auto-dlv-icon").is_some() {
            let auto = t("instant delivery", "автовидача");
            cell.note = if cell.note.is_empty() { auto.to_owned() } else { format!("{}, {auto}", cell.note) };
        }
        cell
    }

    fn table(&mut self, e: El<'_, '_>) {
        if self.form.is_some() && e.find_all("", "").any(|x| takes_input(&x)) {
            return self.grid(e);
        }
        self.flush();
        let mut table = Table::default();
        let mut deeds = vec![];
        let is_deed =
            |x: &El<'_, '_>| x.tag() == "form" || has_any(x, &["form-ajax-simple", "transaction-actions", "btn-notice-channel"]);
        for tr in e.find_all("tr", "").filter(|r| !skip(r)) {
            let cells: Vec<El<'_, '_>> = tr.find_all("", "").filter(|c| matches!(c.tag(), "td" | "th") && !skip(c)).collect();
            if !cells.is_empty() && cells.iter().all(|c| c.tag() == "th") {
                let head = cells.iter().map(|c| self.words(c)).collect();
                // One table on the site may have several parts with own headings.
                if !table.rows.is_empty() {
                    let done = std::mem::take(&mut table);
                    self.put(Block::Table(done));
                }
                table.head = head;
                continue;
            }
            if table.rows.len() >= ROWS {
                table.cut += 1;
                continue;
            }
            let first = cells.first().map(|c| self.words(c)).unwrap_or_default();
            deeds.extend(tr.find_all("", "").filter(is_deed).map(|d| (first.clone(), d)));
            let links: Vec<El<'_, '_>> = tr.find_all("a", "").filter(|a| !self.href(a).is_empty()).collect();
            let row = tr.attr("data-href").map(|h| target(&h, &self.path));
            let payout = || tr.attr("data-payout").map(|id| format!("deal/payout?payoutId={id}"));
            let to = row.or_else(payout).or_else(|| links.first().map(|a| self.href(a))).unwrap_or_default();
            let cell = |c: &El<'_, '_>| {
                let mut out = self.cell(c);
                out.bold |= c.tag() == "th";
                // Longer texts keep their lines.
                if out.note.is_empty() {
                    out.text = join(&self.spans(c));
                }
                out
            };
            table.rows.push(Row { to, cells: cells.iter().map(cell).collect(), ..Row::default() });
        }
        if table.head.iter().all(String::is_empty) {
            table.head.clear();
        }
        if !table.rows.is_empty() || !table.head.is_empty() {
            self.put(Block::Table(table));
        }
        self.deeds(deeds);
    }

    /// A table whose rows are filled in: every field is named after row and column.
    fn grid(&mut self, e: El<'_, '_>) {
        self.flush();
        let mut rows = vec![];
        tc_rows(e, &mut rows);
        rows.extend(e.find_all("tr", ""));
        let mut heads: Vec<String> = vec![];
        if let Some(h) = e.find("", "tc-header") {
            heads = columns(h).iter().map(|c| self.words(c)).collect();
        }
        for row in rows {
            let cells = columns(row);
            let filled = |c: &El<'_, '_>| takes_input(c) || c.find_all("", "").any(|x| takes_input(&x));
            if !cells.iter().any(filled) {
                if cells.iter().all(|c| c.tag() == "th") {
                    heads = cells.iter().map(|c| self.words(c)).collect();
                }
                continue;
            }
            let name: Vec<String> =
                cells.iter().filter(|c| !filled(c)).map(|c| self.words(c)).filter(|n| !n.is_empty()).collect();
            for (i, c) in cells.iter().enumerate().filter(|(_, c)| filled(c)) {
                let head = heads.get(i).cloned().unwrap_or_default();
                let parts = [name.join(", "), head];
                let label = parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(": ");
                for x in c.find_all("", "").filter(takes_input) {
                    self.input(x, Some(&label));
                }
            }
        }
    }

    // ---- forms ----
}

fn add_line(to: &mut String, text: &str) {
    if !to.is_empty() {
        to.push('\n');
    }
    to.push_str(text);
}

/// The rows of a `tc` table, which may sit in a further box.
fn tc_rows<'d, 'a>(e: El<'d, 'a>, out: &mut Vec<El<'d, 'a>>) {
    for p in e.children() {
        match p {
            Part::El(c) if c.has_class("tc-item") => out.push(c),
            Part::El(c) if !c.has_class("tc-header") => tc_rows(c, out),
            _ => {}
        }
    }
}

fn visible<'d, 'a>(e: El<'d, 'a>) -> Vec<El<'d, 'a>> {
    let el = |p| match p {
        Part::El(c) if !skip(&c) => Some(c),
        _ => None,
    };
    e.children().filter_map(el).collect()
}

/// The cells of a row that is filled in, including those hidden so far.
fn columns<'d, 'a>(row: El<'d, 'a>) -> Vec<El<'d, 'a>> {
    let el = |p| match p {
        Part::El(c) if !has_any(&c, &["visible-xs", "visible-xxs", "tc-visible-inside"]) => Some(c),
        _ => None,
    };
    row.children().filter_map(el).collect()
}

fn needs(conditions: &Value, name: &dyn Fn(&str) -> Option<String>) -> Option<(String, Vec<String>)> {
    let values = |v: &Value| -> Vec<String> {
        match v {
            Value::Array(a) => a.iter().filter_map(scalar).collect(),
            v => scalar(v).into_iter().collect(),
        }
    };
    let mut pairs: Vec<(String, Vec<String>)> = vec![];
    let object = |o: &serde_json::Map<String, Value>| -> Vec<(String, Vec<String>)> {
        let id = ["id", "field", "field_id", "fieldId", "name", "key"].iter().find_map(|k| o.get(*k).and_then(scalar));
        let value = ["value", "values", "val"].iter().find_map(|k| o.get(*k));
        match (id, value) {
            (Some(id), Some(v)) => vec![(id, values(v))],
            _ => o.iter().map(|(k, v)| (k.clone(), values(v))).collect(),
        }
    };
    match conditions {
        Value::Object(o) => pairs = object(o),
        Value::Array(list) => {
            for c in list {
                match c {
                    Value::Object(o) => pairs.extend(object(o)),
                    Value::Array(a) if a.len() == 2 => pairs.push((scalar(&a[0])?, values(&a[1]))),
                    _ => return None,
                }
            }
        }
        _ => {}
    }
    let id = pairs.first()?.0.clone();
    if pairs.iter().any(|p| p.0 != id || p.1.is_empty()) {
        return None;
    }
    Some((name(&id)?, pairs.into_iter().flat_map(|p| p.1).collect()))
}

#[cfg(test)]
mod tests;
