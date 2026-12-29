//! Tables of a page: filtered and sorted here, and only drawn where they can
//! be seen, because a section may have hundreds of offers.
use super::*;
use std::cmp::Ordering;

const GAP: f32 = 22.0;
/// Room for a person's picture in a cell.
const FACE: f32 = 38.0;

/// Search text, sorting, filters and the number of rows.
type Recipe = (String, Option<(usize, bool)>, Vec<Wish>, usize);

/// How the user looks at one table.
#[derive(Default)]
pub(super) struct Lens {
    find: String,
    /// The column to sort by, and whether the largest comes first.
    sort: Option<(usize, bool)>,
    shown: Vec<usize>,
    /// What `shown` was worked out from.
    made_of: Option<Recipe>,
    /// The width every column would like to have.
    natural: Vec<f32>,
    /// Whether some cell has a picture or a second line.
    notes: bool,
    /// Rows show all their text, however long.
    prose: bool,
}

impl Lens {
    /// The rows have changed; what the user has chosen stays.
    pub(super) fn renew(&mut self) {
        self.made_of = None;
        self.natural.clear();
    }
}

/// What one of the page's filters asks of a row.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Wish {
    /// The value of this name, in lower case. Rows may answer `*` for any.
    Is(String, String),
    Between(String, f64, f64),
    /// Text somewhere in the row, see `plain`.
    Says(String),
}

/// The page's own filters call the same thing `f-type` and `type`.
pub(super) fn bare(name: &str) -> &str {
    let name = name.strip_prefix("data-").unwrap_or(name);
    name.strip_prefix("f-").unwrap_or(name)
}

/// Letters and digits only, the way FunPay compares descriptions.
pub(super) fn plain(s: &str) -> String {
    s.chars().filter(|ch| ch.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The first number in a text: `1 250,50 ₴` is 1250.5.
pub(super) fn number(s: &str) -> Option<f64> {
    let at = s.find(|ch: char| ch.is_ascii_digit())?;
    let minus = s[..at].trim_end().ends_with(['-', '\u{2212}']);
    let mut digits = String::new();
    let mut rest = s[at..].chars().peekable();
    while let Some(ch) = rest.next() {
        let more = rest.peek().is_some_and(char::is_ascii_digit);
        match ch {
            '0'..='9' => digits.push(ch),
            '.' | ',' if more && !digits.contains('.') => digits.push('.'),
            ch if ch.is_whitespace() && more => {}
            _ => break,
        }
    }
    digits.parse().ok().map(|v: f64| if minus { -v } else { v })
}

/// The value of a cell that holds an amount and not, say, a date.
fn amount(cell: &Cell) -> Option<f64> {
    let text = cell.text.trim_start_matches(['+', '-', '\u{2212}', '~', ' ']);
    let unit = text.trim_start_matches(|ch: char| ch.is_ascii_digit() || ch.is_whitespace() || ch == '.' || ch == ',');
    let bare = text.starts_with(|ch: char| ch.is_ascii_digit()) && unit.chars().count() <= 4;
    if cell.right || bare { number(&cell.text) } else { None }
}

fn passes(row: &Row, words: &[String], wishes: &[&Wish]) -> bool {
    let tag = |name: &str| row.tags.iter().find(|t| bare(&t.0) == name).map(|t| t.1.to_lowercase());
    let fits = |w: &&Wish| match w {
        Wish::Is(name, want) => tag(name).is_some_and(|v| v == *want || v == "*"),
        Wish::Between(name, from, to) => tag(name).and_then(|v| number(&v)).is_some_and(|v| (*from..=*to).contains(&v)),
        Wish::Says(text) => row.cells.iter().any(|cell| plain(&cell.text).contains(text)),
    };
    let said = || row.cells.iter().map(|cell| format!("{} {} ", cell.text, cell.note).to_lowercase()).collect::<String>();
    wishes.iter().all(fits) && (words.is_empty() || Some(said()).is_some_and(|s| words.iter().all(|w| s.contains(w))))
}

/// Empty cells stay at the end, whichever way the rest goes.
fn compare<T>(a: &Option<T>, b: &Option<T>, down: bool, how: impl Fn(&T, &T) -> Ordering) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) if down => how(b, a),
        (Some(a), Some(b)) => how(a, b),
        (None, None) => Ordering::Equal,
        (None, _) => Ordering::Greater,
        _ => Ordering::Less,
    }
}

