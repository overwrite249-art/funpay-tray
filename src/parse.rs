//! Turns FunPay's pages and JSON answers into the app's own types.
use crate::api::BASE;
use crate::html::{Doc, El};
use crate::model::*;
use serde_json::Value;

#[derive(Debug, PartialEq)]
pub struct RaiseOutcome {
    pub raised: bool,
    pub message: String,
    pub wait: Option<i64>,
}

pub fn message(v: &Value) -> Option<String> {
    v["msg"].as_str().or_else(|| v["error"].as_str()).filter(|s| !s.is_empty()).map(str::to_owned)
}

pub fn int(v: &Value) -> i64 {
    v.as_i64().or_else(|| v.as_str()?.parse().ok()).unwrap_or(0)
}

pub fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.parse().ok())
}

/// `(me, csrf, locale)` from the home page, or `None` if nobody is signed in.
pub fn parse_home(text: &str) -> Option<(Me, String, String)> {
    let doc = Doc::parse(text);
    let data: Value = serde_json::from_str(&doc.find("body", "")?.attr("data-app-data")?).ok()?;
    let data = if data.is_array() { data[0].clone() } else { data };
    let name = doc.find("div", "user-link-name")?.text_trim();
    let avatar = doc.find("div", "user-link-photo").and_then(|p| p.find("img", "")?.attr("src")).unwrap_or_default();
    let me = Me { id: int(&data["userId"]), name, avatar, balances: vec![] };
    let locale = data["locale"].as_str().unwrap_or_default().to_owned();
    Some((me, data["csrf-token"].as_str()?.to_owned(), locale)).filter(|(m, ..)| m.id != 0)
}

pub fn css_url(style: &str) -> Option<String> {
    let s = &style[style.find("url(")? + 4..];
    let u = s[..s.find(')')?].trim_matches(['"', '\'', ' ']);
    Some(absolute(u.to_owned()))
}

pub fn parse_chats(html: &str) -> Vec<Chat> {
    let doc = Doc::parse(html);
    doc.find_all("a", "contact-item")
        .filter_map(|a| {
            // Chats removed by moderators have no message block.
            let last = a.find("", "contact-item-message")?;
            Some(Chat {
                id: a.attr("data-id")?.parse().ok()?,
                node: a.attr("data-name").unwrap_or_default(),
                name: a.find("", "media-user-name")?.text_trim(),
                avatar: a
                    .find("", "avatar-photo")
                    .and_then(|p| css_url(&p.attr("style")?))
                    .or_else(|| a.find("img", "")?.attr("src"))
                    .unwrap_or_default(),
                last: clean_text(&last.text()),
                time: a.find("", "contact-item-time").map(|t| t.text_trim()).unwrap_or_default(),
                last_id: a.attr("data-node-msg").and_then(|v| v.parse().ok()).unwrap_or(0),
                unread: a.has_class("unread"),
            })
        })
        .collect()
}

pub fn parse_messages(list: &Value) -> Vec<Msg> {
    let mut out: Vec<Msg> = Vec::new();
    for m in list.as_array().into_iter().flatten() {
        let doc = Doc::parse(m["html"].as_str().unwrap_or_default());
        let author = int(&m["author"]);
        let who = doc.find("", "media-user-name");
        let author_name = who
            .and_then(|w| w.find("a", ""))
            .map(|a| a.text_trim())
            // Follow-up messages omit the author block.
            .or_else(|| out.iter().rev().find(|p| p.author == author).map(|p| p.author_name.clone()))
            .unwrap_or_default();
        let badge = who.and_then(|w| w.find("", "chat-msg-author-label")).map(|b| b.text_trim()).unwrap_or_default();
        let link = doc.find("a", "chat-img-link");
        let image = link.and_then(|a| a.attr("href"));
        let image_thumb = link.and_then(|a| a.find("img", "")?.attr("src"));
        let alert = |d: &El<'_, '_>| d.attr_raw("role") == Some("alert");
        let text = if image.is_some() {
            String::new()
        } else {
            doc.find("", "chat-msg-text")
                .or_else(|| doc.elements().find(alert))
                .map(|e| clean_text(&e.text()))
                .unwrap_or_default()
        };
        let stamp = doc.find("", "chat-msg-date");
        let time = stamp.map(|d| d.text_trim()).unwrap_or_default();
        // The title is a full date such as `25 декабря, 17:54:10`.
        let day = stamp
            .and_then(|d| d.attr("title"))
            .and_then(|t| t.rsplit_once(',').map(|(d, _)| d.trim().to_owned()))
            .unwrap_or_default();
        let time = time.rsplit([' ', ',']).next().unwrap_or_default();
        let time = if time.matches(':').count() == 2 { &time[..time.rfind(':').unwrap()] } else { time };
        out.push(Msg {
            id: int(&m["id"]),
            author,
            author_name,
            badge,
            text,
            image,
            image_thumb,
            time: time.to_owned(),
            day,
            delivery: Delivery::Sent,
        });
    }
    out
}

