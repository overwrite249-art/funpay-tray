//! A tiny, zero-copy HTML reader.
//!
//! FunPay's feed carries small HTML fragments. A full HTML5 engine would be the
//! slowest and largest part of the app, so this keeps a flat pre-order node list
//! that borrows from the input: a node's descendants are simply `n + 1 .. end`.

#[derive(Debug)]
enum Kind<'a> {
    Elem { tag: &'a str, attrs: &'a str },
    Text(&'a str),
}

#[derive(Debug)]
struct Node<'a> {
    kind: Kind<'a>,
    /// Index one past the last descendant.
    end: u32,
}

pub struct Doc<'a> {
    nodes: Vec<Node<'a>>,
}

#[derive(Clone, Copy)]
pub struct El<'d, 'a> {
    doc: &'d Doc<'a>,
    idx: usize,
}

pub enum Part<'d, 'a> {
    El(El<'d, 'a>),
    /// Still with entities.
    Text(&'a str),
}

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];

/// Byte offset of the `>` closing a tag, skipping over quoted attribute values.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = 0u8;
    for (i, b) in s.bytes().enumerate() {
        match (quote, b) {
            (0, b'"' | b'\'') => quote = b,
            (0, b'>') => return Some(i),
            (q, b) if q == b => quote = 0,
            _ => {}
        }
    }
    None
}

impl<'a> Doc<'a> {
    pub fn parse(src: &'a str) -> Self {
        let mut nodes: Vec<Node<'a>> = Vec::with_capacity(src.len() / 24 + 8);
        let mut open: Vec<usize> = Vec::with_capacity(32);
        let mut pos = 0;
        while pos < src.len() {
            let rest = &src[pos..];
            let Some(lt) = rest.find('<') else {
                push_text(&mut nodes, rest);
                break;
            };
            if lt > 0 {
                push_text(&mut nodes, &rest[..lt]);
                pos += lt;
                continue;
            }
            if let Some(body) = rest.strip_prefix("<!--") {
                pos += 4 + body.find("-->").map_or(body.len(), |e| e + 3);
                continue;
            }
            let next = rest.as_bytes().get(1).copied().unwrap_or(0);
            if next == b'!' || next == b'?' {
                pos += rest.find('>').map_or(rest.len(), |e| e + 1);
                continue;
            }
            if next == b'/' {
                // `</div` without its `>` ends where the next tag starts.
                let e = rest[2..].find(['>', '<']).map_or(rest.len(), |e| e + 2);
                let name = rest[2..e].trim();
                if let Some(at) =
                    open.iter().rposition(|&n| matches!(nodes[n].kind, Kind::Elem { tag, .. } if tag.eq_ignore_ascii_case(name)))
                {
                    let end = nodes.len() as u32;
                    for n in open.drain(at..) {
                        nodes[n].end = end;
                    }
                }
                pos += if rest[e..].starts_with('>') { e + 1 } else { e };
                continue;
            }
            if !next.is_ascii_alphabetic() {
                push_text(&mut nodes, &rest[..1]);
                pos += 1;
                continue;
            }
            let Some(e) = tag_end(rest) else { break };
            let inner = &rest[1..e];
            let name_len = inner.find(|c: char| c.is_ascii_whitespace() || c == '/').unwrap_or(inner.len());
            let (tag, attrs) = inner.split_at(name_len);
            let self_closing = attrs.ends_with('/');
            nodes.push(Node { kind: Kind::Elem { tag, attrs }, end: nodes.len() as u32 + 1 });
            pos += e + 1;
            if self_closing || VOID.iter().any(|v| v.eq_ignore_ascii_case(tag)) {
                continue;
            }
            if tag.eq_ignore_ascii_case("script") || tag.eq_ignore_ascii_case("style") {
                let close = if tag.len() == 6 { "</script" } else { "</style" };
                let body = &src[pos..];
                let stop = find_ci(body, close).unwrap_or(body.len());
                pos += stop;
                pos += src[pos..].find('>').map_or(src.len() - pos, |e| e + 1);
                continue;
            }
            open.push(nodes.len() - 1);
        }
        let end = nodes.len() as u32;
        for n in open {
            nodes[n].end = end;
        }
        Doc { nodes }
    }

