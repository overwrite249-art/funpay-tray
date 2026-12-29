//! The account's own offers, section by section.
use crate::html::{Doc, El};
use crate::i18n::t;
use crate::site::{Block, Field, FieldKind, Form, Page, Posted, local};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Section {
    /// `lots/210` or `chips/12`.
    pub path: String,
    pub name: String,
    /// How many offers are on sale there, as the profile shows.
    pub count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub id: String,
    pub title: String,
    /// Server, side and the like.
    pub note: String,
    /// As shown, `310 ₴`.
    pub price: String,
    pub amount: String,
    pub on: bool,
    /// FunPay hands out the goods by itself.
    pub auto: bool,
    /// Deleted a moment ago; FunPay can still bring it back.
    pub deleted: bool,
}

/// The offers of one section, from its `/trade` page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Listing {
    pub path: String,
    /// `World of Warcraft, Послуги`.
    pub name: String,
    pub offers: Vec<Offer>,
    /// What FunPay calls this kind of section when an offer is switched, `lot`.
    pub kind: String,
    /// Path of the page that adds an offer.
    pub add: String,
}

/// `lots/210` from any address inside that section.
fn section_path(url: &str) -> Option<String> {
    let path = local(url)?;
    let mut parts = path.split(['/', '?']);
    let (kind, id) = (parts.next()?, parts.next()?);
    let known = matches!(kind, "lots" | "chips") && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
    known.then(|| format!("{kind}/{id}"))
}

/// The number of a section, `210` for `lots/210`.
fn node(path: &str) -> &str {
    path.split('/').nth(1).unwrap_or_default()
}

/// The page with the site's editor of an offer.
pub fn editor_path(path: &str, id: &str) -> String {
    format!("lots/offerEdit?node={}&offer={}", node(path), crate::api::encode(id))
}

/// Where a new offer is added, if the site's own link isn't known.
pub fn new_path(path: &str) -> String {
    if path.starts_with("chips/") { format!("{path}/trade") } else { format!("lots/offerEdit?node={}", node(path)) }
}

/// Text on one line without extra spaces.
fn words(el: El<'_, '_>) -> String {
    el.text().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Sections with offers, from the account's profile page.
pub fn sections(html: &str) -> Vec<Section> {
    let doc = Doc::parse(html);
    let mut out: Vec<Section> = vec![];
    // The offers follow the title of their section.
    let mut open = None;
    for el in doc.elements() {
        if el.has_class("offer-list-title-container") {
            open = el.find_all("a", "").find_map(|a| Some((section_path(&a.attr("href")?)?, words(a)))).map(|(path, name)| {
                out.iter().position(|s| s.path == path).unwrap_or_else(|| {
                    out.push(Section { path, name, count: 0 });
                    out.len() - 1
                })
            });
        } else if el.is("a", "tc-item")
            && let Some(s) = open.and_then(|i: usize| out.get_mut(i))
        {
            s.count += 1;
        }
    }
    out
}

/// The offer's number from an address like `lots/offerEdit?node=210&offer=5`.
fn id_in(url: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    let value = |name: &str| query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('='));
    let id = value("offer").or_else(|| value("id"))?;
    let id = id.split('#').next().unwrap_or_default();
    (!id.is_empty() && id != "0").then(|| id.to_owned())
}

pub fn listing(html: &str, path: &str) -> Listing {
    let doc = Doc::parse(html);
    let title = doc.find("h1", "").map(words).filter(|t| !t.is_empty());
    let title = title.or_else(|| Some(words(doc.find("title", "")?).trim_end_matches("/ FunPay").trim().to_owned()));
    let kind = doc.find("", "showcase-table").and_then(|t| t.attr("data-section-type")).filter(|k| !k.is_empty());
    let kind = kind.unwrap_or_else(|| if path.starts_with("chips/") { "chip" } else { "lot" }.into());
    let add = doc.find_all("a", "").filter_map(|a| local(&a.attr("href")?)).find(|to| {
        // An offer's own row leads to the same page, but with its number.
        to.starts_with("lots/offerEdit") && id_in(to).is_none()
    });
    let add = add.unwrap_or_else(|| new_path(path));
    let mut offers: Vec<Offer> = vec![];
    for row in doc.find_all("", "tc-item") {
        if let Some(o) = offer(row).or_else(|| chip(row))
            && !offers.iter().any(|x| x.id == o.id)
        {
            offers.push(o);
        }
    }
    Listing { path: path.to_owned(), name: title.unwrap_or_default(), offers, kind, add }
}

fn cell(row: El<'_, '_>, class: &str) -> String {
    row.find("", class).map(words).unwrap_or_default()
}