/// A `chat_node` object from the runner: `(textual id, numeric id, tag, messages)`.
pub fn parse_chat_node(obj: &Value) -> Option<(String, i64, String, Vec<Msg>)> {
    let node = obj["data"].get("node")?;
    Some((
        node["name"].as_str().unwrap_or_default().to_owned(),
        int(&node["id"]),
        obj["tag"].as_str().unwrap_or_default().to_owned(),
        parse_messages(&obj["data"]["messages"]),
    ))
}

/// What the other person is looking at right now: `(text, link)`.
pub fn parse_viewing(obj: &Value) -> (String, String) {
    let html = &obj["data"]["html"];
    let html = html.as_str().or_else(|| html["desktop"].as_str()).unwrap_or_default();
    Doc::parse(html).find("a", "").map(|a| (a.text_trim(), a.attr("href").unwrap_or_default())).unwrap_or_default()
}

pub fn parse_orders(html: &str, today: i64) -> (Vec<Order>, Option<String>) {
    let doc = Doc::parse(html);
    let next = next_page(&doc);
    let orders = doc
        .find_all("a", "tc-item")
        .filter_map(|a| {
            let id = a.find("", "tc-order")?.text_trim().trim_start_matches('#').to_owned();
            let desc = a.find("", "order-desc");
            let title = desc.and_then(|d| d.find("div", "")).or(desc).map(|d| d.text_trim()).unwrap_or_default();
            let (price, currency) = split_price(&a.find("", "tc-price")?.text())?;
            let who = a.find("", "media-user-name");
            let who_id = who
                .and_then(|w| w.find_all("", "").find_map(|e| e.attr("data-href").or_else(|| e.attr("href"))))
                .and_then(|h| h.trim_end_matches('/').rsplit('/').next()?.parse().ok())
                .unwrap_or(0);
            let date_text = a.find("", "tc-date-time").map(|d| d.text_trim()).unwrap_or_default();
            let (day, minute) = parse_date(&date_text, today).map_or((None, 0), |(d, m)| (Some(d), m));
            Some(Order {
                id,
                title,
                section: a.find("div", "text-muted").map(|d| d.text_trim()).unwrap_or_default(),
                who: who.map(|w| w.text_trim()).unwrap_or_default(),
                who_id,
                price,
                currency,
                state: if a.has_class("warning") {
                    OrderState::Refunded
                } else if a.has_class("info") {
                    OrderState::Paid
                } else {
                    OrderState::Closed
                },
                date_text,
                day,
                minute,
            })
        })
        .collect();
    (orders, next)
}

#[derive(Debug, Default, PartialEq)]
pub struct Finances {
    pub balances: Option<Balances>,
    pub items: Vec<Money>,
    pub next: Option<String>,
}

pub fn parse_finances(html: &str) -> Finances {
    let doc = Doc::parse(html);
    let number = |e: &El<'_, '_>, name: &str| e.attr(name)?.replace(',', ".").replace([' ', '\u{a0}'], "").parse::<f64>().ok();
    let balances = if let Some(e) = doc.elements().find(|e| e.attr_raw("data-balance-total-rub").is_some()) {
        let list = [("rub", "₽"), ("usd", "$"), ("eur", "€")].into_iter().filter_map(|(code, sign)| {
            let total = number(&e, &format!("data-balance-total-{code}"))?;
            let free =
                number(&e, &format!("data-balance-available-{code}")).or_else(|| number(&e, &format!("data-balance-{code}")));
            Some((sign.to_owned(), total, free))
        });
        Some(list.collect())
    } else {
        let mut list: Balances = vec![];
        for (sum, cur) in doc.find_all("", "balances-value").filter_map(|e| split_price(&e.text())) {
            match list.iter_mut().find(|b| b.0 == cur) {
                Some(b) => b.2 = b.2.or(Some(sum)),
                None => list.push((cur, sum, None)),
            }
        }
        (!list.is_empty()).then_some(list)
    };
    let items = doc
        .find_all("", "tc-item")
        .filter_map(|a| {
            let text = |class| a.find("", class).map(|e| e.text_trim()).unwrap_or_default();
            let (amount, currency) = split_price(&a.find("", "tc-price")?.text())?;
            Some(Money {
                id: a.attr("data-transaction").unwrap_or_default(),
                title: text("tc-title"),
                note: text("tc-payment-number"),
                amount,
                currency,
                state: if a.has_class("transaction-status-cancel") {
                    MoneyState::Cancelled
                } else if a.has_class("transaction-status-complete") {
                    MoneyState::Done
                } else {
                    MoneyState::Waiting
                },
                state_text: text("tc-status"),
                date_text: text("tc-date-time"),
            })
        })
        .collect();
    Finances { balances, items, next: next_page(&doc) }
}

