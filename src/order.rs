//! One order with everything its page shows and offers to do.
use crate::html::{Doc, El};
use crate::model::OrderState;
use crate::parse::{absolute, css_url, lines, stars};
use crate::site::{Field, FieldKind, local};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OrderPage {
    pub id: String,
    pub state: OrderState,
    /// FunPay's own words for the state; a refunded order has two.
    pub words: Vec<(OrderState, String)>,
    /// Whether it is my sale, if the page tells.
    pub selling: Option<bool>,
    /// My own id, or 0.
    pub me: i64,
    pub title: String,
    /// Ready to show, `90 ₽`.
    pub sum: String,
    pub params: Vec<Param>,
    /// What FunPay calls the delivered goods.
    pub goods_name: String,
    /// Keys, accounts and other goods that were handed over by themselves.
    pub goods: Vec<String>,
    /// `(small, large)`
    pub pictures: Vec<(String, String)>,
    pub who: Person,
    /// The textual id of the chat, `users-1-2`.
    pub node: String,
    pub review: Option<Feedback>,
    pub actions: Vec<Action>,
    /// Other places the page leads to, `(label, address)`.
    pub links: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub value: String,
    /// Where the value leads, or empty.
    pub link: String,
}

/// The other side of the order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub name: String,
    pub id: i64,
    pub avatar: String,
    pub online: bool,
    /// `Online` or `3 hours ago` in FunPay's words.
    pub seen: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Feedback {
    /// 1 to 5, or 0 if there is no review.
    pub stars: u8,
    pub text: String,
    pub date: String,
    /// The seller's answer.
    pub reply: String,
    /// FunPay's remark next to the title, such as `hidden`.
    pub remark: String,
    pub on_review: Rights,
    pub on_reply: Rights,
    /// Hides or shows the review: the value to send and the button's text.
    pub hide: Option<(String, String)>,
}

/// What I may do with a review or with the answer to it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rights {
    /// Whose text it is, by FunPay's own mark.
    pub author: i64,
    pub write: bool,
    pub delete: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Deed {
    Refund,
    /// The buyer got everything, so the seller gets the money.
    Confirm,
    /// Something this app doesn't know, offered just as FunPay words it.
    #[default]
    Other,
}

/// A form or button of the page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub deed: Deed,
    /// Path the fields are sent to.
    pub path: String,
    pub label: String,
    /// What FunPay says before it is done.
    pub note: String,
    pub fields: Vec<Field>,
}

pub fn read(html: &str, id: &str) -> Option<OrderPage> {
    let doc = Doc::parse(html);
    let head = doc.find("h1", "page-header").or_else(|| doc.find("h1", ""));
    let params = doc.find("", "param-item").is_some();
    if !params && !head.is_some_and(|h| h.text().contains('#')) {
        return None;
    }
    let mut o = OrderPage { id: id.to_owned(), me: my_id(&doc), ..OrderPage::default() };
    if let Some(h) = head {
        o.words = h.find_all("span", "").map(|s| (state_of(s), line(s))).filter(|w| !w.1.is_empty()).collect();
    }
    let any = |s| o.words.iter().any(|w| w.0 == s);
    o.state = [OrderState::Refunded, OrderState::Closed].into_iter().find(|&s| any(s)).unwrap_or(OrderState::Paid);
    for p in doc.find_all("", "param-item") {
        o.param(p);
    }
    if let Some(chat) = doc.find_all("", "chat").find(|c| c.attr_raw("data-name").is_some()) {
        o.node = chat.attr("data-name").unwrap_or_default();
    }
    if let Some(card) = doc.find("", "chat-header").and_then(|h| h.find("", "media-user")) {
        o.who = person(card);
    }
    o.actions = actions(&doc);
    let offers = |d| o.actions.iter().any(|a| a.deed == d);
    o.selling = tab(&doc).or(o.selling).or_else(|| offers(Deed::Refund).then_some(true));
    if o.selling.is_none() && offers(Deed::Confirm) {
        o.selling = Some(false);
    }
    o.review = feedback(&doc, o.me, o.selling);
    // Every seller can refund an open order, even if its button looks new.
    if o.selling == Some(true) && o.state == OrderState::Paid && !o.actions.iter().any(|a| a.deed == Deed::Refund) {
        let id = Field { name: "id".into(), value: o.id.clone(), kind: FieldKind::Hidden, ..Field::default() };
        o.actions.push(Action { deed: Deed::Refund, path: "orders/refund".into(), fields: vec![id], ..Action::default() });
    }
    if let Some(body) = doc.elements().find(|e| e.attr_raw("id") == Some("content")) {
        let menus = body.find_all("", "dropdown-menu").flat_map(|m| m.find_all("a", ""));
        for a in body.find_all("a", "btn").chain(menus) {
            let to = a.attr("href").unwrap_or_default();
            // The chat has its own button here.
            let leads = (to.starts_with("http") || to.starts_with('/')) && !to.contains("chat/?node=");
            let link = (label(a), absolute(to));
            if leads && !link.0.is_empty() && !o.links.contains(&link) {
                o.links.push(link);
            }
        }
    }
    Some(o)
}