/// Which rows to show, in their order.
fn arrange(table: &Table, find: &str, sort: Option<(usize, bool)>, wishes: &[Wish]) -> Vec<usize> {
    let words: Vec<String> = find.split_whitespace().map(str::to_lowercase).collect();
    // A filter may belong to another table of the page.
    let known = |w: &&Wish| match w {
        Wish::Is(name, _) | Wish::Between(name, ..) => table.rows.iter().any(|r| r.tags.iter().any(|t| bare(&t.0) == name)),
        Wish::Says(_) => true,
    };
    let wishes: Vec<&Wish> = wishes.iter().filter(known).collect();
    let mut rows: Vec<usize> = (0..table.rows.len()).filter(|&i| passes(&table.rows[i], &words, &wishes)).collect();
    let Some((col, down)) = sort else { return rows };
    let cell = |i: usize| table.rows[i].cells.get(col).filter(|cell| !cell.text.is_empty());
    let amounts: Vec<Option<f64>> = (0..table.rows.len()).map(|i| amount(cell(i)?)).collect();
    let filled = (0..table.rows.len()).filter(|&i| cell(i).is_some()).count();
    if amounts.iter().flatten().count() * 2 > filled {
        rows.sort_by(|&a, &b| compare(&amounts[a], &amounts[b], down, f64::total_cmp));
    } else {
        let texts: Vec<Option<String>> = (0..table.rows.len()).map(|i| Some(cell(i)?.text.to_lowercase())).collect();
        rows.sort_by(|&a, &b| compare(&texts[a], &texts[b], down, String::cmp));
    }
    rows
}

/// Shares the width out: narrow columns get what they need, wide ones give way.
fn share(natural: &[f32], room: f32) -> Vec<f32> {
    let sum: f32 = natural.iter().sum();
    let mut out = natural.to_vec();
    if sum <= room {
        let widest = (0..out.len()).max_by(|&a, &b| out[a].total_cmp(&out[b]));
        if let Some(i) = widest {
            out[i] += room - sum;
        }
        return out;
    }
    let mut sorted = natural.to_vec();
    sorted.sort_by(f32::total_cmp);
    let mut left = room.max(0.0);
    for (i, w) in sorted.iter().enumerate() {
        let each = left / (sorted.len() - i) as f32;
        if *w > each {
            out.iter_mut().for_each(|w| *w = w.min(each));
            break;
        }
        left -= w;
    }
    out
}

/// What every column would like, judged by the first rows.
fn natural(ui: &Ui, table: &Table) -> Vec<f32> {
    let count = table.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0).max(table.head.len());
    let mut out = vec![24.0f32; count];
    ui.fonts_mut(|f| {
        let mut wide =
            |text: &str, font: egui::FontId| -> f32 { text.chars().map(|ch| f.glyph_width(&font, ch)).sum::<f32>() + 4.0 };
        for (w, head) in out.iter_mut().zip(&table.head) {
            *w = w.max(wide(head, regular(13.0)) + 14.0);
        }
        for row in table.rows.iter().take(150) {
            for (w, cell) in out.iter_mut().zip(&row.cells) {
                let font = if cell.bold { bold(14.0) } else { regular(14.0) };
                let line = cell.text.split('\n').map(|l| wide(l, font.clone())).fold(0.0, f32::max);
                let mark = if !cell.picture.is_empty() { FACE } else { 14.0 * f32::from(u8::from(cell.online)) };
                *w = w.max((line.max(wide(&cell.note, regular(12.5))) + mark).min(480.0));
            }
        }
    });
    out
}

/// Up to this many rows without links are shown with all their text.
const PROSE: usize = 200;

/// Text of at most so many lines.
fn lines(ui: &Ui, text: &str, font: egui::FontId, ink: Color32, width: f32, max: usize) -> std::sync::Arc<egui::Galley> {
    let text: String = text.chars().take(400).collect();
    let mut job = egui::text::LayoutJob::simple(text, font, ink, width.max(8.0));
    job.wrap.max_rows = max;
    job.wrap.break_anywhere = max == 1;
    ui.painter().layout_job(job)
}