#[derive(Debug, Default, PartialEq)]
pub struct Reviews {
    pub rating: Option<Rating>,
    pub items: Vec<Review>,
    pub next: Option<String>,
}

/// Reads the reviews on a profile page or on a further page of them.
pub fn parse_reviews(html: &str) -> Reviews {
    let doc = Doc::parse(html);
    let items = doc
        .find_all("", "review-item")
        .map(|r| {
            let text = |class| r.find("", class).map(|e| lines(&e.text())).unwrap_or_default();
            let photo = r.find("", "review-item-photo");
            let who = r.find("", "media-user-name");
            let link = |e: Option<El<'_, '_>>| {
                let href = e?.find_all("a", "").find_map(|a| a.attr("href").filter(|h| h.contains("/users/")))?;
                href.trim_end_matches('/').rsplit('/').next()?.parse().ok()
            };
            let avatar = photo.and_then(|p| {
                let src = p.find("img", "").and_then(|i| i.attr("src"));
                src.map(absolute).or_else(|| css_url(&p.find("", "avatar-photo")?.attr("style")?))
            });
            let date = text("review-item-date");
            // `11 серпня 2022 о 18:12, 2 роки тому`: the exact part is enough.
            let date_text = date.rsplit_once(", ").map(|(d, _)| d).filter(|d| d.contains(':')).unwrap_or(&date).to_owned();
            // The answer may come with the form for changing it.
            let reply = r
                .find("", "review-compiled-reply")
                .or_else(|| r.find("", "review-item-answer").filter(|a| a.find("textarea", "").is_none()))
                .map(|e| lines(&e.text()));
            Review {
                stars: r.find("", "rating").and_then(stars).unwrap_or(0),
                text: text("review-item-text"),
                reply: reply.unwrap_or_default(),
                who: who.map(|w| w.text_trim()).unwrap_or_default(),
                who_id: link(who).or_else(|| link(photo)).unwrap_or(0),
                avatar: avatar.unwrap_or_default(),
                order: order_in(&text("review-item-order")),
                date_text,
                detail: text("review-item-detail"),
            }
        })
        .collect();
    let rating = doc.find("", "rating-value").and_then(|v| {
        let share = |n: usize| {
            let style = doc.find("", &format!("rating-full-item{n}"))?.find_all("", "").find_map(|e| e.attr("style"))?;
            style.split_once("width:")?.1.split('%').next()?.trim().parse::<f32>().ok()
        };
        Some(Rating {
            average: v.find("", "big")?.text_trim(),
            count: doc.find("", "rating-full-count").and_then(|e| first_number(&e.text())).unwrap_or(0),
            shares: [5, 4, 3, 2, 1].map(|n| share(n).unwrap_or(0.0).round().clamp(0.0, 100.0) as u8),
        })
    });
    // The profile page has other lists; only this form continues the reviews.
    let form = doc.find_all("form", "").find(|f| f.attr_raw("action").is_some_and(|a| a.contains("users/reviews")));
    let next = form.and_then(|f| f.find_all("input", "").find(|i| i.attr_raw("name") == Some("continue"))?.attr("value"));
    Reviews { rating, items, next: next.filter(|v| !v.is_empty()) }
}

/// `rating5` inside `rating` means five stars.
pub fn stars(rating: El<'_, '_>) -> Option<u8> {
    let class = |e: El<'_, '_>| e.attr_raw("class")?.trim().strip_prefix("rating")?.parse().ok();
    rating.find_all("", "").find_map(class).filter(|n| (1..=5).contains(n))
}

/// Text as people see it: no indentation from the page's source.
pub fn lines(s: &str) -> String {
    let lines: Vec<&str> = s.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    clean_text(&lines.join("\n"))
}

pub fn absolute(url: String) -> String {
    if url.starts_with('/') { format!("{BASE}{url}") } else { url }
}

/// `Всього 1 234 відгуки` to 1234.
fn first_number(s: &str) -> Option<usize> {
    let from = s.find(|c: char| c.is_ascii_digit())?;
    let digits = s[from..].chars().take_while(|c| c.is_ascii_digit() || c.is_whitespace()).filter(char::is_ascii_digit);
    digits.collect::<String>().parse().ok()
}

/// The order number after the first `#`.
fn order_in(text: &str) -> String {
    text.split_once('#').map(|(_, r)| r.chars().take_while(char::is_ascii_alphanumeric).collect()).unwrap_or_default()
}