impl OrderPage {
    fn param(&mut self, p: El<'_, '_>) {
        let name = p.find("h5", "").map(line).unwrap_or_default();
        let keys: Vec<String> = ["secret-placeholder", "order-secret"]
            .iter()
            .flat_map(|class| p.find_all("", class))
            .map(|s| lines(&s.text()))
            .filter(|s| !s.is_empty())
            .collect();
        if !keys.is_empty() {
            self.goods_name = name;
            self.goods.extend(keys);
            return;
        }
        let pictures = p.find_all("a", "attachments-thumb").filter_map(|a| {
            let large = absolute(a.attr("href")?);
            let small = a.attr("style").and_then(|s| css_url(&s)).unwrap_or_else(|| large.clone());
            Some((small, large))
        });
        let had = self.pictures.len();
        self.pictures.extend(pictures);
        let all = lines(&p.text());
        let value = all.strip_prefix(name.as_str()).unwrap_or(&all).trim().to_owned();
        if value.is_empty() || self.pictures.len() > had {
            return;
        }
        let is = |names: &[&str]| names.contains(&name.to_lowercase().as_str());
        let link = p.find_all("a", "").find_map(|a| a.attr("href").filter(|h| h.starts_with("http") || h.starts_with('/')));
        if is(&["покупатель", "покупець", "buyer"]) {
            self.selling = Some(true);
        } else if is(&["продавец", "продавець", "seller"]) {
            self.selling = Some(false);
        }
        if self.sum.is_empty() && is(&["сумма", "сума", "sum", "total"]) {
            self.sum = value.split_whitespace().collect::<Vec<_>>().join(" ");
        } else if self.title.is_empty() && is(&["краткое описание", "короткий опис", "short description"])
        {
            self.title = value;
        } else {
            self.params.push(Param { name, value, link: link.map(absolute).unwrap_or_default() });
        }
    }
}

