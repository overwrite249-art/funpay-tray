//! Withdrawing money: what the balance page offers, and what FunPay answers.
//! The steps are those of the site's own script: FunPay first returns a
//! preview, and only the second request moves money.
use crate::html::Doc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Desk {
    /// Where the form goes, `withdraw/withdraw`.
    pub action: String,
    pub hidden: Vec<(String, String)>,
    pub currencies: Vec<Currency>,
    /// Name of the bank field and its choices, for transfers by phone number.
    pub banks: Option<(String, Vec<(String, String)>)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Currency {
    pub id: String,
    pub name: String,
    pub unit: String,
    pub channels: Vec<Channel>,
}

/// A way to receive the money.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub fee: String,
    pub chosen: bool,
    pub unit: String,
    /// What the address is called: card number, phone and so on.
    pub wallet: String,
    /// Addresses used before.
    pub saved: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub error: String,
    pub wallet: String,
    pub amount_int: String,
    pub amount_ext: String,
    pub bank: String,
    /// FunPay wants a code from the authenticator app.
    pub code: bool,
    /// The money is on its way.
    pub done: bool,
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => Doc::plain(s).trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// Entries of a list or of an object, with their keys.
fn entries(v: &Value) -> Vec<(String, &Value)> {
    match v {
        Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Value::Array(a) => a.iter().enumerate().map(|(i, v)| (i.to_string(), v)).collect(),
        _ => vec![],
    }
}

/// `None` if the page has no place to withdraw from.
pub fn desk(html: &str) -> Option<Desk> {
    let doc = Doc::parse(html);
    let area = doc.find("", "withdraw-box")?;
    let data: Value = serde_json::from_str(&area.attr("data-data")?).ok()?;
    let form = area.find("form", "")?;
    let action = crate::site::local(&form.attr("action")?)?;
    let hidden = form.find_all("input", "").filter(|i| i.attr_raw("type") == Some("hidden"));
    let hidden = hidden
        .filter_map(|i| Some((i.attr("name")?, i.attr("value").unwrap_or_default())))
        .filter(|(n, _)| !["preview", "currency_id", "ext_currency_id"].contains(&n.as_str()))
        .collect();
    let currencies = entries(&data["currencies"])
        .into_iter()
        .map(|(id, c)| Currency {
            id,
            name: text(&c["name"]),
            unit: text(&c["unit"]),
            channels: entries(&c["channels"])
                .into_iter()
                .map(|(_, ch)| {
                    let id = text(&ch["extCurrency"]);
                    let ext = &data["extCurrencies"][&id];
                    Channel {
                        name: text(&ch["name"]),
                        fee: text(&ch["feeInfo"]),
                        chosen: ch["selected"].as_bool().unwrap_or(false),
                        unit: text(&ext["unit"]),
                        wallet: text(&ext["walletName"]),
                        saved: entries(&ext["wallets"]).into_iter().map(|(_, w)| text(w)).collect(),
                        id,
                    }
                })
                .collect(),
        })
        .filter(|c| !c.channels.is_empty())
        .collect();
    let banks = form.find("", "form-group-fps-bank").and_then(|b| b.find("select", "")).and_then(|s| {
        let options = s.find_all("option", "").map(|o| (o.attr("value").unwrap_or_default(), o.text_trim()));
        Some((s.attr("name")?, options.collect()))
    });
    Some(Desk { action, hidden, currencies, banks })
}

pub fn answer(body: &str) -> Answer {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return Answer { error: "?".into(), ..Answer::default() };
    };
    let set = |v: &Value| match v {
        Value::Null | Value::Bool(false) => false,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    };
    let error = if set(&v["twofactor_error"]) {
        text(&v["twofactor_msg"])
    } else if set(&v["error"]) {
        Some(text(&v["msg"])).filter(|m| !m.is_empty()).unwrap_or_else(|| text(&v["error"]))
    } else {
        String::new()
    };
    let failed = set(&v["twofactor_error"]) || set(&v["error"]);
    Answer {
        error: if failed && error.is_empty() { "?".into() } else { error },
        wallet: text(&v["wallet"]),
        amount_int: text(&v["amount_int"]),
        amount_ext: text(&v["amount_ext"]),
        bank: text(&v["fps_bank_name"]),
        code: set(&v["twofactor_enabled"]),
        done: !failed && set(&v["url"]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_box() {
        let html = r#"<div class="withdraw-box" data-data="{&quot;currencies&quot;:{&quot;rub&quot;:{&quot;name&quot;:&quot;Rubles&quot;,&quot;unit&quot;:&quot;₽&quot;,&quot;channels&quot;:[{&quot;extCurrency&quot;:&quot;card&quot;,&quot;name&quot;:&quot;Card&quot;,&quot;feeInfo&quot;:&quot;3%&quot;,&quot;selected&quot;:true}]},&quot;eur&quot;:{&quot;name&quot;:&quot;Euro&quot;,&quot;unit&quot;:&quot;€&quot;,&quot;channels&quot;:[]}},&quot;extCurrencies&quot;:{&quot;card&quot;:{&quot;name&quot;:&quot;UAH&quot;,&quot;unit&quot;:&quot;₴&quot;,&quot;walletName&quot;:&quot;Card number&quot;,&quot;wallets&quot;:[&quot;1111&quot;]}}}">
<form action="https://funpay.com/uk/withdraw/withdraw"><input type="hidden" name="csrf_token" value="x"><input type="hidden" name="preview" value="1"><div class="form-group-fps-bank"><select name="fps_bank"><option value="7">Bank</option></select></div></form></div>"#;
        let d = desk(html).unwrap();
        assert_eq!(d.action, "withdraw/withdraw");
        assert_eq!(d.hidden, [("csrf_token".to_owned(), "x".to_owned())]);
        assert_eq!(d.currencies.len(), 1);
        let ch = &d.currencies[0].channels[0];
        assert_eq!((ch.id.as_str(), ch.wallet.as_str(), ch.unit.as_str(), ch.chosen), ("card", "Card number", "₴", true));
        assert_eq!(ch.saved, ["1111"]);
        assert_eq!(d.banks, Some(("fps_bank".to_owned(), vec![("7".to_owned(), "Bank".to_owned())])));
        assert!(desk("<div>nothing</div>").is_none());
    }

    #[test]
    fn only_a_new_address_means_done() {
        let preview = answer(r#"{"error":0,"wallet":"1111","amount_int":"100 ₽","amount_ext":"43 ₴","twofactor_enabled":true}"#);
        assert!(!preview.done && preview.code && preview.error.is_empty());
        assert_eq!((preview.wallet.as_str(), preview.amount_ext.as_str()), ("1111", "43 ₴"));
        assert!(answer(r#"{"url":"https://funpay.com/account/balance"}"#).done);
        assert_eq!(answer(r#"{"error":true,"msg":"Мало коштів"}"#).error, "Мало коштів");
        let code = answer(r#"{"twofactor_error":true,"twofactor_msg":"Wrong code","url":""}"#);
        assert!(!code.done && code.error == "Wrong code");
        assert!(!answer("<html>").error.is_empty());
    }
}