fn note(row: El<'_, '_>) -> String {
    let parts = [cell(row, "tc-server"), cell(row, "tc-side")];
    parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

/// A row of the own offers of a `lots` section.
fn offer(row: El<'_, '_>) -> Option<Offer> {
    let id = row.attr("data-offer").filter(|id| !id.is_empty());
    let id = id.or_else(|| id_in(&row.attr("href")?))?;
    let price = row.find("", "tc-price");
    // The cell also holds the buttons; the price itself is the part with the currency.
    let shown = price.and_then(|p| p.find_all("div", "").find(|d| d.find("", "unit").is_some())).or(price);
    let act = |name: &str| row.find_all("", "").any(|e| e.attr_raw("data-action") == Some(name));
    let deleted = row.has_class("deleted") || act("restore");
    Some(Offer {
        id,
        title: cell(row, "tc-desc-text"),
        note: note(row),
        price: shown.map(words).unwrap_or_default(),
        amount: cell(row, "tc-amount"),
        on: !(deleted || row.has_class("deactivated") || row.has_class("warning") || act("activate")),
        auto: row.find("", "auto-dlv-icon").is_some(),
        deleted,
    })
}

/// A row of the one large form that `chips` sections have. Only rows in use
/// count: the form lists every server of the game.
fn chip(row: El<'_, '_>) -> Option<Offer> {
    let input = |end: &str| row.find_all("input", "").find(|i| i.attr_raw("name").is_some_and(|n| n.ends_with(end)));
    let price = input("[price]")?;
    let value = |i: Option<El<'_, '_>>| i.and_then(|i| i.attr("value")).unwrap_or_default().trim().to_owned();
    let on = input("[active]").is_some_and(|i| i.attr_raw("checked").is_some());
    let (cost, amount) = (value(Some(price)), value(input("[amount]")));
    if !on && cost.is_empty() && amount.is_empty() {
        return None;
    }
    let name = price.attr("name")?;
    let unit = cell(row, "unit");
    Some(Offer {
        id: name.trim_end_matches("[price]").to_owned(),
        title: note(row),
        price: format!("{cost} {unit}").trim().to_owned(),
        amount,
        on,
        ..Offer::default()
    })
}

// ---- numbers ----

/// The number in a shown price or amount: `1 250.50 ₴` is 1250.5.
pub fn number(shown: &str) -> Option<f64> {
    let digits: String = shown
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit() || c.is_whitespace() || matches!(c, '.' | ','))
        .filter(|c| !c.is_whitespace())
        .map(|c| if c == ',' { '.' } else { c })
        .collect();
    digits.trim_end_matches('.').parse().ok().filter(|v: &f64| v.is_finite())
}

/// A price as typed by hand, ready to be sent; `None` if it is none.
pub fn typed_price(text: &str) -> Option<String> {
    let s: String = text.chars().filter(|c| !c.is_whitespace()).map(|c| if c == ',' { '.' } else { c }).collect();
    let plain = s.bytes().all(|b| b.is_ascii_digit() || b == b'.') && s.starts_with(|c: char| c.is_ascii_digit());
    let v: f64 = s.parse().ok().filter(|_| plain)?;
    (v > 0.0 && v < 1e9).then(|| s.trim_end_matches('.').to_owned())
}

pub fn typed_amount(text: &str) -> Option<String> {
    let s: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let v: u64 = s.parse().ok().filter(|_| s.bytes().all(|b| b.is_ascii_digit()))?;
    (v < 1_000_000_000_000).then(|| v.to_string())
}

/// A price changed by so many percent, in whole cents and never free.
pub fn by_percent(price: f64, percent: f64) -> f64 {
    // The tiny extra makes up for halves that binary numbers store as a bit less.
    let cents = (price * (100.0 + percent) + 1e-6).round();
    cents.max(1.0) / 100.0
}

