//! FunPay's own pages in a form the window can draw: text, tables and forms
//! instead of HTML. `page.rs` makes them, `ui/site.rs` shows them.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Page {
    /// Where it is, without host and language: `lots/offer?id=5`.
    pub path: String,
    pub title: String,
    pub blocks: Vec<Block>,
    /// Asks for the next part of the page's table; sent as it is.
    pub more: Option<Form>,
    /// The textual id of a chat on the page, `users-1-2`.
    pub chat: String,
    /// Who or what that chat is with, if the page says so.
    pub chat_name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Block {
    /// 1 is the largest.
    Heading(u8, String),
    Text(Vec<Span>),
    /// Tabs, menus and other rows of links.
    Links(Vec<Link>),
    /// A name with its value, like `Registration date`.
    Param(String, Vec<Span>),
    Table(Table),
    Form(Form),
    /// Address of the picture and where a click leads.
    Image(String, String),
    /// A review's stars, 1 to 5.
    Stars(u8),
    /// Something to notice: `true` if it is bad news.
    Note(bool, Vec<Span>),
    /// Blocks that belong together, such as one game or one review.
    Group(Vec<Block>),
    Line,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub muted: bool,
    /// A path on FunPay or a full address elsewhere; empty if it is no link.
    pub link: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub text: String,
    pub to: String,
    /// The one that is open now.
    pub on: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Table {
    pub head: Vec<String>,
    pub rows: Vec<Row>,
    /// Rows left out because there were too many.
    pub cut: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub to: String,
    pub cells: Vec<Cell>,
    /// Dimmed, such as an offer that is switched off.
    pub off: bool,
    /// Values the page's filters look at, `(name, value)`.
    pub tags: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub text: String,
    /// A second, smaller line.
    pub note: String,
    pub picture: String,
    /// Numbers and prices line up on the right.
    pub right: bool,
    pub bold: bool,
    /// Stands for a person who is online.
    pub online: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Form {
    /// Path on FunPay the fields are sent to.
    pub action: String,
    /// Sent as part of the address instead of the body.
    pub get: bool,
    /// Shown over the form if it has a title.
    pub title: String,
    pub fields: Vec<Field>,
    pub buttons: Vec<Button>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub help: String,
    pub hint: String,
    /// For `Check`: what is sent if it is on; see `on`.
    pub value: String,
    pub on: bool,
    pub kind: FieldKind,
    /// Only shown and sent while another field has one of these values.
    pub needs: Option<(String, Vec<String>)>,
    /// Shown, but not to be changed.
    pub locked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum FieldKind {
    #[default]
    Line,
    Hidden,
    Long,
    Secret,
    Check,
    /// `(value, label)`
    Choice(Vec<(String, String)>),
    /// A picture to upload; the path is where to.
    Picture(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Button {
    pub text: String,
    /// Sent along if this button was pressed.
    pub name: String,
    pub value: String,
    pub main: bool,
    /// What to ask before going on; empty if nothing.
    pub sure: String,
}

/// What came of sending a form.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Posted {
    /// Why it was refused.
    pub error: String,
    /// `(field name, what is wrong with it)`
    pub errors: Vec<(String, String)>,
    /// Good news to show.
    pub message: String,
    /// Where FunPay leads next: a path, or a full address elsewhere.
    pub to: String,
    /// New content, such as further rows or a dialog.
    pub page: Option<Page>,
    /// A payment form for another site: `action` is a full https address.
    pub pay: Option<Form>,
    /// FunPay's number for an uploaded picture.
    pub file: i64,
    /// Only checked so far: the same fields must be sent once more, as a page
    /// and not by a script. That is how FunPay's own buy form works.
    pub again: bool,
}

/// The path of a FunPay address without host and language, or `None` if it
/// leads elsewhere. Links inside a page are always turned into this.
pub fn local(url: &str) -> Option<String> {
    let rest = match url.trim() {
        u if u.starts_with("//") => return local(&format!("https:{u}")),
        u if u.starts_with('/') => u,
        u => match ["https://funpay.com", "http://funpay.com"].iter().find_map(|b| u.strip_prefix(b)) {
            Some(r) if r.is_empty() || r.starts_with(['/', '?', '#']) => r,
            Some(_) => return None,
            None if u.contains(':') => return None,
            None => u,
        },
    };
    let rest = rest.split('#').next().unwrap_or_default().trim_start_matches('/');
    let rest = ["uk/", "en/"].iter().find_map(|l| rest.strip_prefix(l)).unwrap_or(rest);
    let rest = if rest == "uk" || rest == "en" { "" } else { rest };
    Some(rest.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        let p = |u: &str| local(u);
        assert_eq!(p("https://funpay.com/uk/lots/offer?id=5").as_deref(), Some("lots/offer?id=5"));
        assert_eq!(p("https://funpay.com/orders/ABCD1234/#x").as_deref(), Some("orders/ABCD1234/"));
        assert_eq!(p("/en/").as_deref(), Some(""));
        assert_eq!(p("account/balance").as_deref(), Some("account/balance"));
        assert_eq!(p("https://support.funpay.com/tickets/new"), None);
        assert_eq!(p("https://funpay.com.evil.io/"), None);
        assert_eq!(p("//evil.io/x"), None);
        assert_eq!(p("javascript:void(0)"), None);
    }
}