/// The number of the order a line is about; other numbers have digits only.
pub fn order_of(text: &str) -> Option<String> {
    Some(order_in(text)).filter(|o| o.len() == 8 && o.bytes().any(|b| b.is_ascii_uppercase()))
}

fn next_page(doc: &Doc<'_>) -> Option<String> {
    doc.find_all("input", "")
        .find(|i| i.attr_raw("name") == Some("continue"))
        .and_then(|i| i.attr("value"))
        .filter(|v| !v.is_empty())
}

/// `"1 250.50 ₽"` to `(1250.5, "₽")`.
fn split_price(s: &str) -> Option<(f64, String)> {
    let digits: String = s
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '−'))
        .map(|c| match c {
            ',' => '.',
            '−' => '-',
            c => c,
        })
        .collect();
    let currency: String =
        s.chars().filter(|c| !c.is_whitespace() && !c.is_ascii_digit() && !matches!(c, '.' | ',' | '-' | '−' | '+')).collect();
    Some((digits.trim_end_matches('.').parse().ok()?, currency))
}

/// Order dates come as `сегодня, 12:30`, `5 мая, 9:07` or `5 мая 2024, 9:07`,
/// in Russian, Ukrainian or English.
fn parse_date(s: &str, today: i64) -> Option<(i64, u16)> {
    let s = s.to_lowercase();
    let (day, time) = s.rsplit_once(',')?;
    let (h, m) = time.trim().split_once(':')?;
    let minute = h.trim().parse::<u16>().ok()? * 60 + m.get(..2)?.parse::<u16>().ok()?;
    let day = day.trim();
    if ["сегодня", "сьогодні", "today"].contains(&day) {
        return Some((today, minute));
    }
    if ["вчера", "вчора", "yesterday"].contains(&day) {
        return Some((today - 1, minute));
    }
    let mut parts = day.split_whitespace();
    let (a, b) = (parts.next()?, parts.next()?);
    let (d, name) = if a.starts_with(|c: char| c.is_ascii_digit()) { (a, b) } else { (b, a) };
    let d: i64 = d.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok()?;
    const MONTHS: [[&str; 3]; 12] = [
        ["янв", "січ", "jan"],
        ["фев", "лют", "feb"],
        ["мар", "бер", "mar"],
        ["апр", "кві", "apr"],
        ["ма", "тра", "may"],
        ["июн", "чер", "jun"],
        ["июл", "лип", "jul"],
        ["авг", "сер", "aug"],
        ["сен", "вер", "sep"],
        ["окт", "жов", "oct"],
        ["ноя", "лис", "nov"],
        ["дек", "гру", "dec"],
    ];
    let month = MONTHS.iter().position(|m| m.iter().any(|p| name.starts_with(p)))? as i64 + 1;
    let this_year = civil_from_days(today).0;
    let year = parts.next().and_then(|y| y.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok());
    let mut z = days_from_civil(year.unwrap_or(this_year), month, d);
    if year.is_none() && z > today + 1 {
        z = days_from_civil(this_year - 1, month, d);
    }
    Some((z, minute))
}

pub fn parse_sections(html: &str) -> Vec<(i64, String)> {
    let doc = Doc::parse(html);
    let mut out: Vec<(i64, String)> = Vec::new();
    for box_ in doc.find_all("", "offer-list-title-container") {
        let Some(a) = box_.find("a", "") else { continue };
        let href = a.attr("href").unwrap_or_default();
        // `chips` sections (currency) cannot be raised.
        let Some(id) = href.split_once("/lots/").and_then(|(_, r)| r.split('/').next()?.parse::<i64>().ok()) else {
            continue;
        };
        if !out.iter().any(|(i, _)| *i == id) {
            out.push((id, a.text_trim()));
        }
    }
    out
}

pub fn parse_raise(v: &Value) -> RaiseOutcome {
    let msg = v["msg"].as_str().unwrap_or_default().to_owned();
    let error = v["error"].as_bool().unwrap_or(false) || v["error"].as_i64().unwrap_or(0) != 0;
    let has_url = v["url"].as_str().is_some_and(|u| !u.is_empty());
    let wait = num(&v["wait"]).map(|w| w as i64).or_else(|| error.then(|| parse_wait(&msg)).flatten());
    RaiseOutcome { raised: !error && !has_url, message: clean_text(&crate::html::Doc::plain(&msg)), wait }
}