/// `95.5` without needless zeros, as the editor takes it.
pub fn plain(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Puts a new number into a shown price, keeping its currency.
pub fn with_number(shown: &str, new: &str) -> String {
    let is_unit = |c: &char| !c.is_whitespace() && !c.is_ascii_digit() && !matches!(c, '.' | ',');
    let unit: String = shown.chars().filter(is_unit).collect();
    let new = number(new).map_or_else(|| new.to_owned(), crate::model::money);
    format!("{new} {unit}").trim().to_owned()
}

// ---- the editor's form ----

/// The form that saves an offer.
pub fn editor(page: &Page) -> Option<&Form> {
    fn find(blocks: &[Block]) -> Option<&Form> {
        blocks.iter().find_map(|b| match b {
            Block::Form(f) if f.action.contains("offerSave") => Some(f),
            Block::Group(inner) => find(inner),
            _ => None,
        })
    }
    find(&page.blocks)
}

/// What a field holds now; nothing for a box that is not checked.
fn value(f: &Field) -> &str {
    match f.kind {
        FieldKind::Check if !f.on => "",
        FieldKind::Check if f.value.is_empty() => "on",
        _ => &f.value,
    }
}

/// Everything the form holds as it stands. Fields that depend on others go
/// along even if they are unused now, so that nothing in an offer gets lost.
pub fn sent(form: &Form) -> Vec<(String, String)> {
    let taking_part = |f: &&Field| !f.name.is_empty() && !(f.kind == FieldKind::Check && !f.on);
    form.fields.iter().filter(taking_part).map(|f| (f.name.clone(), value(f).to_owned())).collect()
}

/// What a field of this offer's editor holds, if it can be changed there.
pub fn current<'a>(form: &'a Form, id: &str, name: &str) -> Option<&'a str> {
    let one = |name: &str| {
        let mut all = form.fields.iter().filter(|f| f.name == name);
        all.next().filter(|_| all.next().is_none())
    };
    // The right offer, and a form that FunPay will accept.
    let right = !form.get && one("csrf_token").is_some() && one("offer_id").is_some_and(|f| f.value == id);
    let field = one(name).filter(|f| right && !f.locked && f.kind == FieldKind::Line && f.needs.is_none())?;
    Some(&field.value)
}

/// The whole form with one field changed; `None` if it isn't what was expected.
pub fn change(form: &Form, id: &str, name: &str, new: &str) -> Option<Vec<(String, String)>> {
    current(form, id, name)?;
    let mut fields = sent(form);
    fields.iter_mut().find(|f| f.0 == name)?.1 = new.to_owned();
    Some(fields)
}