    /// Drops all markup and keeps the text.
    pub fn plain(src: &str) -> String {
        let doc = Doc::parse(src);
        let mut out = String::new();
        for n in &doc.nodes {
            if let Kind::Text(t) = n.kind {
                decode_into(t, &mut out);
            }
        }
        out
    }

    fn range(&self, from: usize, to: usize) -> impl Iterator<Item = El<'_, 'a>> {
        (from..to).filter(|&i| matches!(self.nodes[i].kind, Kind::Elem { .. })).map(move |idx| El { doc: self, idx })
    }

    fn parts(&self, from: usize, to: usize) -> impl Iterator<Item = Part<'_, 'a>> {
        let mut at = from;
        std::iter::from_fn(move || {
            let idx = at;
            let n = self.nodes[..to].get(idx)?;
            at = n.end as usize;
            Some(match n.kind {
                Kind::Text(t) => Part::Text(t),
                Kind::Elem { .. } => Part::El(El { doc: self, idx }),
            })
        })
    }

    /// The outermost elements and texts.
    pub fn children(&self) -> impl Iterator<Item = Part<'_, 'a>> {
        self.parts(0, self.nodes.len())
    }

    /// Everything that comes after `e` in the source.
    pub fn after(&self, e: &El<'_, 'a>) -> impl Iterator<Item = El<'_, 'a>> {
        self.range(self.nodes[e.idx].end as usize, self.nodes.len())
    }

    pub fn elements(&self) -> impl Iterator<Item = El<'_, 'a>> {
        self.range(0, self.nodes.len())
    }

    pub fn find_all<'d>(&'d self, tag: &'d str, class: &'d str) -> impl Iterator<Item = El<'d, 'a>> {
        self.elements().filter(move |e| e.is(tag, class))
    }

    pub fn find<'d>(&'d self, tag: &'d str, class: &'d str) -> Option<El<'d, 'a>> {
        self.find_all(tag, class).next()
    }
}

fn push_text<'a>(nodes: &mut Vec<Node<'a>>, t: &'a str) {
    let end = nodes.len() as u32 + 1;
    nodes.push(Node { kind: Kind::Text(t), end });
}

fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    hay.as_bytes().windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

impl<'d, 'a> El<'d, 'a> {
    fn parts(&self) -> (&'a str, &'a str) {
        match self.doc.nodes[self.idx].kind {
            Kind::Elem { tag, attrs } => (tag, attrs),
            Kind::Text(_) => ("", ""),
        }
    }

    /// `tag` may be empty to match any tag; `class` may be empty to match any class.
    pub fn is(&self, tag: &str, class: &str) -> bool {
        (tag.is_empty() || self.parts().0.eq_ignore_ascii_case(tag)) && (class.is_empty() || self.has_class(class))
    }

    pub fn attr_raw(&self, name: &str) -> Option<&'a str> {
        self.attrs().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, val)| val)
    }

    /// Names and raw values in the order they are written.
    pub fn attrs(&self) -> impl Iterator<Item = (&'a str, &'a str)> + use<'a> {
        let mut s = self.parts().1.trim_start();
        std::iter::from_fn(move || {
            if s.is_empty() || s == "/" {
                return None;
            }
            let n = s.find(|c: char| c == '=' || c.is_ascii_whitespace()).unwrap_or(s.len());
            let key = &s[..n];
            let after = s[n..].trim_start();
            let (val, rest) = if let Some(v) = after.strip_prefix('=') {
                let v = v.trim_start();
                match v.as_bytes().first() {
                    Some(&q @ (b'"' | b'\'')) => {
                        let e = v[1..].find(q as char).map_or(v.len(), |e| e + 1);
                        (&v[1..e], v.get(e + 1..).unwrap_or(""))
                    }
                    _ => {
                        let e = v.find(|c: char| c.is_ascii_whitespace()).unwrap_or(v.len());
                        (&v[..e], &v[e..])
                    }
                }
            } else {
                ("", after)
            };
            s = if key.is_empty() && rest.len() == s.len() { "" } else { rest.trim_start() };
            Some((key, val))
        })
    }

    pub fn tag(&self) -> &'a str {
        self.parts().0
    }

    /// What is directly inside, texts included.
    pub fn children(self) -> impl Iterator<Item = Part<'d, 'a>> {
        self.doc.parts(self.idx + 1, self.doc.nodes[self.idx].end as usize)
    }

    pub fn attr(&self, name: &str) -> Option<String> {
        self.attr_raw(name).map(decode)
    }

    pub fn has_class(&self, class: &str) -> bool {
        self.attr_raw("class").is_some_and(|c| c.split_ascii_whitespace().any(|x| x == class))
    }

    pub fn find_all<'q>(self, tag: &'q str, class: &'q str) -> impl Iterator<Item = El<'d, 'a>> + 'q
    where
        'd: 'q,
        'a: 'q,
    {
        let end = self.doc.nodes[self.idx].end as usize;
        self.doc.range(self.idx + 1, end).filter(move |e| e.is(tag, class))
    }

    pub fn find(self, tag: &str, class: &str) -> Option<El<'d, 'a>> {
        self.find_all(tag, class).next()
    }

    /// Text content with entities decoded and `<br>` as a line break.
    pub fn text(&self) -> String {
        let end = self.doc.nodes[self.idx].end as usize;
        let mut out = String::new();
        for n in &self.doc.nodes[self.idx + 1..end] {
            match n.kind {
                Kind::Text(t) => decode_into(t, &mut out),
                Kind::Elem { tag, .. } if tag.eq_ignore_ascii_case("br") => out.push('\n'),
                Kind::Elem { .. } => {}
            }
        }
        out
    }

    pub fn text_trim(&self) -> String {
        self.text().trim().to_owned()
    }
}

