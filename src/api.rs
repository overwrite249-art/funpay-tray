//! FunPay over HTTPS: requests and session handling. `parse.rs` reads the answers.
//!
//! The key is only ever attached to requests for `BASE`; avatars and images are
//! fetched by the window process, which does not know the key.
use crate::model::*;
pub use crate::parse::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub const BASE: &str = "https://funpay.com";
pub const CLIENT: &str = concat!("FunPayTray/", env!("CARGO_PKG_VERSION"));

#[derive(Debug)]
pub enum Error {
    /// The key is wrong, expired, or the session ended.
    Auth,
    Blocked,
    /// Too many requests; wait this long if the server said so.
    Slow(Option<u64>),
    Net(String),
    /// FunPay answered with something this version does not understand.
    Odd(String),
    /// FunPay refused the action and said why.
    Refused(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use crate::i18n::t;
        match self {
            Self::Auth => f.write_str(t("FunPay didn't accept the key", "FunPay не прийняв ключ")),
            Self::Blocked => f.write_str(t("This account is blocked", "Цей акаунт заблоковано")),
            Self::Slow(_) => f.write_str(t("FunPay asked to slow down", "FunPay просить зачекати")),
            Self::Net(e) => write!(f, "{}: {e}", t("No connection", "Немає з'єднання")),
            Self::Odd(e) => write!(f, "{}: {e}", t("Unexpected answer from FunPay", "Неочікувана відповідь FunPay")),
            Self::Refused(e) => f.write_str(e),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Default)]
struct Session {
    cookies: Vec<(String, String)>,
    csrf: String,
    locale: String,
}

pub struct Client {
    agent: ureq::Agent,
    base: String,
    key: Mutex<String>,
    session: Mutex<Session>,
}

enum Body<'a> {
    None,
    Form(String),
    Bytes(&'a [u8], String),
}

pub fn agent(redirects: u32) -> ureq::Agent {
    build(redirects, 20, false)
}

/// For program files: patient, follows GitHub's redirects, never leaves HTTPS.
pub fn downloader(https_only: bool) -> ureq::Agent {
    build(5, 15 * 60, https_only)
}

fn build(redirects: u32, secs: u64, https_only: bool) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(https_only)
        .timeout_global(Some(Duration::from_secs(secs)))
        .timeout_connect(Some(Duration::from_secs(8)))
        .http_status_as_error(false)
        .max_redirects(redirects)
        .max_redirects_will_error(false)
        .max_idle_connections(2)
        .max_idle_connections_per_host(2)
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
        .user_agent(CLIENT)
        .build()
        .into()
}

pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3 / 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl Client {
    pub fn new() -> Self {
        #[cfg(any(debug_assertions, feature = "mock"))]
        let base = std::env::var("FUNPAY_TRAY_BASE").unwrap_or_else(|_| BASE.into());
        #[cfg(not(any(debug_assertions, feature = "mock")))]
        let base = BASE.to_owned();
        Self { agent: agent(0), base, key: Mutex::default(), session: Mutex::default() }
    }

    pub fn set_key(&self, key: &str) {
        *self.key.lock().unwrap() = key.to_owned();
        *self.session.lock().unwrap() = Session::default();
    }

    fn call(&self, method: &str, path: &str, body: Body<'_>, ajax: bool) -> Result<(String, String)> {
        // A form sent the way browsers do it, without a script.
        let as_page = method == "POST" && !ajax && !path.starts_with("api/");
        let (mut method, mut body) = (method, body);
        let mut url = if path.starts_with("api/") || path.starts_with("runner") {
            format!("{}/{path}", self.base)
        } else {
            let locale = self.session.lock().unwrap().locale.clone();
            match locale.as_str() {
                "en" | "uk" => format!("{}/{locale}/{path}", self.base),
                _ => format!("{}/{path}", self.base),
            }
        };
        for _ in 0..6 {
            let mut cookie = format!("golden_key={}; cookie_prefs=1", self.key.lock().unwrap());
            for (k, v) in &self.session.lock().unwrap().cookies {
                cookie.push_str(&format!("; {k}={v}"));
            }
            let mut req = ureq::http::Request::builder()
                .method(method)
                .uri(&url)
                .header("cookie", cookie)
                .header("funpay-client", CLIENT)
                .header("accept", if path.starts_with("api/") { "application/json" } else { "*/*" });
            if ajax {
                req = req.header("x-requested-with", "XMLHttpRequest");
            }
            let sent = match &body {
                Body::None => req.body(()).map_err(bad_request).and_then(|r| self.agent.run(r).map_err(net)),
                Body::Form(f) => req
                    .header("content-type", "application/x-www-form-urlencoded; charset=UTF-8")
                    .body(f.as_str())
                    .map_err(bad_request)
                    .and_then(|r| self.agent.run(r).map_err(net)),
                Body::Bytes(b, ty) => req
                    .header("content-type", ty.as_str())
                    .body(*b)
                    .map_err(bad_request)
                    .and_then(|r| self.agent.run(r).map_err(net)),
            };
            let mut res = sent?;
            self.keep_cookies(res.headers());
            let status = res.status().as_u16();
            if (300..400).contains(&status) {
                let to = header(res.headers(), "location");
                if to.contains("account/login") {
                    return Err(Error::Auth);
                }
                if to.contains("account/blocked") {
                    return Err(Error::Blocked);
                }
                let next = if to.starts_with('/') { format!("{}{to}", self.base) } else { to };
                // The key must never follow a redirect to another host.
                if !next.starts_with(&format!("{}/", self.base)) {
                    // Such a form may lead to a payment site; the browser goes there.
                    if as_page && next.starts_with("https://") {
                        return Ok((String::new(), next));
                    }
                    return Err(Error::Odd(format!("redirect {status}")));
                }
                // Browsers fetch the page a form leads to and don't send the form twice.
                // Only a change of the language in the address asks for it again.
                let place = |u: &str| crate::site::local(&u.replacen(&self.base, BASE, 1));
                if status < 307 && place(&next) != place(&url) {
                    (method, body) = ("GET", Body::None);
                }
                url = next;
                continue;
            }
            if status == 429 {
                return Err(Error::Slow(header(res.headers(), "retry-after").parse().ok()));
            }
            let text = res.body_mut().with_config().limit(24 * 1024 * 1024).read_to_string().map_err(net)?;
            return match status {
                200 => Ok((text, url)),
                401 | 403 => Err(Error::Auth),
                400 => match serde_json::from_str::<Value>(&text).ok().and_then(|v| message(&v)) {
                    Some(m) => Err(Error::Refused(m)),
                    None => Err(Error::Odd("400".into())),
                },
                500..=599 => Err(Error::Net(format!(
                    "{} ({status})",
                    crate::i18n::t("FunPay is having trouble", "FunPay тимчасово не працює")
                ))),
                _ => Err(Error::Odd(status.to_string())),
            };
        }
        Err(Error::Odd("redirects".into()))
    }

    fn keep_cookies(&self, headers: &ureq::http::HeaderMap) {
        let mut s = self.session.lock().unwrap();
        for h in headers.get_all("set-cookie") {
            let Some((name, value)) = h.to_str().ok().and_then(|h| h.split(';').next()).and_then(|kv| kv.split_once('=')) else {
                continue;
            };
            let (name, value) = (name.trim(), value.trim());
            if name == "golden_key" || name == "cookie_prefs" || name == "fav_games" {
                continue;
            }
            s.cookies.retain(|(k, _)| k != name);
            if !value.is_empty() && value != "deleted" {
                s.cookies.push((name.to_owned(), value.to_owned()));
            }
        }
    }

    fn api<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T> {
        self.api_with("GET", path, Body::None)
    }

    fn api_with<T: for<'de> Deserialize<'de>>(&self, method: &str, path: &str, body: Body<'_>) -> Result<T> {
        #[derive(Deserialize)]
        struct Envelope<T> {
            data: Option<T>,
        }
        let (text, _) = self.call(method, path, body, false)?;
        serde_json::from_str::<Envelope<T>>(&text)
            .map_err(|e| Error::Odd(e.to_string()))?
            .data
            .ok_or_else(|| Error::Odd(path.into()))
    }

    /// Starts a session: who we are, plus the token every POST needs.
    pub fn account(&self) -> Result<Me> {
        match self.account_api() {
            Err(Error::Odd(_)) => self.account_page(),
            other => other,
        }
    }

    fn account_api(&self) -> Result<Me> {
        let d: Value = self.api("api/account/get")?;
        if d["banned"].as_bool() == Some(true) {
            return Err(Error::Blocked);
        }
        let id = int(&d["user_id"]);
        let csrf = d["session"]["csrf_token"].as_str().unwrap_or_default();
        if id == 0 || csrf.is_empty() {
            return Err(Error::Odd("account".into()));
        }
        {
            let mut s = self.session.lock().unwrap();
            s.csrf = csrf.to_owned();
            s.locale = d["locale"].as_str().unwrap_or("ru").to_owned();
        }
        let balances = [("RUB", "₽"), ("USD", "$"), ("EUR", "€")]
            .iter()
            .filter_map(|(code, sign)| {
                let v = num(&d["balances"][code]["amount"])?;
                (v != 0.0).then(|| format!("{}\u{a0}{sign}", money(v)))
            })
            .collect();
        let avatar = d["avatar"].as_str().or_else(|| d["avatar_url"].as_str()).unwrap_or_default().to_owned();
        Ok(Me { id, name: d["username"].as_str().unwrap_or_default().to_owned(), avatar, balances })
    }

    /// Switches the account's language on the site: `ru`, `en` or `uk`.
    pub fn set_language(&self, lang: &str) -> Result<()> {
        if self.session.lock().unwrap().locale != lang {
            self.call("GET", &format!("?setlocale={lang}"), Body::None, false)?;
            self.session.lock().unwrap().locale = lang.to_owned();
        }
        Ok(())
    }

    /// Older way in, used if the JSON endpoint changes.
    fn account_page(&self) -> Result<Me> {
        let (text, url) = self.call("GET", "", Body::None, false)?;
        let (me, csrf, locale) = parse_home(&text).ok_or(Error::Auth)?;
        let mut s = self.session.lock().unwrap();
        s.csrf = csrf;
        s.locale = if locale.is_empty() {
            ["en", "uk"].into_iter().find(|l| url.contains(&format!("/{l}/"))).unwrap_or("ru").to_owned()
        } else {
            locale
        };
        Ok(me)
    }

    pub fn runner(&self, objects: &[Value], request: Option<Value>) -> Result<Value> {
        let csrf = self.session.lock().unwrap().csrf.clone();
        let form = format!(
            "objects={}&request={}&csrf_token={}",
            encode(&Value::from(objects).to_string()),
            request.map_or_else(|| "false".to_owned(), |r| encode(&r.to_string())),
            encode(&csrf)
        );
        let (text, _) = self.call("POST", "runner/", Body::Form(form), true)?;
        let v: Value = serde_json::from_str(&text).map_err(|e| Error::Odd(e.to_string()))?;
        if let Some(m) = v["error"].as_i64().filter(|&e| e != 0).and_then(|_| message(&v)) {
            return Err(Error::Refused(m));
        }
        Ok(v)
    }

    /// Sends text (or an uploaded image) and returns the runner's answer,
    /// which already contains the new message for `node`.
    pub fn send(&self, node: &str, tag: &str, last: i64, text: &str, image: Option<i64>) -> Result<Value> {
        let mut data = json!({"node": node, "last_message": last, "content": text});
        if let Some(id) = image {
            data["image_id"] = id.into();
        }
        self.say(&[chat_object(node, tag, last)], &data)
    }

    /// Sends text without opening the chat, so it stays unread on the site.
    pub fn send_unseen(&self, node: &str, text: &str) -> Result<()> {
        self.say(&[], &json!({"node": node, "last_message": -1, "content": text})).map(drop)
    }

    fn say(&self, objects: &[Value], data: &Value) -> Result<Value> {
        let v = self.runner(objects, Some(json!({"action": "chat_message", "data": data})))?;
        let r = &v["response"];
        if !r.is_object() {
            return Err(Error::Odd("send".into()));
        }
        match r["error"].as_str() {
            Some(e) if !e.is_empty() => Err(Error::Refused(e.to_owned())),
            _ => Ok(v),
        }
    }

    pub fn upload_image(&self, to: &str, bytes: &[u8], mime: &str) -> Result<i64> {
        let edge = format!("----FunPayTray{:x}", now_unix());
        let ext = mime.rsplit('/').next().unwrap_or("png");
        let mut b = format!(
            "--{edge}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"image.{ext}\"\r\nContent-Type: {mime}\r\n\r\n"
        )
        .into_bytes();
        b.extend_from_slice(bytes);
        b.extend_from_slice(
            format!("\r\n--{edge}\r\nContent-Disposition: form-data; name=\"file_id\"\r\n\r\n0\r\n--{edge}--\r\n").as_bytes(),
        );
        let ty = format!("multipart/form-data; boundary={edge}");
        let (text, _) = self.call("POST", to, Body::Bytes(&b, ty), true)?;
        // The profile picture is changed at once, and nothing refers to it by number.
        if to == "file/avatar" {
            return Ok(1);
        }
        let v: Value = serde_json::from_str(&text).map_err(|e| Error::Odd(e.to_string()))?;
        Some(int(&v["fileId"])).filter(|&i| i != 0).ok_or_else(|| Error::Odd("image".into()))
    }

    pub fn older(&self, node: &str, before: i64) -> Result<Vec<Msg>> {
        let path = format!("chat/history?node={}&last_message={before}", encode(node));
        let (text, _) = self.call("GET", &path, Body::None, true)?;
        let v: Value = serde_json::from_str(&text).map_err(|e| Error::Odd(e.to_string()))?;
        Ok(parse_messages(&v["chat"]["messages"]))
    }

    pub fn orders(&self, side: Side, next: Option<&str>) -> Result<(Vec<Order>, Option<String>)> {
        let path = match side {
            Side::Sales => "orders/trade",
            Side::Purchases => "orders/",
        };
        let (text, _) = match next {
            None => self.call("GET", path, Body::None, false)?,
            Some(n) => self.call("POST", path, Body::Form(format!("continue={}", encode(n))), true)?,
        };
        if next.is_none() && !text.contains("user-link-name") {
            return Err(Error::Auth);
        }
        Ok(parse_orders(&text, funpay_today()))
    }

    /// Whether the buyer left a review on any of these orders (at most 100).
    pub fn any_reviewed(&self, orders: &[String]) -> Result<bool> {
        let ask = json!({"order_uids": orders, "include": ["review"]}).to_string();
        match self.api_with::<Value>("POST", "api/orders/get", Body::Bytes(ask.as_bytes(), "application/json".into())) {
            Ok(v) if v.is_object() => Ok(any_review(&v)),
            Err(e @ (Error::Slow(_) | Error::Net(_))) => Err(e),
            // Should that change one day, the order's page shows the same.
            _ => {
                for id in orders.iter().take(3) {
                    if page_has_review(&self.call("GET", &format!("orders/{id}/"), Body::None, false)?.0) {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }

    pub fn finances(&self, kind: MoneyKind, user: i64, next: Option<&str>) -> Result<Finances> {
        let filter = match kind {
            MoneyKind::All => "",
            MoneyKind::TopUps => "payment",
            MoneyKind::Withdrawals => "withdraw",
            MoneyKind::Orders => "order",
            MoneyKind::Other => "other",
        };
        let (text, _) = match next {
            None => {
                let path = if filter.is_empty() { "account/balance".into() } else { format!("account/balance?filter={filter}") };
                self.call("GET", &path, Body::None, false)?
            }
            Some(n) => {
                let form = format!("user_id={user}&continue={}&filter={filter}", encode(n));
                self.call("POST", "users/transactions", Body::Form(form), true)?
            }
        };
        if next.is_none() && !text.contains("user-link-name") {
            return Err(Error::Auth);
        }
        Ok(parse_finances(&unwrapped(text)))
    }

    /// Reviews of this account, newest first; `stars` 0 means all. The first
    /// page is the profile itself, which also has the rating.
    pub fn reviews(&self, user: i64, stars: u8, next: Option<&str>) -> Result<Reviews> {
        let mut rating = None;
        if stars == 0 && next.is_none() {
            let (text, _) = self.call("GET", &format!("users/{user}/"), Body::None, false)?;
            if !text.contains("user-link-name") {
                return Err(Error::Auth);
            }
            let page = parse_reviews(&text);
            if !page.items.is_empty() || page.rating.as_ref().is_none_or(|r| r.count == 0) {
                return Ok(page);
            }
            rating = page.rating;
        }
        let filter = if stars == 0 { String::new() } else { stars.to_string() };
        let form = format!("user_id={user}&continue={}&filter={filter}", encode(next.unwrap_or_default()));
        let (text, _) = self.call("POST", "users/reviews", Body::Form(form), true)?;
        Ok(Reviews { rating, ..parse_reviews(&unwrapped(text)) })
    }

    /// Any page of the site: its HTML and where it finally was.
    pub fn page(&self, path: &str) -> Result<(String, String)> {
        // These answer the site's own script with JSON.
        let script = ["users/transaction?", "deal/payout?"].iter().any(|p| path.starts_with(p));
        let (text, url) = match self.call("GET", path, Body::None, script) {
            Err(Error::Odd(e)) if e == "404" => {
                return Err(Error::Refused(crate::i18n::t("FunPay has no such page", "На FunPay немає такої сторінки").into()));
            }
            other => other?,
        };
        // Pages for guests offer to sign in, so the session is over.
        if text.contains("menu-item-login") {
            return Err(Error::Auth);
        }
        let at = crate::site::local(&url.replacen(&self.base, BASE, 1)).unwrap_or_else(|| path.to_owned());
        Ok((unwrapped(text), at))
    }

    /// Sends a form the way the site's own script does.
    pub fn post(&self, action: &str, fields: &[(String, String)]) -> Result<String> {
        Ok(self.call("POST", action, Body::Form(self.encoded(fields)), true)?.0)
    }

    /// Sends a form the way a browser does without a script. Also returns where
    /// that led: a path on FunPay or a full address elsewhere.
    pub fn post_page(&self, action: &str, fields: &[(String, String)]) -> Result<(String, String)> {
        let (text, url) = self.call("POST", action, Body::Form(self.encoded(fields)), false)?;
        let url = url.replacen(&self.base, BASE, 1);
        Ok((text, crate::site::local(&url).unwrap_or(url)))
    }

    fn encoded(&self, fields: &[(String, String)]) -> String {
        let csrf = self.session.lock().unwrap().csrf.clone();
        let mut form = String::new();
        for (name, value) in fields {
            let value = if name == "csrf_token" { &csrf } else { value };
            form.push_str(&format!("{}{}={}", if form.is_empty() { "" } else { "&" }, encode(name), encode(value)));
        }
        form
    }

    /// Sections where this account has regular offers.
    pub fn my_sections(&self, user: i64) -> Result<Vec<(i64, String)>> {
        let (text, _) = self.call("GET", &format!("users/{user}/"), Body::None, false)?;
        Ok(parse_sections(&text))
    }

    /// Maps section ids to `(game id, game, section)`; only `wanted` ones are kept.
    pub fn games_of(&self, wanted: &[i64]) -> Result<HashMap<i64, (i64, String, String)>> {
        #[derive(Deserialize)]
        struct Catalog {
            games: Vec<Game>,
        }
        #[derive(Deserialize)]
        struct Game {
            game_id: i64,
            name: String,
            #[serde(default)]
            sections: Vec<Section>,
        }
        #[derive(Deserialize)]
        struct Section {
            type_id: String,
            local_id: i64,
            name: String,
        }
        let c: Catalog = self.api("api/catalog/get")?;
        let mut out = HashMap::new();
        for g in c.games {
            for s in g.sections {
                if s.type_id == "lot" && wanted.contains(&s.local_id) {
                    out.insert(s.local_id, (g.game_id, g.name.clone(), s.name));
                }
            }
        }
        Ok(out)
    }

    /// Raises all given sections of a game. `Ok` holds seconds until the next raise if known.
    pub fn raise(&self, game: i64, nodes: &[i64]) -> Result<RaiseOutcome> {
        let first = nodes.first().copied().unwrap_or_default();
        let mut form = format!("game_id={game}&node_id={first}");
        for n in nodes {
            form.push_str(&format!("&node_ids%5B%5D={n}"));
        }
        let (text, _) = self.call("POST", "lots/raise", Body::Form(form), true)?;
        let v: Value = serde_json::from_str(&text).map_err(|e| Error::Odd(e.to_string()))?;
        Ok(parse_raise(&v))
    }
}

/// Further pages of a list may arrive wrapped in JSON.
fn unwrapped(text: String) -> String {
    match serde_json::from_str::<Value>(&text) {
        Ok(v) if v["html"].is_string() => v["html"].as_str().unwrap_or_default().to_owned(),
        _ => text,
    }
}

fn net(e: ureq::Error) -> Error {
    use crate::i18n::t;
    match e {
        ureq::Error::Timeout(_) => Error::Net(t("FunPay takes too long to answer", "FunPay задовго не відповідає").into()),
        ureq::Error::HostNotFound => Error::Net(t("check your internet", "перевірте інтернет").into()),
        ureq::Error::Io(_) => Error::Net(t("the connection dropped", "з'єднання обірвалося").into()),
        other => Error::Net(other.to_string()),
    }
}

fn bad_request(e: ureq::http::Error) -> Error {
    // Happens when the pasted key contains characters a header cannot carry.
    if e.is::<ureq::http::header::InvalidHeaderValue>() { Error::Auth } else { Error::Odd(e.to_string()) }
}

fn header(h: &ureq::http::HeaderMap, name: &str) -> String {
    h.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned()
}

pub fn chat_object(node: &str, tag: &str, last: i64) -> Value {
    json!({"type": "chat_node", "id": node, "tag": tag, "data": {"node": node, "last_message": last, "content": ""}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// Answers one request after the other with these redirects or texts.
    fn server(answers: Vec<&'static str>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", socket.local_addr().unwrap());
        let run = move || {
            let mut asked = vec![];
            for a in answers {
                let (mut s, _) = socket.accept().unwrap();
                let mut buf = [0; 4096];
                let n = s.read(&mut buf).unwrap();
                asked.push(String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or_default().to_owned());
                let head = if a.starts_with('/') || a.starts_with("https:") {
                    format!("302 Found\r\nLocation: {a}")
                } else {
                    "200 OK".into()
                };
                write!(s, "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{a}", a.len()).unwrap();
            }
            asked
        };
        (base, std::thread::spawn(run))
    }

    #[test]
    fn a_form_sent_as_a_page() {
        let mut c = Client::new();
        let fields = [("offer_id".to_owned(), "5".to_owned())];
        let (base, asked) = server(vec!["/uk/orders/new", "/uk/orders/ABCD1234/", "done"]);
        c.base = base;
        assert_eq!(c.post_page("orders/new", &fields).unwrap(), ("done".to_owned(), "orders/ABCD1234/".to_owned()));
        // The language is worth a second try, a new page is only opened.
        let lines = asked.join().unwrap();
        assert_eq!(lines, ["POST /orders/new HTTP/1.1", "POST /uk/orders/new HTTP/1.1", "GET /uk/orders/ABCD1234/ HTTP/1.1"]);

        let (base, asked) = server(vec!["https://pay.example/x"]);
        c.base = base;
        assert_eq!(c.post_page("orders/new", &fields).unwrap(), (String::new(), "https://pay.example/x".to_owned()));
        assert_eq!(asked.join().unwrap().len(), 1);
    }
}