/// Why FunPay did not do what was asked, or `None` if it did.
pub fn refusal(p: &Posted) -> Option<String> {
    // The reasons at the fields say more than the general one.
    let why: Vec<&str> = p.errors.iter().map(|e| if e.1.is_empty() { &*e.0 } else { &*e.1 }).collect();
    if !why.is_empty() {
        return Some(why.join("; "));
    }
    if !p.error.is_empty() {
        return Some(p.error.clone());
    }
    // A page or a dialog instead of a plain yes.
    let odd = t("FunPay gave an unexpected answer, check this offer", "FunPay відповів незвично, перевірте цю пропозицію");
    p.page.as_ref().map(|_| odd.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROFILE: &str = r#"<div class="mb20"><div class="offer"><div class="offer-list-title-container">
        <div class="offer-list-title"><h3><a href="https://funpay.com/uk/lots/210/trade">Предмети   Dota 2</a></h3></div></div>
        <div class="tc showcase-table" data-section-type="lot"><div class="tc-header"></div>
        <a href="https://funpay.com/uk/lots/offer?id=1" class="tc-item"></a><a href="https://funpay.com/uk/lots/offer?id=2" class="tc-item warning"></a></div></div>
        <div class="offer"><div class="offer-list-title-container"><h3><a href="https://funpay.com/uk/chips/2/">Золото</a></h3></div>
        <a class="tc-item" href="https://funpay.com/uk/chips/offer?id=7-2-2-1-0"></a></div>
        <div class="offer"><div class="offer-list-title-container"><h3><a href="https://evil.io/lots/5/">?</a></h3></div><a class="tc-item"></a></div></div>"#;

    #[test]
    fn sections_of_the_profile() {
        let s = |path: &str, name: &str, count| Section { path: path.into(), name: name.into(), count };
        assert_eq!(sections(PROFILE), [s("lots/210", "Предмети Dota 2", 2), s("chips/2", "Золото", 1)]);
        assert!(sections("<html>").is_empty());
    }

    #[test]
    fn own_offers_of_a_section() {
        let html = r#"<title>Мої пропозиції / FunPay</title><h1>Предмети
            Dota 2</h1><a class="btn" href="https://funpay.com/uk/lots/offerEdit?node=210&amp;location=trade">Додати</a>
            <div class="tc showcase-table showcase-has-actions" data-section-type="lot"><div class="tc-header"><div class="tc-price">Ціна</div></div>
            <a href="https://funpay.com/uk/lots/offerEdit?node=210&amp;offer=11&amp;location=trade" class="tc-item" data-offer="11">
              <div class="tc-server hidden-xs">EU</div><div class="tc-side">Альянс</div>
              <div class="tc-desc"><div class="tc-server-inside">EU</div><div class="tc-desc-text">Меч &amp; щит</div></div>
              <div class="tc-amount hidden-xxs">1 200</div>
              <div class="tc-price" data-s="1310.5"><div>1 310.50 <span class="unit">₴</span></div>
                <div class="sc-offer-icons"><i class="auto-dlv-icon"></i></div><i class="fa fa-eye-slash" data-action="deactivate"></i></div></a>
            <a href="https://funpay.com/uk/lots/offerEdit?node=210&amp;offer=12" class="tc-item warning deactivated">
              <div class="tc-desc"><div class="tc-desc-text">Лук</div></div><div class="tc-price"><div>5 <span class="unit">₴</span></div></div></a>
            <a class="tc-item"><div class="tc-desc-text">Реклама</div></a></div>"#;
        let l = listing(html, "lots/210");
        assert_eq!((l.name.as_str(), l.kind.as_str()), ("Предмети Dota 2", "lot"));
        assert_eq!(l.add, "lots/offerEdit?node=210&location=trade");
        assert_eq!(l.offers.len(), 2);
        let o = &l.offers[0];
        assert_eq!((o.id.as_str(), o.title.as_str(), o.note.as_str()), ("11", "Меч & щит", "EU, Альянс"));
        assert_eq!((o.price.as_str(), o.amount.as_str(), o.on, o.auto), ("1 310.50 ₴", "1 200", true, true));
        assert_eq!((l.offers[1].id.as_str(), l.offers[1].on, l.offers[1].amount.as_str()), ("12", false, ""));
        // Nothing known on the page: still a place to add an offer.
        let l = listing("<p>?", "lots/5");
        assert!(l.offers.is_empty());
        assert_eq!(l.add, "lots/offerEdit?node=5");
    }

    #[test]
    fn currency_rows_in_use() {
        let html = r#"<form action="https://funpay.com/chips/saveOffers"><div class="tc-item"><div class="tc-server">Kazzak</div><div class="tc-side">Орда</div>
            <input type="checkbox" name="offers[9][1][active]" checked><input class="amount" name="offers[9][1][amount]" value="500">
            <input class="price" name="offers[9][1][price]" value="0.35"><span class="unit">₴</span></div>
            <div class="tc-item"><div class="tc-server">Drak</div><input type="checkbox" name="offers[10][1][active]"><input name="offers[10][1][amount]" value="">
            <input name="offers[10][1][price]" value=""></div></form>"#;
        let l = listing(html, "chips/2");
        assert_eq!((l.kind.as_str(), l.add.as_str(), l.offers.len()), ("chip", "chips/2/trade", 1));
        let o = &l.offers[0];
        assert_eq!((o.title.as_str(), o.price.as_str(), o.amount.as_str(), o.on), ("Kazzak, Орда", "0.35 ₴", "500", true));
    }

    #[test]
    fn numbers_shown_and_typed() {
        assert_eq!(number("1 250.50 ₴"), Some(1250.5));
        assert_eq!(number("0,133\u{a0}€"), Some(0.133));
        assert_eq!(number("$ 5"), Some(5.0));
        assert_eq!(number("немає"), None);
        assert_eq!(typed_price(" 1 200,50 ").as_deref(), Some("1200.50"));
        assert_eq!(typed_price("12.").as_deref(), Some("12"));
        for bad in ["", "0", "0.00", "-5", "+5", "1e5", "1.2.3", "ціна", "inf", ".", "99999999999"] {
            assert_eq!(typed_price(bad), None, "{bad}");
        }
        assert_eq!(typed_amount("1 000").as_deref(), Some("1000"));
        assert_eq!(typed_amount("007").as_deref(), Some("7"));
        for bad in ["", "-1", "+1", "1.5", "x"] {
            assert_eq!(typed_amount(bad), None, "{bad}");
        }
        assert_eq!(with_number("1 310.50 ₴", "1400.5"), "1\u{a0}400.50 ₴");
        assert_eq!(with_number("5 $", "6"), "6 $");
    }

    #[test]
    fn percent_keeps_cents() {
        let p = |v, by| plain(by_percent(v, by));
        assert_eq!(p(100.0, 5.0), "105");
        assert_eq!(p(100.0, -5.0), "95");
        assert_eq!(p(310.0, 7.5), "333.25");
        assert_eq!(p(1.15, 0.0), "1.15");
        assert_eq!(p(2.01, 50.0), "3.02");
        assert_eq!(p(99.99, 10.0), "109.99");
        assert_eq!(p(0.01, -50.0), "0.01");
        assert_eq!(p(5.0, -100.0), "0.01");
        assert_eq!(plain(100.0), "100");
        assert_eq!(plain(12.5), "12.5");
    }

    fn field(name: &str, value: &str, kind: FieldKind) -> Field {
        Field { name: name.into(), value: value.into(), kind, ..Field::default() }
    }

    fn form() -> Form {
        let check = |name: &str, on| Field { on, ..field(name, "", FieldKind::Check) };
        let only = |name: &str, needs: (&str, &str)| Field {
            needs: Some((needs.0.into(), vec![needs.1.into()])),
            ..field(name, "x", FieldKind::Line)
        };
        let fields = vec![
            field("csrf_token", "t", FieldKind::Hidden),
            field("offer_id", "11", FieldKind::Hidden),
            field("node_id", "210", FieldKind::Hidden),
            field("deleted", "", FieldKind::Hidden),
            field("fields[type]", "a", FieldKind::Choice(vec![("a".into(), "A".into()), ("b".into(), "B".into())])),
            only("fields[a]", ("fields[type]", "a")),
            only("fields[b]", ("fields[type]", "b")),
            only("fields[c]", ("fields[b]", "x")),
            field("fields[desc][uk]", "Рядок\nдва", FieldKind::Long),
            field("", "?", FieldKind::Line),
            field("price", "100", FieldKind::Line),
            field("amount", "", FieldKind::Line),
            check("active", true),
            check("deactivate_after_sale", false),
        ];
        Form { action: "lots/offerSave".into(), fields, ..Form::default() }
    }

    #[test]
    fn only_the_price_changes() {
        let f = form();
        let was = sent(&f);
        let names: Vec<&str> = was.iter().map(|x| &*x.0).collect();
        let want =
            "csrf_token offer_id node_id deleted fields[type] fields[a] fields[b] fields[c] fields[desc][uk] price amount active";
        assert_eq!(names.join(" "), want);
        assert_eq!(was.last(), Some(&("active".to_owned(), "on".to_owned())));
        let now = change(&f, "11", "price", "95.5").unwrap();
        let differ: Vec<_> = was.iter().zip(&now).filter(|(a, b)| a != b).map(|(_, b)| b.clone()).collect();
        assert_eq!((was.len(), differ), (now.len(), vec![("price".to_owned(), "95.5".to_owned())]));
    }

    #[test]
    fn an_odd_editor_changes_nothing() {
        assert_eq!(change(&form(), "12", "price", "1"), None, "another offer");
        assert_eq!(change(&form(), "11", "cost", "1"), None, "no such field");
        for name in ["csrf_token", "offer_id", "price"] {
            let mut f = form();
            f.fields.retain(|x| x.name != name);
            assert_eq!(change(&f, "11", "price", "1"), None, "without {name}");
        }
        let with = |change: fn(&mut Field)| {
            let mut f = form();
            f.fields.iter_mut().filter(|f| f.name == "price").for_each(change);
            f
        };
        assert_eq!(change(&with(|f| f.locked = true), "11", "price", "1"), None, "locked");
        assert_eq!(change(&with(|f| f.kind = FieldKind::Hidden), "11", "price", "1"), None, "hidden");
        assert_eq!(change(&with(|f| f.needs = Some(("active".into(), vec!["".into()]))), "11", "price", "1"), None, "unused");
        let mut twice = form();
        twice.fields.push(field("price", "2", FieldKind::Line));
        assert_eq!(change(&twice, "11", "price", "1"), None, "two prices");
    }

    #[test]
    fn the_editor_may_be_nested() {
        let other = Form { action: "chat/send".into(), ..Form::default() };
        let inner = Block::Group(vec![Block::Line, Block::Group(vec![Block::Form(form())])]);
        let mut page = Page { blocks: vec![Block::Form(other), inner], ..Page::default() };
        assert_eq!(editor(&page).map(|f| f.fields.len()), Some(form().fields.len()));
        page.blocks.pop();
        assert!(editor(&page).is_none());
    }

    #[test]
    fn refusals() {
        assert_eq!(refusal(&Posted::default()), None);
        assert_eq!(refusal(&Posted { error: "Ні".into(), ..Posted::default() }).as_deref(), Some("Ні"));
        let errors = vec![("price".to_owned(), "Замала ціна".to_owned()), ("x".to_owned(), String::new())];
        let p = Posted { errors, error: "Помилка".into(), ..Posted::default() };
        assert_eq!(refusal(&p).as_deref(), Some("Замала ціна; x"));
        assert!(refusal(&Posted { page: Some(Page::default()), ..Posted::default() }).is_some());
    }
}