/// Text on one line without extra spaces.
fn line(e: El<'_, '_>) -> String {
    e.text().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a button is called; some have only an icon and a tooltip.
fn label(e: El<'_, '_>) -> String {
    let text = line(e);
    if !text.is_empty() {
        return text;
    }
    ["title", "data-original-title", "value"].iter().find_map(|n| e.attr(n).filter(|v| !v.is_empty())).unwrap_or_default()
}

fn my_id(doc: &Doc<'_>) -> i64 {
    let app = doc.find("body", "").and_then(|b| b.attr("data-app-data"));
    let app = app.and_then(|a| serde_json::from_str::<serde_json::Value>(&a).ok());
    let id = app.and_then(|a| a["userId"].as_i64());
    id.or_else(|| doc.find_all("", "chat").find_map(|c| c.attr_raw("data-user")?.parse().ok())).unwrap_or(0)
}

/// Orders are opened from one of two tabs of the site's menu.
fn tab(doc: &Doc<'_>) -> Option<bool> {
    doc.find_all("li", "active").find_map(|l| {
        l.find_all("a", "").find_map(|a| match local(&a.attr("href")?)?.trim_end_matches('/') {
            "orders/trade" => Some(true),
            "orders" => Some(false),
            _ => None,
        })
    })
}

fn state_of(e: El<'_, '_>) -> OrderState {
    let text = line(e).to_lowercase();
    let has = |any: &[&str]| any.iter().any(|w| text.contains(w));
    if has(&["возврат", "повернен", "refund"]) || e.has_class("text-warning") {
        OrderState::Refunded
    } else if has(&["закрыт", "закрит", "closed"]) || e.has_class("text-success") {
        OrderState::Closed
    } else {
        OrderState::Paid
    }
}

fn person(card: El<'_, '_>) -> Person {
    let user = |e: El<'_, '_>| {
        let href = e.find_all("a", "").find_map(|a| a.attr("href").filter(|h| h.contains("/users/")))?;
        href.trim_end_matches('/').rsplit('/').next()?.parse().ok()
    };
    let name = card.find("", "media-user-name");
    Person {
        name: name.map(line).unwrap_or_default(),
        id: name.and_then(user).or_else(|| user(card)).unwrap_or(0),
        avatar: card.find("img", "").and_then(|i| i.attr("src")).map(absolute).unwrap_or_default(),
        online: card.has_class("online"),
        seen: card.find("", "media-user-status").map(line).unwrap_or_default(),
    }
}

fn feedback(doc: &Doc<'_>, me: i64, selling: Option<bool>) -> Option<Feedback> {
    let all = doc.find("", "order-review")?;
    let row = |name: &str| all.find_all("", "review-item-row").find(|r| r.attr_raw("data-row") == Some(name));
    // Controls stand in the row itself or in a box that names its row.
    let rights = |name: &str, own: bool| {
        let author = row(name).and_then(|r| r.attr_raw("data-author")?.parse().ok()).unwrap_or(0);
        if !own || (author != 0 && me != 0 && author != me) {
            return Rights { author, ..Rights::default() };
        }
        let related = all.find_all("", "js-review-related").filter(|r| r.attr_raw("data-related") == Some(name));
        let places: Vec<_> = row(name).into_iter().chain(related).collect();
        let does = |what: &str| {
            places.iter().any(|p| p.find_all("", "action").chain([*p]).any(|b| b.attr_raw("data-action") == Some(what)))
        };
        let write = does("save") || does("edit") || places.iter().any(|p| p.find("textarea", "").is_some());
        Rights { author, write, delete: does("delete") }
    };
    let words = |e: El<'_, '_>| {
        if e.find("", "review-empty-text").is_some() {
            return String::new();
        }
        // Buttons may follow the text in the same box.
        let mut text = lines(&e.text());
        let buttons: Vec<String> =
            e.find_all("", "").filter(|b| b.is("button", "") || b.is("", "action")).map(|b| lines(&b.text())).collect();
        for b in buttons.iter().rev() {
            text.truncate(text.strip_suffix(b.as_str()).map_or(text.len(), |t| t.trim_end().len()));
        }
        text
    };
    let mine = row("review").unwrap_or(all);
    let reply = all
        .find("", "review-compiled-reply")
        .or_else(|| all.find("", "review-item-answer").filter(|a| a.find("textarea", "").is_none()))
        .map(|e| words(e.find("div", "").filter(|d| !line(*d).is_empty()).unwrap_or(e)));
    let hide = all.find_all("", "action").find(|b| b.attr_raw("data-action") == Some("hide"));
    Some(Feedback {
        stars: all.find("", "rating").and_then(stars).unwrap_or(0),
        text: mine.find("", "review-item-text").map(words).unwrap_or_default(),
        date: all.find("", "review-item-date").map(line).unwrap_or_default(),
        reply: reply.unwrap_or_default(),
        remark: all.find("h5", "").and_then(|h| h.find_all("span", "").nth(1)).map(line).unwrap_or_default(),
        on_review: rights("review", selling != Some(true)),
        on_reply: rights("reply", selling != Some(false)),
        hide: hide.map(|b| (b.attr("data-hide").unwrap_or_default(), label(b))),
    })
}

/// Every form and button of the page that sends something, except the chat's
/// own box and the review, which are shown in their places.
fn actions(doc: &Doc<'_>) -> Vec<Action> {
    let path = |e: El<'_, '_>, attr: &str| {
        let path = local(&e.attr(attr)?).filter(|p| !p.is_empty())?;
        let other = ["chat/message", "orders/review", "account/log", "users/", "search"];
        (!other.iter().any(|o| path.starts_with(o))).then_some(path)
    };
    let mut out: Vec<Action> = vec![];
    let mut add = |mut a: Action| {
        a.deed = deed(&a);
        if !out.iter().any(|x| x.path == a.path && x.fields == a.fields) {
            out.push(a);
        }
    };
    for f in doc.find_all("form", "") {
        let sent = f.attr_raw("method").is_some_and(|m| m.eq_ignore_ascii_case("post")) || f.has_class("form-ajax-simple");
        let Some(path) = path(f, "action").filter(|_| sent) else { continue };
        let modal =
            doc.find_all("", "modal").find(|m| m.find_all("form", "").any(|x| x.attr_raw("action") == f.attr_raw("action")));
        // The button that opens the dialog says best what it is for.
        let opener = modal.and_then(|m| {
            doc.elements().find(|b| {
                let to = b.attr_raw("data-target").or_else(|| b.attr_raw("href")).unwrap_or_default();
                to.strip_prefix('#').is_some_and(|id| !id.is_empty() && m.attr_raw("id") == Some(id))
                    || to.strip_prefix('.').is_some_and(|class| m.has_class(class))
            })
        });
        let note = modal.unwrap_or(f).find_all("p", "").map(|p| lines(&p.text())).filter(|p| !p.is_empty());
        let note = note.collect::<Vec<_>>().join("\n");
        let submits: Vec<_> = f
            .find_all("", "")
            .filter(|b| match b.attr_raw("type") {
                Some(t) => t.eq_ignore_ascii_case("submit"),
                None => b.is("button", ""),
            })
            .collect();
        let name = |b: &El<'_, '_>| b.attr("name").filter(|n| !n.is_empty());
        let fields = fields(f);
        if submits.iter().any(|b| name(b).is_some()) {
            for b in &submits {
                let mut fields = fields.clone();
                if let Some(name) = name(b) {
                    let value = b.attr("value").unwrap_or_default();
                    fields.push(Field { name, value, kind: FieldKind::Hidden, ..Field::default() });
                }
                add(Action { path: path.clone(), label: label(*b), note: note.clone(), fields, ..Action::default() });
            }
        } else {
            let text = opener.map(label).filter(|l| !l.is_empty()).or_else(|| submits.first().map(|b| label(*b)));
            add(Action { path, label: text.unwrap_or_default(), note, fields, ..Action::default() });
        }
    }
    for b in doc.find_all("", "form-ajax-simple").filter(|b| !b.is("form", "")) {
        let Some(path) = path(b, "data-action") else { continue };
        let sent = b.attr("data-fields").and_then(|f| serde_json::from_str::<serde_json::Value>(&f).ok());
        let sent = sent.as_ref().and_then(|v| v.as_object()).into_iter().flatten();
        let fields = sent.map(|(name, v)| {
            let value = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
            Field { name: name.clone(), value, kind: FieldKind::Hidden, ..Field::default() }
        });
        add(Action { path, label: label(b), fields: fields.collect(), ..Action::default() });
    }
    out
}

fn deed(a: &Action) -> Deed {
    let label = a.label.to_lowercase();
    let has = |s: &str, any: &[&str]| any.iter().any(|w| s.contains(w));
    if !a.path.starts_with("orders/") {
        Deed::Other
    } else if a.path.contains("refund") {
        Deed::Refund
    } else if has(&a.path, &["complete", "confirm"]) || has(&label, &["подтвердить", "підтвердити", "confirm"])
    {
        Deed::Confirm
    } else {
        Deed::Other
    }
}

fn fields(form: El<'_, '_>) -> Vec<Field> {
    let mut out: Vec<Field> = vec![];
    let mut label = String::new();
    for e in form.find_all("", "") {
        if e.is("label", "") {
            label = line(e);
            continue;
        }
        let Some(name) = e.attr("name").filter(|n| !n.is_empty()) else { continue };
        let mut f = Field { name, label: label.clone(), value: e.attr("value").unwrap_or_default(), ..Field::default() };
        f.hint = e.attr("placeholder").unwrap_or_default();
        f.on = e.attr_raw("checked").is_some();
        if e.is("textarea", "") {
            f.value = e.text();
            f.kind = FieldKind::Long;
        } else if e.is("select", "") {
            let options: Vec<_> = e.find_all("option", "").collect();
            let value = |o: &El<'_, '_>| o.attr("value").unwrap_or_else(|| line(*o));
            let chosen = options.iter().find(|o| o.attr_raw("selected").is_some()).or(options.first());
            f.value = chosen.map(value).unwrap_or_default();
            f.kind = FieldKind::Choice(options.iter().map(|o| (value(o), line(*o))).collect());
        } else if e.is("input", "") {
            f.kind = match e.attr("type").unwrap_or_default().to_lowercase().as_str() {
                "hidden" => FieldKind::Hidden,
                "password" => FieldKind::Secret,
                "checkbox" => FieldKind::Check,
                "radio" => {
                    // Buttons with the same name are one choice.
                    let option = (f.value.clone(), label.clone());
                    if let Some(first) = out.iter_mut().find(|x| x.name == f.name) {
                        if let FieldKind::Choice(options) = &mut first.kind {
                            options.push(option);
                        }
                        if f.on {
                            first.value = f.value;
                        }
                        continue;
                    }
                    f.label.clear();
                    FieldKind::Choice(vec![option])
                }
                "submit" | "button" | "image" | "reset" | "file" => continue,
                _ => FieldKind::Line,
            };
        } else {
            continue;
        }
        if f.kind != FieldKind::Hidden {
            // The next field without a label is not called the same.
            label.clear();
        }
        out.push(f);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real page, shortened: an old sale that was refunded.
    const SOLD: &str = r#"<div id="content" class="content-orders content-orders-order">
        <h1 class="page-header page-header-no-hr page-header-params">
            Заказ #LM1NTL13 <br>
            <span class="text-success mr20">Закрыт</span>
            <span class="text-warning">Возврат</span>
        </h1>
        <div class="param-list"><div class="row">
            <div class="col-xs-6"><div class="param-item"><h5>Игра</h5><div class="text-bold">Dota 2</div></div></div>
            <div class="col-xs-6"><div class="param-item"><h5>Категория</h5>
                <div class="text-bold"><a href="https://funpay.com/lots/210/">Предметы</a></div></div></div>
        </div>
        <div class="param-item"><h5>Краткое описание</h5><div>🟥 Плечи на арка 🟥</div></div>
        <div class="param-item"><h5>Подробное описание</h5><div>Плечи<br />
            на арка</div></div>
        <div class="param-item"><h5>Ссылка на обмен в Steam</h5><div class="text-bold">
            https://steamcommunity.com/tradeoffer/new/?partner=1234567&amp;token=made-up1
        </div></div>
        <div class="param-item"><h5>Открыт</h5><div>
            <strong>29 ноября 2022 в 19:06 <span class="text-nowrap">(2 года назад)</span></strong></div></div>
        <div class="param-item"><h5>Сумма</h5><div><span class="h1 mr4 text-bold">90</span> <strong>₽</strong>
        </div></div></div>
        <div class="chat chat-float mb35" data-id="41854533" data-name="users-1940073-5251178" data-user="1940073">
            <div class="chat-header"><div class="media media-user offline"><div class="media-left">
                <a href="https://funpay.com/users/5251178/"><img src="https://sfunpay.com/s/avatar/mg/6z/a.jpg" alt=""></a></div>
                <div class="media-body"><div class="media-user-name"><a href="https://funpay.com/users/5251178/">Zaratrusta</a></div>
                <div class="media-user-status">Был 3 года назад</div></div></div>
            <a class="btn btn-gray chat-control" href="https://funpay.com/chat/?node=users-1940073-5251178"><i class="icon"></i></a>
            <ul class="dropdown-menu dropdown-menu-right">
                <li><a href="https://funpay.freshdesk.com/ru-RU/support/tickets/new" target="_blank">Пожаловаться</a></li>
                <li><a href="javascript:void(0)" class="form-ajax-simple" data-action="https://funpay.com/chat/mute" data-fields="{&quot;node_id&quot;:41854533,&quot;mute&quot;:1}">Заблокировать</a></li>
            </ul></div>
            <form action="https://funpay.com/chat/message" method="post"><textarea name="content"></textarea></form></div>
        <div class="order-review"><h5 class="mb10"><span>Отзыв</span> <span class="ml-3 text-bold text-warning">скрыт</span></h5>
            <div class="review-container" data-order="LM1NTL13" data-rating-max="5"><div class="review-item">
                <div class="review-item-row" data-row="review" data-author="4248293"><div class="review-compiled-review">
                    <div class="review-item-text"><span class="text-muted review-empty-text">Отсутствует.</span></div>
                </div></div></div></div></div></div>"#;

    #[test]
    fn real_sale() {
        let o = read(SOLD, "LM1NTL13").unwrap();
        assert_eq!(o.words, [(OrderState::Closed, "Закрыт".into()), (OrderState::Refunded, "Возврат".into())]);
        assert_eq!((o.state, o.title.as_str(), o.sum.as_str()), (OrderState::Refunded, "🟥 Плечи на арка 🟥", "90 ₽"));
        let params: Vec<_> = o.params.iter().map(|p| (p.name.as_str(), p.value.as_str())).collect();
        assert_eq!(params[..3], [("Игра", "Dota 2"), ("Категория", "Предметы"), ("Подробное описание", "Плечи\nна арка")]);
        assert_eq!(params[3].1, "https://steamcommunity.com/tradeoffer/new/?partner=1234567&token=made-up1");
        assert_eq!(params[4], ("Открыт", "29 ноября 2022 в 19:06 (2 года назад)"));
        assert_eq!(o.params[1].link, "https://funpay.com/lots/210/");
        assert_eq!((o.who.name.as_str(), o.who.id, o.who.online), ("Zaratrusta", 5_251_178, false));
        assert_eq!((o.who.seen.as_str(), o.me, o.node.as_str()), ("Был 3 года назад", 1_940_073, "users-1940073-5251178"));
        let r = o.review.unwrap();
        assert_eq!((r.stars, r.text.as_str(), r.reply.as_str(), r.remark.as_str()), (0, "", "", "скрыт"));
        assert!(!r.on_review.write && !r.on_reply.write && r.hide.is_none());
        // The chat's own box is not an action, blocking someone is.
        assert_eq!(o.actions.len(), 1);
        assert_eq!((o.actions[0].path.as_str(), o.actions[0].label.as_str()), ("chat/mute", "Заблокировать"));
        let sent: Vec<_> = o.actions[0].fields.iter().map(|f| (f.name.as_str(), f.value.as_str())).collect();
        assert_eq!(sent, [("mute", "1"), ("node_id", "41854533")]);
        assert_eq!(o.links, [("Пожаловаться".to_owned(), "https://funpay.freshdesk.com/ru-RU/support/tickets/new".to_owned())]);
    }

    fn page(tab: &str, rest: &str) -> String {
        format!(
            r##"<body data-app-data="{{&quot;userId&quot;:7}}"><ul class="logged"><li class="active"><a href="https://funpay.com/uk/orders/{tab}">x</a></li></ul>
            <h1 class="page-header">Замовлення #ABCD1234 <br><span class="text-primary">Оплачено</span></h1>{rest}</body>"##
        )
    }

    #[test]
    fn delivered_goods() {
        let keys = r#"<div class="param-item"><h5>Оплачені товари</h5><div><span class="secret-placeholder">KEY-1</span></div>
            <div><span class="secret-placeholder">login<br>pass</span></div></div>"#;
        let o = read(&page("", keys), "ABCD1234").unwrap();
        assert_eq!(
            (o.goods_name.as_str(), o.goods.as_slice()),
            ("Оплачені товари", &["KEY-1".to_owned(), "login\npass".to_owned()][..])
        );
        assert_eq!((o.selling, o.state, o.params.len()), (Some(false), OrderState::Paid, 0));
        assert!(o.actions.is_empty());
    }

    #[test]
    fn forms_and_dialogs() {
        let rest = r##"<button data-toggle="modal" data-target="#back">Повернути гроші</button>
            <div class="modal" id="back"><p>Точно?</p><form action="https://funpay.com/orders/refund" method="post">
            <input type="hidden" name="csrf_token" value="a"><input type="hidden" name="id" value="ABCD1234"><button>Так</button></form></div>
            <form action="/orders/extend" method="POST"><label for="d">Днів</label><input id="d" name="days" value="3">
            <select name="why"><option value="1">A</option><option value="2" selected>B</option></select>
            <button type="submit" name="go" value="1">Подовжити</button></form>
            <form action="/uk/search" method="get"><input name="q"></form>"##;
        let o = read(&page("trade", rest), "ABCD1234").unwrap();
        assert_eq!((o.selling, o.me, o.actions.len()), (Some(true), 7, 2));
        let a = &o.actions[0];
        assert_eq!((a.deed, a.label.as_str(), a.note.as_str(), a.fields.len()), (Deed::Refund, "Повернути гроші", "Точно?", 2));
        let b = &o.actions[1];
        assert_eq!((b.deed, b.path.as_str(), b.label.as_str()), (Deed::Other, "orders/extend", "Подовжити"));
        let sent: Vec<_> = b.fields.iter().map(|f| (f.name.as_str(), f.label.as_str(), f.value.as_str())).collect();
        assert_eq!(sent, [("days", "Днів", "3"), ("why", "", "2"), ("go", "", "1")]);
        // An open sale can always be refunded.
        let bare = read(&page("trade", ""), "ABCD1234").unwrap();
        assert_eq!((bare.actions[0].deed, bare.actions[0].path.as_str()), (Deed::Refund, "orders/refund"));
    }

    #[test]
    fn review_with_answer() {
        let review = |author: i64| {
            format!(
                r#"<div class="order-review"><h5><span>Відгук</span></h5><div class="review-container"><div class="review-item">
                <div class="review-item-row" data-row="review" data-author="42"><div class="rating"><div class="rating4"></div></div>
                <div class="review-item-date">вчора</div><div class="review-item-text"> Добре<br>дякую </div></div>
                <div class="review-item-row" data-row="reply" data-author="{author}"><div class="review-item-answer review-compiled-reply">
                <div>Прошу</div><button class="action" data-action="edit">Змінити</button><button class="action" data-action="delete">X</button></div>
                <div class="review-editor-reply hidden"><textarea>Прошу</textarea></div></div>
                <button class="action" data-action="hide" data-hide="1">Приховати</button></div></div></div>"#
            )
        };
        let r = read(&page("trade", &review(7)), "ABCD1234").unwrap().review.unwrap();
        assert_eq!((r.stars, r.text.as_str(), r.reply.as_str(), r.date.as_str()), (4, "Добре\nдякую", "Прошу", "вчора"));
        assert_eq!((r.on_reply, r.on_review.write), (Rights { author: 7, write: true, delete: true }, false));
        assert_eq!(r.hide, Some(("1".into(), "Приховати".into())));
        // Someone else's answer is not mine to change.
        assert!(!read(&page("trade", &review(8)), "ABCD1234").unwrap().review.unwrap().on_reply.write);
    }

    #[test]
    fn survives_other_pages() {
        assert!(read("<h1>Ой</h1>", "A").is_none());
        assert!(read("", "A").is_none());
        for cut in (0..SOLD.len()).step_by(97).filter(|&i| SOLD.is_char_boundary(i)) {
            read(&SOLD[..cut], "A");
        }
    }
}
