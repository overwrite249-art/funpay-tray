//! The list of all games with their sections, found while typing.
use super::*;

const LINE: f32 = 23.0;
const PAD: f32 = 5.0;
const GAP: f32 = 16.0;

pub(super) struct Game {
    name: String,
    /// The name in lower case, for searching.
    low: String,
    /// Sections: name, path and the name in lower case.
    links: Vec<(String, String, String)>,
}

/// One game as found: which of its sections to show, and where.
struct Hit {
    game: usize,
    links: Vec<usize>,
    top: f32,
    height: f32,
}

#[derive(Default)]
pub(super) struct Catalog {
    games: Vec<Game>,
    pub find: String,
    hits: Vec<Hit>,
    /// What `hits` were worked out for: the search, the width and the font.
    made_for: Option<(String, f32, bool)>,
}

/// The games of FunPay's first page: always a name and then its sections.
pub(super) fn games(blocks: &[Block]) -> Vec<Game> {
    let (mut out, mut name) = (Vec::new(), String::new());
    walk(blocks, 0, &mut |_, b| match b {
        Block::Heading(_, text) => name = text.trim().to_owned(),
        Block::Text(spans) => name = spans.iter().map(|s| s.text.as_str()).collect::<String>().trim().to_owned(),
        Block::Links(links) => {
            let links: Vec<_> = links
                .iter()
                .filter(|l| l.to.starts_with("lots/") || l.to.starts_with("chips/"))
                .map(|l| (l.text.clone(), l.to.clone(), l.text.to_lowercase()))
                .collect();
            if !links.is_empty() && !name.is_empty() {
                let name = std::mem::take(&mut name);
                out.push(Game { low: name.to_lowercase(), name, links });
            }
        }
        _ => {}
    });
    out
}

/// The sections of a game that fit the search; `None` if nothing does.
fn search(game: &Game, words: &[String]) -> Option<Vec<usize>> {
    let missing: Vec<&String> = words.iter().filter(|w| !game.low.contains(*w)).collect();
    let fits = |i: &usize| missing.iter().all(|w| game.links[*i].2.contains(*w));
    let links: Vec<usize> = (0..game.links.len()).filter(fits).collect();
    (!links.is_empty()).then_some(links)
}

/// Puts words of these widths into lines: x and line number of each.
fn flow(widths: impl Iterator<Item = f32>, room: f32) -> Vec<(f32, usize)> {
    let (mut x, mut row) = (0.0, 0);
    widths
        .map(|w| {
            if x > 0.0 && x + w > room {
                (x, row) = (0.0, row + 1);
            }
            let at = (x, row);
            x += w + GAP;
            at
        })
        .collect()
}

impl Catalog {
    pub(super) fn new(blocks: &[Block]) -> Option<Self> {
        let games = games(blocks);
        (!games.is_empty()).then(|| Self { games, ..Self::default() })
    }

    fn update(&mut self, ui: &Ui, room: f32, mono: bool) {
        let current = |m: &(String, f32, bool)| m.0 == self.find && m.1 == room && m.2 == mono;
        if self.made_for.as_ref().is_some_and(current) {
            return;
        }
        let words: Vec<String> = self.find.split_whitespace().map(str::to_lowercase).collect();
        self.hits.clear();
        let mut top = 0.0;
        ui.fonts_mut(|f| {
            let font = regular(14.0);
            for (i, game) in self.games.iter().enumerate() {
                let Some(links) = search(game, &words) else { continue };
                let wide = |l: &usize| game.links[*l].0.chars().map(|ch| f.glyph_width(&font, ch)).sum::<f32>();
                let rows = flow(links.iter().map(wide), room).last().map_or(1, |l| l.1 + 1);
                let height = rows as f32 * LINE + PAD * 2.0;
                self.hits.push(Hit { game: i, links, top, height });
                top += height;
            }
        });
        self.made_for = Some((self.find.clone(), room, mono));
    }