impl Draw<'_> {
    pub(super) fn table(&mut self, ui: &mut Ui, key: u64, table: &Table) {
        let mut lens = self.lenses.remove(&key).unwrap_or_default();
        if lens.natural.is_empty() {
            lens.natural = natural(ui, table);
            // Rules and the like are there to be read, not to be clicked.
            let mut cells = table.rows.iter().flat_map(|r| &r.cells);
            lens.prose = table.rows.len() <= PROSE
                && table.rows.iter().all(|r| r.to.is_empty())
                && cells.any(|x| x.text.chars().count() > 60);
            lens.notes = table.rows.iter().flat_map(|r| &r.cells).any(|x| !x.note.is_empty() || !x.picture.is_empty());
        }
        let th = self.th;
        if self.own_find && table.rows.len() > 8 {
            ui.horizontal(|ui| {
                kit::field(ui, th, &mut lens.find, t("Find in the table", "Знайти в таблиці"), 240.0);
                if lens.shown.len() < table.rows.len() {
                    let of = format!("{} {} {}", lens.shown.len(), t("of", "з"), table.rows.len());
                    ui.label(egui::RichText::new(of).size(13.0).color(c(th.muted)));
                }
            });
            ui.add_space(4.0);
        }
        let current = |m: &Recipe| m.0 == lens.find && m.1 == lens.sort && m.2 == self.wishes && m.3 == table.rows.len();
        if !lens.made_of.as_ref().is_some_and(current) {
            lens.shown = arrange(table, &lens.find, lens.sort, &self.wishes);
            lens.made_of = Some((lens.find.clone(), lens.sort, self.wishes.clone(), table.rows.len()));
        }
        self.grid(ui, key, table, &mut lens);
        let note = |ui: &mut Ui, text: &str| {
            ui.add_space(6.0);
            kit::muted(ui, th, text)
        };
        if table.rows.is_empty() {
            note(ui, t("Nothing here yet", "Тут поки порожньо"));
        } else if lens.shown.is_empty() {
            note(ui, t("Nothing fits these filters", "За цими фільтрами нічого немає"));
        }
        if table.cut > 0 {
            let text = match crate::i18n::is_ukrainian() {
                true => format!("Показано перші {}, на сайті є ще {}.", table.rows.len(), table.cut),
                false => format!("These are the first {}, the site has {} more.", table.rows.len(), table.cut),
            };
            note(ui, &text);
        }
        self.lenses.insert(key, lens);
    }

    fn grid(&mut self, ui: &mut Ui, key: u64, table: &Table, lens: &mut Lens) {
        let th = self.th;
        let n = lens.natural.len();
        let full = ui.available_width();
        let room = full - GAP * n.saturating_sub(1) as f32;
        let widths = share(&lens.natural, room);
        let mut lefts = Vec::with_capacity(n);
        let mut x = 0.0;
        for w in &widths {
            lefts.push(x);
            x += w + GAP;
        }
        let right: Vec<bool> =
            (0..n).map(|i| table.rows.iter().take(50).any(|r| r.cells.get(i).is_some_and(|cell| cell.right))).collect();
        ui.spacing_mut().item_spacing.y = 0.0;
        if !table.head.is_empty() {
            let (head, _) = ui.allocate_exact_size(vec2(full, 28.0), Sense::hover());
            for (i, name) in table.head.iter().enumerate() {
                let area = Rect::from_min_size(pos2(head.left() + lefts[i], head.top()), vec2(widths[i], 28.0));
                let r = ui.interact(area, ui.scope_id().with((key, "head", i)), Sense::click());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                let sorted = lens.sort.filter(|s| s.0 == i).map(|s| s.1);
                let ink = c(if sorted.is_some() || r.hovered() || r.has_focus() { th.text } else { th.muted });
                let g = kit::one_line(ui.painter(), name, regular(13.0), ink, widths[i] - 12.0);
                let x = if right[i] { area.right() - g.size().x } else { area.left() };
                if let Some(down) = sorted {
                    let at = pos2(if right[i] { x - 8.0 } else { x + g.size().x + 8.0 }, area.center().y);
                    let tip = if down { 2.5 } else { -2.5 };
                    let points = vec![at + vec2(-3.5, -tip), at + vec2(3.5, -tip), at + vec2(0.0, tip)];
                    ui.painter().add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
                }
                ui.painter().galley(pos2(x, area.center().y - g.size().y / 2.0), g, ink);
                if r.clicked() {
                    // A third click brings FunPay's own order back.
                    lens.sort = match sorted {
                        None => Some((i, false)),
                        Some(false) => Some((i, true)),
                        Some(true) => None,
                    };
                }
            }
        }
        let tall = lens.notes || lens.natural.iter().sum::<f32>() > room;
        if lens.prose {
            return self.passages(ui, table, lens, &lefts, &widths);
        }
        let height = if tall { 48.0 } else { 34.0 };
        let (all, _) = ui.allocate_exact_size(vec2(full, height * lens.shown.len() as f32), Sense::hover());
        let clip = ui.clip_rect();
        let row_at = |y: f32| ((y - all.top()) / height).clamp(0.0, lens.shown.len() as f32);
        let visible = row_at(clip.top()).floor() as usize..row_at(clip.bottom()).ceil() as usize;
        for at in visible {
            let index = lens.shown[at];
            let row = &table.rows[index];
            let rect = Rect::from_min_size(pos2(all.left(), all.top() + at as f32 * height), vec2(full, height));
            let sense = if row.to.is_empty() { Sense::hover() } else { Sense::click() };
            let r = ui.interact(rect, ui.scope_id().with((key, index)), sense);
            if !row.to.is_empty() && (r.hovered() || r.has_focus()) {
                ui.painter().rect_filled(rect.expand2(vec2(10.0, 0.0)), kit::round(th), c(th.raised));
                ui.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, c(th.line)));
            let mut hidden = Vec::new();
            for (i, cell) in row.cells.iter().enumerate() {
                let area = Rect::from_min_size(pos2(rect.left() + lefts[i], rect.top()), vec2(widths[i], height));
                if self.cell(ui, area, cell, row.off, tall) {
                    hidden.push(cell.text.as_str());
                }
            }
            r.widget_info(|| {
                let words: Vec<&str> = row.cells.iter().map(|x| x.text.as_str()).collect();
                egui::WidgetInfo::labeled(egui::Role::Button, !row.to.is_empty(), words.join(", "))
            });
            let r = if hidden.is_empty() || !r.hovered() { r } else { r.on_hover_text_at_pointer(hidden.join("\n\n")) };
            if row.to.is_empty() {
                continue;
            }
            if r.clicked() {
                self.acts.push(Act::Go(row.to.clone()));
            }
            r.context_menu(|ui| {
                if ui.button(t("Open in browser", "Відкрити в браузері")).clicked() {
                    self.acts.push(Act::Browser(row.to.clone()));
                    ui.close();
                }
                if ui.button(t("Copy text", "Копіювати текст")).clicked() {
                    let words: Vec<&str> = row.cells.iter().map(|x| x.text.as_str()).filter(|x| !x.is_empty()).collect();
                    ui.copy_text(words.join("\t"));
                    ui.close();
                }
            });
        }
    }

    /// Rows as high as their text.
    fn passages(&self, ui: &mut Ui, table: &Table, lens: &Lens, lefts: &[f32], widths: &[f32]) {
        for &index in &lens.shown {
            let row = &table.rows[index];
            let ink = c(if row.off { self.th.muted } else { self.th.text });
            let texts: Vec<_> = (row.cells.iter().zip(widths))
                .map(|(cell, width)| {
                    let font = if cell.bold { bold(14.0) } else { regular(14.0) };
                    ui.painter().layout(cell.text.clone(), font, ink, *width)
                })
                .collect();
            let high = texts.iter().map(|g| g.size().y).fold(18.0, f32::max) + 16.0;
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, c(self.th.line)));
            for (i, g) in texts.into_iter().enumerate() {
                let area = Rect::from_min_size(rect.min + vec2(lefts[i], 8.0), g.size());
                let builder = egui::UiBuilder::new().max_rect(area).id_salt((index, i));
                ui.new_child(builder).add(egui::Label::new(g).selectable(true));
            }
        }
    }

    /// Returns `true` if the text did not fit.
    fn cell(&mut self, ui: &Ui, area: Rect, cell: &Cell, off: bool, tall: bool) -> bool {
        let th = self.th;
        let ink = c(if off { th.muted } else { th.text });
        let mut left = area.left();
        let middle = area.center().y;
        if !cell.picture.is_empty() {
            let face = Rect::from_center_size(pos2(left + 14.0, middle), Vec2::splat(28.0));
            kit::face(ui, th, self.images, &cell.picture, &cell.text, face, None);
            if cell.online {
                kit::dot(ui.painter(), face.right_bottom() - Vec2::splat(3.0), 4.0, kit::good(th), c(th.panel));
            }
            left += FACE;
        } else if cell.online {
            kit::dot(ui.painter(), pos2(left + 5.0, middle), 4.0, kit::good(th), c(th.panel));
            left += 14.0;
        }
        let width = area.right() - left;
        let font = if cell.bold { bold(14.0) } else { regular(14.0) };
        let max = if tall && cell.note.is_empty() { 2 } else { 1 };
        let g = lines(ui, &cell.text, font, ink, width, max);
        let note = (!cell.note.is_empty()).then(|| lines(ui, &cell.note, regular(12.5), c(th.muted), width, 1));
        let high = g.size().y + note.as_ref().map_or(0.0, |n| n.size().y + 1.0);
        let x = |g: &egui::Galley| if cell.right { area.right() - g.size().x } else { left };
        let top = middle - high / 2.0;
        let (below, cut) = (top + g.size().y + 1.0, g.elided);
        ui.painter().galley(pos2(x(&g), top), g, ink);
        if let Some(n) = note {
            ui.painter().galley(pos2(x(&n), below), n, ink);
        }
        cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[(&str, &str, &str, &str)]) -> Table {
        let row = |r: &(&str, &str, &str, &str)| Row {
            cells: vec![
                Cell { text: r.0.into(), ..Cell::default() },
                Cell { text: r.1.into(), note: r.2.into(), right: true, ..Cell::default() },
            ],
            tags: vec![("f-type".into(), r.3.into())],
            ..Row::default()
        };
        Table { rows: rows.iter().map(row).collect(), ..Table::default() }
    }

    #[test]
    fn numbers_in_texts() {
        assert_eq!(number("1 250,50 ₴"), Some(1250.5));
        assert_eq!(number("від 49\u{a0}090.18 ₽"), Some(49090.18));
        assert_eq!(number("\u{2212} 900.00 ₽"), Some(-900.0));
        assert_eq!(number("0.042 €"), Some(0.042));
        assert_eq!(number("7."), Some(7.0));
        assert_eq!(number("∞"), None);
        let bare = |s: &str| amount(&Cell { text: s.into(), ..Cell::default() });
        assert_eq!(bare("15 шт."), Some(15.0));
        assert_eq!(bare("25 грудня, 14:00"), None);
    }

    #[test]
    fn sorts_numbers_as_numbers() {
        let tab = table(&[("b", "1 000 ₴", "", ""), ("a", "99.5 ₴", "", ""), ("c", "", "", ""), ("A", "200 ₴", "", "")]);
        let by = |col, down| arrange(&tab, "", Some((col, down)), &[]);
        assert_eq!(by(1, false), [1, 3, 0, 2]);
        assert_eq!(by(1, true), [0, 3, 1, 2]);
        assert_eq!(by(0, false), [1, 3, 0, 2]);
        assert_eq!(arrange(&tab, "", None, &[]), [0, 1, 2, 3]);
        // A column that isn't there changes nothing.
        assert_eq!(by(9, true), [0, 1, 2, 3]);
    }

    #[test]
    fn filters_rows() {
        let tab = table(&[
            ("Crimson Reverie", "5", "швидко", "одежда"),
            ("Golden Курʼєр", "7", "", "Курьеры"),
            ("Будь-що", "9", "", "*"),
        ]);
        let is = |v: &str| vec![Wish::Is("type".into(), v.into())];
        assert_eq!(arrange(&tab, "", None, &is("одежда")), [0, 2]);
        assert_eq!(arrange(&tab, "", None, &is("курьеры")), [1, 2]);
        assert_eq!(arrange(&tab, "reverie ШВИДКО", None, &[]), [0]);
        assert_eq!(arrange(&tab, "", None, &[Wish::Says(plain("Crimson, re"))]), [0]);
        // A filter no row knows about is not for this table.
        assert_eq!(arrange(&tab, "", None, &[Wish::Is("server".into(), "9".into())]), [0, 1, 2]);
        let mut tab = tab;
        tab.rows[0].tags = vec![("f-mmr".into(), "2500".into())];
        assert_eq!(arrange(&tab, "", None, &[Wish::Between("mmr".into(), 2000.0, 3000.0)]), [0]);
    }

    #[test]
    fn widths_fit() {
        assert_eq!(share(&[100.0, 50.0], 200.0), [150.0, 50.0]);
        assert_eq!(share(&[400.0, 50.0, 300.0], 450.0), [200.0, 50.0, 200.0]);
        assert_eq!(share(&[400.0, 50.0], 40.0), [20.0, 20.0]);
        assert!(share(&[], 10.0).is_empty());
    }
}
