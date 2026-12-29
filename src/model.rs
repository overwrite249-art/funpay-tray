//! Data shared by the tray service and the window, and the messages between them.
use crate::config::Config;
use crate::{offers, order, site, withdraw};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Conn {
    /// No golden_key saved yet.
    #[default]
    SignedOut,
    Connecting,
    Online,
    /// Temporary trouble; the service keeps retrying by itself.
    Retrying(String),
    /// FunPay rejected the key.
    BadKey,
    Blocked,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Me {
    pub id: i64,
    pub name: String,
    pub avatar: String,
    /// Ready-to-show amounts, e.g. `1 250.50 ₽`.
    pub balances: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Chat {
    pub id: i64,
    /// FunPay's textual id, `users-1-2`.
    pub node: String,
    pub name: String,
    pub avatar: String,
    pub last: String,
    pub time: String,
    /// Id of the newest message in the chat.
    pub last_id: i64,
    pub unread: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Delivery {
    #[default]
    Sent,
    Sending,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Msg {
    pub id: i64,
    /// `0` is FunPay itself.
    pub author: i64,
    pub author_name: String,
    /// Support, moderation, auto-reply and so on.
    pub badge: String,
    pub text: String,
    pub image: Option<String>,
    pub image_thumb: Option<String>,
    pub time: String,
    pub day: String,
    #[serde(default)]
    pub delivery: Delivery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Sales,
    Purchases,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderState {
    #[default]
    Closed,
    Paid,
    Refunded,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Order {
    pub id: String,
    pub title: String,
    pub section: String,
    pub who: String,
    pub who_id: i64,
    pub price: f64,
    pub currency: String,
    pub state: OrderState,
    pub date_text: String,
    /// Days since 1970-01-01 in FunPay time (UTC+3), if the date was understood.
    pub day: Option<i64>,
    pub minute: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoneyKind {
    #[default]
    All,
    TopUps,
    Withdrawals,
    Orders,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoneyState {
    #[default]
    Done,
    Waiting,
    Cancelled,
}

/// One line of the finances page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Money {
    pub id: String,
    pub title: String,
    /// Wallet or card hint for top-ups and withdrawals.
    pub note: String,
    /// Negative when money left the balance.
    pub amount: f64,
    pub currency: String,
    pub state: MoneyState,
    /// FunPay's own word for the state.
    pub state_text: String,
    pub date_text: String,
}

/// `(currency, total, can be withdrawn)`
pub type Balances = Vec<(String, f64, Option<f64>)>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RaiseGroup {
    pub game_id: i64,
    pub game: String,
    /// `(section id, section name)`
    pub nodes: Vec<(i64, String)>,
    /// Unix time of the next attempt.
    pub next_at: Option<i64>,
    pub last: String,
    pub ok: bool,
}

/// What a buyer has ordered from this account, as far as loaded orders tell.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Buyer {
    pub orders: u32,
    /// Ready-to-show sums, biggest currency first.
    pub spent: String,
}

/// What a buyer wrote about this account.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Review {
    /// 1 to 5, or 0 if FunPay didn't say.
    pub stars: u8,
    pub text: String,
    /// What this account answered.
    pub reply: String,
    /// Empty where FunPay keeps the buyer or the order to itself.
    pub who: String,
    pub who_id: i64,
    pub avatar: String,
    pub order: String,
    pub date_text: String,
    /// Game and price, `Dota 2, 100 ₽`.
    pub detail: String,
}

/// The account's rating as shown on its profile.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rating {
    pub average: String,
    pub count: usize,
    /// Percent of reviews with five stars, four stars and so on.
    pub shares: [u8; 5],
}

/// The other person's id in a private chat id like `users-7-42`.
pub fn peer_of(node: &str, me: i64) -> Option<i64> {
    let (a, b) = node.strip_prefix("users-")?.split_once('-')?;
    let (a, b) = (a.parse().ok()?, b.parse().ok()?);
    Some(if a == me { b } else { a })
}

/// Sums per currency without refunds, biggest first.
pub fn totals<'a>(orders: impl Iterator<Item = &'a Order>) -> Vec<(String, f64)> {
    let mut by: std::collections::BTreeMap<&str, f64> = std::collections::BTreeMap::new();
    for o in orders.filter(|o| o.state != OrderState::Refunded) {
        *by.entry(o.currency.as_str()).or_default() += o.price;
    }
    let mut v: Vec<_> = by.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ToUi {
    Conn(Conn),
    Me(Me),
    Cfg(Box<Config>),
    Chats(Vec<Chat>),
    History {
        chat: i64,
        msgs: Vec<Msg>,
        reset: bool,
        more: bool,
    },
    HistoryFailed {
        chat: i64,
        why: String,
    },
    Viewing {
        chat: i64,
        text: String,
        link: String,
    },
    SendResult {
        chat: i64,
        tmp: i64,
        error: Option<String>,
    },
    Orders {
        side: Side,
        items: Vec<Order>,
        append: bool,
        more: bool,
        error: Option<String>,
    },
    Finances {
        kind: MoneyKind,
        balances: Option<Balances>,
        items: Vec<Money>,
        append: bool,
        more: bool,
        error: Option<String>,
    },
    Reviews {
        /// Only reviews with this many stars; 0 means all.
        stars: u8,
        rating: Option<Rating>,
        items: Vec<Review>,
        append: bool,
        more: bool,
        error: Option<String>,
    },
    /// Orders that got a review since the list of reviews was last loaded.
    NewReviews(Vec<String>),
    /// Answers to `GetPage`, `Post` and `Upload`, by their ticket.
    Page {
        ticket: u32,
        answer: Result<site::Page, String>,
    },
    Posted {
        ticket: u32,
        answer: Result<site::Posted, String>,
    },
    Order {
        id: String,
        answer: Result<order::OrderPage, String>,
    },
    /// What can be withdrawn and how; `None` if nothing.
    Desk(Result<Option<withdraw::Desk>, String>),
    Cash {
        ticket: u32,
        answer: Result<withdraw::Answer, String>,
    },
    Sections(Result<Vec<offers::Section>, String>),
    Listing {
        path: String,
        answer: Result<offers::Listing, String>,
    },
    Raise {
        groups: Vec<RaiseGroup>,
        busy: bool,
        error: Option<String>,
    },
    Buyers(Vec<(i64, Buyer)>),
    Update(Update),
    Mute(Option<i64>),
    /// Bring the window to the front and optionally jump to a chat.
    Show(Option<i64>),
    Quit,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum FromUi {
    Ready,
    Focus(bool),
    Open(Option<i64>),
    Older {
        chat: i64,
        before: i64,
    },
    Send {
        chat: i64,
        text: String,
        tmp: i64,
    },
    SendImage {
        chat: i64,
        path: String,
        tmp: i64,
    },
    Orders {
        side: Side,
        more: bool,
    },
    Finances {
        kind: MoneyKind,
        more: bool,
    },
    Reviews {
        stars: u8,
        more: bool,
    },
    GetPage {
        ticket: u32,
        path: String,
    },
    /// Sends a form. A field named `csrf_token` gets the session's own token.
    Post {
        ticket: u32,
        action: String,
        fields: Vec<(String, String)>,
    },
    /// Uploads a picture from this PC to `to`, such as `file/addOfferImage`.
    Upload {
        ticket: u32,
        to: String,
        file: String,
    },
    Order(String),
    /// Opens a conversation by its textual id, even one that is not in the
    /// list yet: a seller found in the catalog, or a public chat.
    Talk {
        node: String,
        name: String,
    },
    Desk,
    /// A step of a withdrawal: the calculation, the preview or the real thing.
    Cash {
        ticket: u32,
        action: String,
        fields: Vec<(String, String)>,
    },
    Sections,
    /// The offers of a section, `lots/210`.
    Listing(String),
    RefreshLots,
    RaiseNow,
    SetCfg(Box<Config>),
    Login(String),
    Logout,
    Mute(Option<i64>),
    TestAlert,
    PlaySound,
    CheckUpdate,
    InstallUpdate,
}

/// Where the app is with updating itself. The text is a version or a reason.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Update {
    #[default]
    Idle,
    Checking,
    Latest,
    Loading(String),
    Ready(String),
    Failed(String),
}

/// Puts names and numbers into a message template.
pub fn fill(text: &str, words: &[(&str, &str)]) -> String {
    words.iter().fold(text.to_owned(), |s, (k, v)| s.replace(k, v))
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// FunPay marks some messages with invisible leading or trailing characters.
pub fn clean_text(s: &str) -> String {
    let invisible = |c: char| matches!(c, '\u{2060}'..='\u{2064}' | '\u{200b}'..='\u{200f}' | '\u{feff}' | '\u{ad}');
    s.trim_matches(|c: char| c.is_whitespace() || invisible(c)).to_owned()
}

/// `1234567.5` becomes `1 234 567.50`; whole amounts lose the decimals.
pub fn money(v: f64) -> String {
    let cents = (v.abs() * 100.0).round() as u64;
    let int = (cents / 100).to_string();
    let mut out = String::new();
    if v < 0.0 {
        out.push('-');
    }
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    if !cents.is_multiple_of(100) {
        out.push_str(&format!(".{:02}", cents % 100));
    }
    out
}

/// Days since the Unix epoch for a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Today in FunPay's own time zone (UTC+3), which order lists use.
pub fn funpay_today() -> i64 {
    (now_unix() + 3 * 3600).div_euclid(86_400)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2026, 12, 25), 20_812);
        for z in [-1, 0, 59, 60, 11_016, 20_812, 30_000] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
    }

    #[test]
    fn totals_skip_refunds_and_split_currencies() {
        let o = |price, currency: &str, state| Order { price, currency: currency.into(), state, ..Order::default() };
        let list = [
            o(10.0, "$", OrderState::Closed),
            o(500.0, "₽", OrderState::Paid),
            o(900.0, "₽", OrderState::Refunded),
            o(5.0, "$", OrderState::Paid),
        ];
        assert_eq!(totals(list.iter()), [("₽".to_owned(), 500.0), ("$".to_owned(), 15.0)]);
    }

    #[test]
    fn peers() {
        assert_eq!(peer_of("users-7-42", 7), Some(42));
        assert_eq!(peer_of("users-7-42", 42), Some(7));
        assert_eq!(peer_of("flood", 7), None);
    }

    #[test]
    fn money_and_cleaning() {
        assert_eq!(money(1_234_567.5), "1\u{a0}234\u{a0}567.50");
        assert_eq!(money(100.0), "100");
        assert_eq!(money(-0.999), "-1");
        assert_eq!(clean_text("\u{2061}hi \u{2064}"), "hi");
    }
}