/// `Подождите 3 часа.` to seconds. FunPay rounds up, so aim slightly early.
fn parse_wait(msg: &str) -> Option<i64> {
    let m = msg.to_lowercase();
    if !["подождите", "please wait", "зачекайте"].iter().any(|p| m.contains(p)) {
        return None;
    }
    let n: Option<i64> = m.split(|c: char| !c.is_ascii_digit()).find(|s| !s.is_empty()).and_then(|s| s.parse().ok());
    let has = |w: &[&str]| w.iter().any(|x| m.contains(x));
    Some(if has(&["секунд", "second"]) {
        n.unwrap_or(2)
    } else if has(&["минут", "хвилин", "minute"]) {
        (n.unwrap_or(2) - 1).max(1) * 60
    } else if has(&["час", "годин", "hour"]) {
        n.map_or(3600, |n| n * 3600 - 1800)
    } else {
        60
    })
}

/// The feed also carries FunPay's own notices; a paid order deserves a louder one.
pub fn is_paid_order(text: &str) -> bool {
    text.contains('#') && ["оплатил заказ", "оплатив замовлення", "has paid for order"].iter().any(|p| text.contains(p))
}

/// Looks for a review in the answer of `api/orders/get`. FunPay may include an
/// empty one; only stars or words count, not the seller's own reply.
pub fn any_review(orders: &Value) -> bool {
    orders.as_object().into_iter().flat_map(|o| o.values()).any(|o| {
        let r = &o["review"];
        num(&r["rating"]).is_some_and(|n| n > 0.0) || r["text"].as_str().is_some_and(|t| !t.trim().is_empty())
    })
}

/// The same from an order's page, where stars only exist once there is a review.
pub fn page_has_review(html: &str) -> bool {
    Doc::parse(html).find("", "order-review").is_some_and(|r| r.find("", "rating").is_some())
}