    /// Returns where the user wants to go.
    pub(super) fn show(&mut self, ui: &mut Ui, th: &Theme, id: u64) -> Option<String> {
        let mut to = None;
        egui::Frame::NONE.inner_margin(egui::Margin { left: 24, right: 24, top: 2, bottom: 8 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                let hint = t("Game or section", "Гра або розділ");
                kit::field(ui, th, &mut self.find, hint, 300.0);
                let n = if self.find.trim().is_empty() { self.games.len() } else { self.hits.len() };
                let count = format!("{}: {n}", t("Games", "Ігор"));
                ui.label(egui::RichText::new(count).size(13.0).color(c(th.muted)));
            });
        });
        let full = ui.available_width();
        let name = (full * 0.3).clamp(170.0, 300.0);
        let room = full - 48.0 - name - GAP;
        self.update(ui, room, th.mono);
        if self.hits.is_empty() {
            empty(ui, th, t("No such game", "Такої гри немає"), t("Try a shorter word.", "Спробуйте коротше слово."));
            return None;
        }
        // Another search starts at the top again.
        let area = egui::ScrollArea::vertical().id_salt(("catalog", id, &self.find)).auto_shrink([false, false]);
        area.show_viewport(ui, |ui, view| {
            let total = self.hits.last().map_or(0.0, |h| h.top + h.height);
            let (all, _) = ui.allocate_exact_size(vec2(full, total + 16.0), Sense::hover());
            let accent = c(if th.accent.contrast(th.panel) >= 3.0 { th.accent } else { th.text });
            let from = self.hits.partition_point(|h| h.top + h.height < view.top());
            for hit in self.hits[from..].iter().take_while(|h| h.top < view.bottom()) {
                let game = &self.games[hit.game];
                let top = all.top() + hit.top;
                ui.painter().hline(all.left() + 24.0..=all.right() - 24.0, top, Stroke::new(1.0, c(th.line)));
                let baseline = |g: &egui::Galley, row: usize| top + PAD + row as f32 * LINE + (LINE - g.size().y) / 2.0;
                let g = kit::one_line(ui.painter(), &game.name, bold(14.0), c(th.text), name);
                ui.painter().galley(pos2(all.left() + 24.0, baseline(&g, 0)), g, c(th.text));
                let words: Vec<_> = hit
                    .links
                    .iter()
                    .map(|l| kit::one_line(ui.painter(), &game.links[*l].0, regular(14.0), accent, room))
                    .collect();
                let places = flow(words.iter().map(|g| g.size().x), room);
                for ((g, l), (x, row)) in words.into_iter().zip(&hit.links).zip(places) {
                    let at = pos2(all.left() + 24.0 + name + GAP + x, baseline(&g, row));
                    let area = Rect::from_min_size(at, g.size());
                    let r = ui.interact(area.expand2(vec2(4.0, 3.0)), ui.scope_id().with((hit.game, l)), Sense::click());
                    if r.hovered() || r.has_focus() {
                        ui.painter().hline(area.x_range(), area.bottom(), Stroke::new(1.0, accent));
                    }
                    ui.painter().galley(at, g, accent);
                    let (text, path, _) = &game.links[*l];
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, format!("{}, {text}", game.name)));
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        to = Some(path.clone());
                    }
                }
            }
        });
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(text: &str, to: &str) -> Link {
        Link { text: text.into(), to: to.into(), on: false }
    }

    #[test]
    fn finds_games_and_sections() {
        let blocks = vec![
            Block::Links(vec![link("A", "#letterA")]),
            Block::Heading(2, "A".into()),
            Block::Group(vec![
                Block::Heading(4, "Dota 2".into()),
                Block::Links(vec![link("Предмети", "lots/210/"), link("Акаунти", "lots/81/")]),
            ]),
            Block::Group(vec![Block::Heading(4, "WoW (EU)".into()), Block::Links(vec![link("Золото", "chips/2/")])]),
        ];
        let games = games(&blocks);
        assert_eq!(games.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Dota 2", "WoW (EU)"]);
        let find = |i: usize, s: &str| search(&games[i], &s.split(' ').map(str::to_lowercase).collect::<Vec<_>>());
        assert_eq!(find(0, "DOTA"), Some(vec![0, 1]));
        assert_eq!(find(0, "dota акк"), None);
        assert_eq!(find(0, "2 акаунти"), Some(vec![1]));
        assert_eq!(find(1, "золото"), Some(vec![0]));
        assert_eq!(find(1, "dota"), None);
    }

    #[test]
    fn words_wrap_into_lines() {
        let at = |room: f32| flow([50.0, 60.0, 70.0].into_iter(), room);
        assert_eq!(at(500.0), [(0.0, 0), (66.0, 0), (142.0, 0)]);
        assert_eq!(at(126.0), [(0.0, 0), (66.0, 0), (0.0, 1)]);
        assert_eq!(at(10.0), [(0.0, 0), (0.0, 1), (0.0, 2)]);
    }
}