pub fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    decode_into(s, &mut out);
    out
}

fn decode_into(mut s: &str, out: &mut String) {
    while let Some(i) = s.find('&') {
        out.push_str(&s[..i]);
        s = &s[i..];
        let semi = s.bytes().take(12).position(|b| b == b';');
        let ch = semi.and_then(|e| match &s[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "laquo" => Some('«'),
            "raquo" => Some('»'),
            "ndash" => Some('–'),
            "mdash" => Some('—'),
            "minus" => Some('−'),
            "hellip" => Some('…'),
            ent => {
                let num = ent.strip_prefix('#')?;
                let code = match num.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok()?,
                    None => num.parse().ok()?,
                };
                char::from_u32(code)
            }
        });
        match (ch, semi) {
            (Some(c), Some(e)) => {
                out.push(c);
                s = &s[e + 1..];
            }
            _ => {
                out.push('&');
                s = &s[1..];
            }
        }
    }
    out.push_str(s);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_find_and_text() {
        let d = Doc::parse(r#"<div class="a b"><p>Hi &amp; <b>bye</b><br>x</p><img src='q.png'></div><div class="c">z</div>"#);
        let a = d.find("div", "b").unwrap();
        assert_eq!(a.text(), "Hi & bye\nx");
        assert_eq!(a.find("img", "").unwrap().attr("src").unwrap(), "q.png");
        assert!(a.find("div", "c").is_none());
        assert_eq!(d.find("", "c").unwrap().text(), "z");
    }

    #[test]
    fn attributes_with_json_and_gt() {
        let d = Doc::parse(r#"<body data-app-data="{&quot;a&quot;:&quot;1>0&quot;}" data-x=5 hidden><i></i></body>"#);
        let b = d.find("body", "").unwrap();
        assert_eq!(b.attr("data-app-data").unwrap(), r#"{"a":"1>0"}"#);
        assert_eq!(b.attr("data-x").unwrap(), "5");
        assert_eq!(b.attr("hidden").unwrap(), "");
        assert!(b.attr("nope").is_none());
    }

    #[test]
    fn survives_garbage() {
        for s in ["<", "<a", "</", "a < b", "<a href=\"", "<script>if(a<b){}", "&", "&#xZZ;", "<div =>", "<!--", "&ї;"] {
            let d = Doc::parse(s);
            d.elements().for_each(|e| {
                e.text();
                e.attr("x");
            });
        }
        let d = Doc::parse("<p>1</p\n <p class=\"x\">2</p>");
        assert_eq!(d.find("p", "x").unwrap().text(), "2");
        assert_eq!(d.find("p", "").unwrap().text(), "1");
        let d = Doc::parse("<b>1</i></b><script>var a='<div class=\"c\">';</script><u>2</u>");
        assert!(d.find("", "c").is_none());
        assert_eq!(d.find("u", "").unwrap().text(), "2");
    }
}