/// FunPay's notice that a buyer wrote (`true`) or deleted (`false`) a review,
/// and the order it is about.
pub fn review_notice(text: &str) -> Option<(bool, String)> {
    let has = |any: &[&str]| any.iter().any(|p| text.contains(p));
    if !text.contains('#') {
        return None;
    }
    let left = if has(&["удалил отзыв", "has deleted their feedback", "видалив відгук"]) {
        false
    } else if has(&[
        "написал отзыв",
        "оставил отзыв",
        "изменил отзыв",
        "has given feedback",
        "has edited their feedback",
        "написав відгук",
        "залишив відгук",
        "змінив відгук",
    ]) {
        true
    } else {
        return None;
    };
    Some((left, order_in(text)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::encode;
    use serde_json::json;

    const CHATS: &str = r#"<div class="contact-list">
<a href="https://funpay.com/chat/?node=111" class="contact-item unread" data-id="111" data-name="users-7-42" data-node-msg="900" data-user-msg="850">
<div class="contact-item-photo"><div class="avatar-photo" style="background-image: url(https://sfunpay.com/s/avatar/a.jpg);"></div></div>
<div class="media-user-name">Buyer1</div><div class="contact-item-message">Привет &amp; пока</div><div class="contact-item-time">17:54</div></a>
<a class="contact-item active" data-id="112" data-name="users-7-43" data-node-msg="800" data-user-msg="800">
<div class="avatar-photo" style="background-image: url(/img/layout/avatar.png);"></div>
<div class="media-user-name">Seller2</div><div class="contact-item-message">⁡ok</div><div class="contact-item-time">вчера</div></a>
<a class="contact-item" data-id="113"><div class="media-user-name">Removed</div></a></div>"#;

    #[test]
    fn chat_list() {
        let c = parse_chats(CHATS);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].id, c[0].last_id, c[0].unread), (111, 900, true));
        assert_eq!((c[0].name.as_str(), c[0].last.as_str(), c[0].time.as_str()), ("Buyer1", "Привет & пока", "17:54"));
        assert_eq!(c[0].avatar, "https://sfunpay.com/s/avatar/a.jpg");
        assert_eq!(c[1].avatar, "https://funpay.com/img/layout/avatar.png");
        assert_eq!((c[1].last.as_str(), c[1].unread), ("ok", false));
    }

    #[test]
    fn messages_inherit_author_and_parse_images() {
        let v = json!([
            {"id": 1, "author": 42, "html": "<div class=\"chat-msg-item chat-msg-with-head\"><div class=\"media-user-name\"><a href=\"https://funpay.com/users/42/\" class=\"chat-msg-author-link\">Buyer1</a> <span class=\"chat-msg-author-label label label-success\">поддержка</span><div class=\"chat-msg-date\" title=\"25 декабря, 17:54:10\">17:54:10</div></div><div class=\"chat-msg-text\">one<br>two</div></div>"},
            {"id": "2", "author": 42, "html": "<div class=\"chat-msg-text\">\u{2061}three</div>"},
            {"id": 3, "author": 42, "html": "<a class=\"chat-img-link\" href=\"https://x/full.png\"><img src=\"https://x/t.png\" alt=\"a.png\"></a>"},
            {"id": 4, "author": 0, "html": "<div role=\"alert\" class=\"alert\">Покупатель Buyer1 оплатил заказ #ABCD1234.</div>"}
        ]);
        let m = parse_messages(&v);
        assert_eq!(m[0].text, "one\ntwo");
        assert_eq!((m[0].time.as_str(), m[0].day.as_str(), m[0].badge.as_str()), ("17:54", "25 декабря", "поддержка"));
        assert_eq!((m[1].id, m[1].author_name.as_str(), m[1].text.as_str()), (2, "Buyer1", "three"));
        assert_eq!(m[2].image.as_deref(), Some("https://x/full.png"));
        assert_eq!(m[2].image_thumb.as_deref(), Some("https://x/t.png"));
        assert!(is_paid_order(&m[3].text));
    }

    #[test]
    fn reviews() {
        let order = |review: Value| json!({"ABCD1234": {"order_uid": "ABCD1234", "review": review}});
        assert!(any_review(&order(json!({"text": "ok", "rating": 5, "reply": null, "hidden": false}))));
        assert!(any_review(&order(json!({"text": "", "rating": 4, "reply": null, "hidden": true}))));
        assert!(!any_review(&order(json!({"text": null, "rating": null, "reply": "thanks", "hidden": false}))));
        assert!(!any_review(&order(Value::Null)) && !any_review(&json!({})));

        // Taken from a real order page without a review.
        let empty = r#"<div class="order-review"><h5>Отзыв</h5><div class="review-container" data-rating-max="5"><div class="review-item-row"><div class="review-item-text"><span class="text-muted review-empty-text">Отсутствует.</span></div></div></div></div>"#;
        assert!(!page_has_review(empty));
        assert!(page_has_review(
            r#"<div class="order-review"><div class="review-item-rating"><div class="rating"><div class="rating5"></div></div></div></div>"#
        ));

        let order = || "ABCD1234".to_owned();
        assert_eq!(review_notice("Покупатель Bob написал отзыв к заказу #ABCD1234."), Some((true, order())));
        assert_eq!(review_notice("Покупець Bob залишив відгук до замовлення #ABCD1234."), Some((true, order())));
        assert_eq!(review_notice("The buyer Bob has deleted their feedback to the order #ABCD1234."), Some((false, order())));
        assert_eq!(review_notice("Продавець Al змінив відповідь на відгук до замовлення #ABCD1234."), None);
        assert_eq!(review_notice("Продавец Al ответил на отзыв к заказу #ABCD1234."), None);
        assert_eq!(review_notice("можно отзыв?"), None);
    }

    #[test]
    fn reviews_on_the_profile() {
        // The markup of FunPay's own pages, shortened.
        let html = r##"<div class="user-link-name">Me</div><form><input type="hidden" name="continue" value="WRONG"></form>
<div class="rating-value text-nowrap"><span class="big">4.7</span> <span>из 5</span></div><div class="rating-full"><div class="rating-full-item5"><div class="rating-mini"></div><div class="rating-progress"><div style="width: 82%;"></div></div></div> <div class="rating-full-item1"><div class="rating-progress"><div style="width: 13.4%;"></div></div></div></div>
<div class="rating-full-count"><a href="https://funpay.com/users/2/#reviews">Всего 1 415<br>
 отзывов</a></div>
<ul><li><span class="review-rating"><div class="rating"><div class="rating1"></div></div></span></li></ul>
<div class="dyn-table"><div class="dyn-table-body"><div class="review-container"><div class="review-item"><div class="review-item-row"><div class="review-compiled-review">
<div class="review-item-user"><div class="review-item-photo"><a href="https://funpay.com/users/42/"><img src="/img/layout/avatar.png" alt="" /></a></div>
<div class="review-item-rating pull-right hidden-xs"><div class="rating"><div class="rating5"></div></div></div>
<div class="media-user-name"><a href="https://funpay.com/users/42/">Buyer1</a></div><div class="review-item-order"><a href="https://funpay.com/orders/Z6ELKTKG/">Заказ
   #Z6ELKTKG</a></div><div class="review-item-date">11 августа 2022 в 18:12, 2 года назад</div><div class="review-item-detail">Dota 2, 100 ₽</div></div>
<div class="review-item-text">
   Быстро &amp; без траблов.<br>
   Спасибо </div></div></div>
<div class="review-item-row"><div class="h5 mb5">Ответ продавца</div><div class="review-item-answer review-compiled-reply"><div>Обращайтесь</div></div></div></div></div>
<div class="review-container"><div class="review-item"><div class="review-item-user"><div class="review-item-photo"><img src="https://sfunpay.com/s/avatar/a.jpg"></div><div class="rating"><div class="rating2"></div></div><div class="review-item-date">В этом месяце</div><div class="review-item-detail">Dota 2, 10 ₽</div></div><div class="review-item-text"></div></div></div></div></div>
<form method="post" class="dyn-table-form" action="https://funpay.com/users/reviews"><input type="hidden" name="user_id" value="7"><input type="hidden" name="continue" value="NEXT1"><input type="hidden" name="filter" value=""></form>"##;
        let r = parse_reviews(html);
        assert_eq!(r.rating, Some(Rating { average: "4.7".into(), count: 1415, shares: [82, 0, 0, 0, 13] }));
        assert_eq!(r.next.as_deref(), Some("NEXT1"));
        assert_eq!(r.items.len(), 2);
        let a = &r.items[0];
        assert_eq!((a.stars, a.text.as_str(), a.reply.as_str()), (5, "Быстро & без траблов.\nСпасибо", "Обращайтесь"));
        assert_eq!((a.who.as_str(), a.who_id, a.order.as_str()), ("Buyer1", 42, "Z6ELKTKG"));
        assert_eq!((a.date_text.as_str(), a.detail.as_str()), ("11 августа 2022 в 18:12", "Dota 2, 100 ₽"));
        assert_eq!(a.avatar, "https://funpay.com/img/layout/avatar.png");
        let b = &r.items[1];
        assert_eq!((b.stars, b.text.as_str(), b.who.as_str(), b.who_id, b.order.as_str()), (2, "", "", 0, ""));
        assert_eq!((b.date_text.as_str(), b.avatar.as_str()), ("В этом месяце", "https://sfunpay.com/s/avatar/a.jpg"));

        let last = parse_reviews(r#"<form action="https://funpay.com/uk/users/reviews"><input name="continue" value=""></form>"#);
        assert_eq!(last, Reviews::default());
    }

    #[test]
    fn orders_page() {
        let html = r##"<a href="https://funpay.com/orders/ABCD1234/" class="tc-item info"><div class="tc-date"><div class="tc-date-time">сегодня, 12:30</div><div class="tc-date-left">5 минут назад</div></div><div class="tc-order">#ABCD1234</div><div class="order-desc"><div>100 gems, 2 шт.</div><div class="text-muted">Game, Gems</div></div><div class="tc-user"><div class="media-user-name"><span class="pseudo-a" data-href="https://funpay.com/users/42/">Buyer1</span></div></div><div class="tc-status">Оплачен</div><div class="tc-price tc-seller-sum">1 250.50 <span class="unit">₽</span></div></a>
<a class="tc-item warning"><div class="tc-date-time">5 мая 2024, 9:07</div><div class="tc-order">#ZZZZ0000</div><div class="order-desc"><div>x</div></div><div class="tc-price">10 $</div></a>
<a class="tc-item"><div class="tc-date-time">30 December, 9:07</div><div class="tc-order">#YYYY0000</div><div class="tc-price">0.5 €</div></a>
<form><input type="hidden" name="continue" value="QQQQ1111"></form>"##;
        let today = days_from_civil(2026, 12, 25);
        let (o, next) = parse_orders(html, today);
        assert_eq!(next.as_deref(), Some("QQQQ1111"));
        assert_eq!(o.len(), 3);
        assert_eq!((o[0].price, o[0].currency.as_str(), o[0].state), (1250.5, "₽", OrderState::Paid));
        assert_eq!((o[0].who.as_str(), o[0].who_id, o[0].section.as_str()), ("Buyer1", 42, "Game, Gems"));
        assert_eq!((o[0].day, o[0].minute), (Some(today), 750));
        assert_eq!((o[1].state, o[1].day), (OrderState::Refunded, Some(days_from_civil(2024, 5, 5))));
        // A bare month later than today belongs to last year.
        assert_eq!(o[2].day, Some(days_from_civil(2025, 12, 30)));
    }

    #[test]
    fn finances_page() {
        // The markup of FunPay's own page, including the `</div` it can leave open.
        let html = r#"<div class="user-link-name">Me</div><span class="balances-value">1 250.50 ₽</span><span class="balances-value">1 000 ₽</span><span class="balances-value">3 $</span>
<div class="tc tc-finance"><div class="dyn-table-body">
<div class="tc-item transaction-status-complete" data-transaction="75"><div class="tc-date"><span class="tc-date-time">30 октября 2022, 14:12 </span><span class="tc-date-left">2 года назад</span></div>
<div class="tc-desc"><span class="tc-title">Заказ #NZF6TSZG</span></div><div class="tc-status transaction-status">Завершено</div><div class="tc-price">&minus; 68.52 <span class="unit">₽</span></div></div
<div class="tc-item transaction-status-complete" data-transaction="72"><div class="tc-desc"><span class="tc-title">Пополнение</span></div><div class="tc-price">+ 57.20 <span class="unit">₽</span></div></div>
<div class="tc-item transaction-status-cancel" data-transaction="70"><div class="tc-desc"><span class="tc-title">Вывод</span><span class="tc-payment-number">•• 1232</span></div><div class="tc-price">&minus; 271.00 <span class="unit">₽</span></div></div>
</div></div><form class="dyn-table-form"><input type="hidden" name="user_id" value="7"><input type="hidden" name="continue" value="269"></form>"#;
        let f = parse_finances(html);
        assert_eq!(f.next.as_deref(), Some("269"));
        assert_eq!(f.balances, Some(vec![("₽".into(), 1250.5, Some(1000.0)), ("$".into(), 3.0, None)]));
        assert_eq!(f.items.iter().map(|m| m.amount).collect::<Vec<_>>(), [-68.52, 57.2, -271.0]);
        assert_eq!((f.items[0].title.as_str(), f.items[0].currency.as_str()), ("Заказ #NZF6TSZG", "₽"));
        assert_eq!((f.items[2].state, f.items[2].note.as_str()), (MoneyState::Cancelled, "•• 1232"));
        let attrs =
            parse_finances(r#"<select data-balance-total-rub="10.5" data-balance-rub="4" data-balance-total-usd="0"></select>"#);
        assert_eq!(attrs.balances, Some(vec![("₽".into(), 10.5, Some(4.0)), ("$".into(), 0.0, None)]));
    }

    #[test]
    fn months_in_all_languages() {
        let today = days_from_civil(2026, 12, 25);
        for (s, m) in [
            ("1 января, 0:00", 1),
            ("1 лютого, 0:00", 2),
            ("1 марта, 0:00", 3),
            ("1 березня, 0:00", 3),
            ("1 March, 0:00", 3),
            ("1 квітня, 0:00", 4),
            ("1 мая, 0:00", 5),
            ("1 травня, 0:00", 5),
            ("1 May, 0:00", 5),
            ("June 1, 0:00", 6),
            ("1 червня, 0:00", 6),
            ("1 июля, 0:00", 7),
            ("1 липня, 0:00", 7),
            ("1 серпня, 0:00", 8),
            ("1 вересня, 0:00", 9),
            ("1 жовтня, 0:00", 10),
            ("1 листопада, 0:00", 11),
            ("1 грудня, 0:00", 12),
        ] {
            assert_eq!(parse_date(s, today), Some((days_from_civil(2026, m, 1), 0)), "{s}");
        }
        assert_eq!(parse_date("nonsense", today), None);
    }

    #[test]
    fn raise_answers() {
        let ok = parse_raise(&json!({"msg": "Предложения подняты.", "error": false}));
        assert!(ok.raised && ok.wait.is_none());
        let wait = parse_raise(&json!({"msg": "Подождите 3 часа.", "error": true}));
        assert_eq!((wait.raised, wait.wait), (false, Some(9000)));
        let w = |m| parse_raise(&json!({"msg": m, "error": 1})).wait;
        assert_eq!(w("Please wait 5 minutes."), Some(240));
        assert_eq!(w("Зачекайте годину."), Some(3600));
        assert_eq!(w("Нет предложений"), None);
        assert_eq!(parse_raise(&json!({"error": true, "msg": "x", "wait": 77})).wait, Some(77));
    }

    #[test]
    fn home_page_and_sections() {
        let html = r#"<body data-app-data="{&quot;locale&quot;:&quot;uk&quot;,&quot;csrf-token&quot;:&quot;tok&quot;,&quot;userId&quot;:7}"><div class="user-link-name">Me</div>
<div class="offer-list-title-container"><div class="offer-list-title"><h3><a href="https://funpay.com/lots/210/trade">Gems</a></h3></div></div>
<div class="offer-list-title-container"><h3><a href="https://funpay.com/chips/12/trade">Gold</a></h3></div></body>"#;
        let (me, csrf, locale) = parse_home(html).unwrap();
        assert_eq!((me.id, me.name.as_str(), csrf.as_str(), locale.as_str()), (7, "Me", "tok", "uk"));
        assert_eq!(parse_sections(html), vec![(210, "Gems".to_owned())]);
        assert!(parse_home("<body data-app-data=\"{}\"></body>").is_none());
    }

    #[test]
    fn viewing_and_encoding() {
        let v = json!({"data": {"html": {"desktop": "<a href=\"https://funpay.com/lots/offer?id=5\">Gems</a>"}}});
        assert_eq!(parse_viewing(&v), ("Gems".into(), "https://funpay.com/lots/offer?id=5".into()));
        assert_eq!(parse_viewing(&json!({"data": false})), Default::default());
        assert_eq!(encode("a b&ї"), "a%20b%26%D1%97");
    }
}
