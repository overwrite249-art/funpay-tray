//! Draws the parts of a page one below the other.
use super::*;

/// Lines of text stay short enough to read on wide windows.
const READ: f32 = 780.0;

/// What drawing needs, and what the user did meanwhile.
pub(super) struct Draw<'a> {
    pub th: &'a Theme,
    pub images: &'a mut Images,
    pub forms: &'a mut HashMap<u64, Filled>,
    pub lenses: &'a mut HashMap<u64, Lens>,
    /// The form whose fields filter the tables.
    pub filter: Option<u64>,
    pub wishes: Vec<Wish>,
    /// Whether tables get a search field; some pages bring their own.
    pub own_find: bool,
    pub acts: Vec<Act>,
}

/// Every block has a number that follows from its place in the page.
pub(super) fn child(parent: u64, i: usize) -> u64 {
    parent.wrapping_mul(1_000_003).wrapping_add(i as u64 + 1)
}

/// Visits all blocks, also those inside groups.
pub(super) fn walk<'a, F: FnMut(u64, &'a Block)>(blocks: &'a [Block], parent: u64, f: &mut F) {
    for (i, b) in blocks.iter().enumerate() {
        let key = child(parent, i);
        f(key, b);
        if let Block::Group(inner) = b {
            walk(inner, key, f);
        }
    }
}

/// How many blocks are drawn together: pictures stand side by side.
fn run(blocks: &[Block], i: usize) -> usize {
    blocks[i..].iter().take_while(|b| matches!(b, Block::Image(..))).count().max(1)
}

impl Draw<'_> {
    /// A whole page. `heights` are those of its blocks as last drawn, so the
    /// ones out of sight need no layout.
    pub(super) fn page(&mut self, ui: &mut Ui, title: &str, blocks: &[Block], heights: &mut Vec<f32>) {
        let clip = ui.clip_rect();
        heights.resize(blocks.len(), 0.0);
        let mut i = 0;
        while i < blocks.len() {
            let n = run(blocks, i);
            let top = ui.cursor().top();
            // The title already stands over the page.
            let twice = i < 2 && matches!(&blocks[i], Block::Heading(_, text) if text.trim() == title.trim());
            let quiet = !matches!(blocks[i], Block::Form(_) | Block::Table(_) | Block::Group(_));
            if twice || (quiet && heights[i] > 0.0 && (top + heights[i] < clip.top() || top > clip.bottom())) {
                ui.add_space(if twice { 0.0 } else { heights[i] });
            } else {
                self.some(ui, blocks, i, n, 0);
                ui.add_space(4.0);
                heights[i] = ui.cursor().top() - top;
            }
            i += n;
        }
    }

    pub(super) fn blocks(&mut self, ui: &mut Ui, blocks: &[Block], parent: u64) {
        let mut i = 0;
        while i < blocks.len() {
            let n = run(blocks, i);
            self.some(ui, blocks, i, n, parent);
            i += n;
        }
    }

    /// `n` blocks from the `i`th on.
    fn some(&mut self, ui: &mut Ui, blocks: &[Block], i: usize, n: usize, parent: u64) {
        ui.push_id(i, |ui| match &blocks[i] {
            Block::Image(..) => self.pictures_of(ui, &blocks[i..i + n]),
            b => self.block(ui, b, child(parent, i), i == 0),
        });
    }

    fn block(&mut self, ui: &mut Ui, b: &Block, key: u64, first: bool) {
        let th = self.th;
        match b {
            Block::Heading(level, text) => {
                let size = [22.0, 22.0, 18.0, 16.0][usize::from(*level).min(3)];
                let size = if *level > 3 { 14.5 } else { size };
                ui.add_space(if first { 0.0 } else { size * 0.6 });
                let text = egui::RichText::new(text).font(bold(size)).color(c(th.text));
                ui.add(egui::Label::new(text).wrap());
            }
            Block::Text(spans) => self.prose(ui, spans, 14.0),
            Block::Links(links) => self.tabs(ui, links),
            Block::Param(name, spans) => {
                let wide = ui.available_width() > 460.0;
                let name = egui::RichText::new(name).size(if wide { 14.0 } else { 13.0 }).color(c(th.muted));
                if !wide {
                    ui.label(name);
                    return self.prose(ui, spans, 14.0);
                }
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(vec2(190.0, 20.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(190.0);
                        ui.add(egui::Label::new(name).wrap());
                    });
                    ui.vertical(|ui| self.prose(ui, spans, 14.0));
                });
            }
            Block::Table(table) => self.table(ui, key, table),
            Block::Form(form) => self.form(ui, key, form),
            Block::Stars(n) => {
                let said = format!("{n} {}", t("out of 5", "з 5"));
                ui.label(row_of_stars(th, *n, 15.0)).on_hover_text(said);
            }
            Block::Note(bad, spans) => {
                let ink = if *bad { kit::bad(th) } else { c(th.accent) };
                let frame =
                    egui::Frame::NONE.fill(c(th.raised)).inner_margin(egui::Margin { left: 14, right: 12, top: 8, bottom: 8 });
                let r = frame.show(ui, |ui| {
                    ui.set_max_width(READ);
                    self.prose(ui, spans, 14.0);
                });
                let rect = r.response.rect;
                ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), CornerRadius::ZERO, ink);
            }
            Block::Group(inner) => {
                line(ui, th);
                ui.add_space(6.0);
                self.blocks(ui, inner, key);
                ui.add_space(4.0);
            }
            Block::Line => line(ui, th),
            Block::Image(..) => {}
        }
    }

    /// Text that wraps, with links inside.
    fn prose(&mut self, ui: &mut Ui, spans: &[Span], size: f32) {
        let th = self.th;
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = ui.available_width().min(READ);
        let accent = c(if th.accent.contrast(th.panel) >= 3.0 { th.accent } else { th.text });
        // Where every link ends, in characters.
        let mut ends = Vec::with_capacity(spans.len());
        let mut at = 0;
        for s in spans {
            let ink = if !s.link.is_empty() { accent } else { c(if s.muted { th.muted } else { th.text }) };
            let font = if s.bold { bold(size) } else { regular(size) };
            job.append(
                &s.text,
                0.0,
                egui::TextFormat { font_id: font, color: ink, line_height: Some(size + 6.0), ..Default::default() },
            );
            at += s.text.chars().count();
            ends.push(at);
        }
        if at == 0 {
            return;
        }
        let g = ui.painter().layout_job(job);
        let links = spans.iter().any(|s| !s.link.is_empty());
        let label = egui::Label::new(g.clone()).selectable(true).sense(Sense::click());
        let r = ui.add(label);
        let pointed = r.hover_pos().filter(|_| links).map(|p| p - r.rect.min).and_then(|p| {
            // Not next to the text, where the nearest letter would answer.
            let near = g.cursor_from_pos(p);
            (g.pos_from_cursor(near).expand(size).contains(p.to_pos2())).then_some(usize::from(near.index))
        });
        let hit = pointed.and_then(|ch| spans.get(ends.iter().position(|end| ch < *end)?)).filter(|s| !s.link.is_empty());
        if let Some(s) = hit {
            ui.set_cursor_icon(egui::CursorIcon::PointingHand);
            if r.clicked() {
                self.acts.push(Act::Go(s.link.clone()));
            }
        }
        r.context_menu(|ui| {
            if ui.button(t("Copy text", "Копіювати текст")).clicked() {
                ui.copy_text(spans.iter().map(|s| s.text.as_str()).collect());
                ui.close();
            }
        });
    }

    fn tabs(&mut self, ui: &mut Ui, links: &[Link]) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(18.0, 2.0);
            for l in links {
                if tab(ui, self.th, &l.text, l.on).clicked() {
                    self.acts.push(Act::Go(l.to.clone()));
                }
            }
        });
    }

    fn pictures_of(&mut self, ui: &mut Ui, blocks: &[Block]) {
        let th = self.th;
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true), |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (i, b) in blocks.iter().enumerate() {
                let Block::Image(url, to) = b else { continue };
                // The stand-in for people without a picture says nothing.
                if url.contains("/img/layout/") {
                    continue;
                }
                let tex = self.images.get(ui.ctx(), url, 640);
                let room = vec2(ui.max_rect().width().min(320.0), 180.0);
                let size = tex.as_ref().map_or(vec2(120.0, 90.0), |x| {
                    let s = x.resolution_vec2();
                    s * (room.x / s.x).min(room.y / s.y).min(1.0)
                });
                let (rect, r) = ui.allocate_exact_size(size, Sense::click());
                match &tex {
                    Some(tex) => egui::Image::new((tex.id(), size)).corner_radius(kit::round(th)).paint_at(ui, rect),
                    None => {
                        let text = if self.images.failed(url) {
                            t("No picture", "Немає зображення")
                        } else {
                            t("Loading…", "Завантаження…")
                        };
                        ui.painter().rect_filled(rect, kit::round(th), c(th.raised));
                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, regular(12.5), c(th.muted));
                    }
                }
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Image, true, format!("{} {}", t("Picture", "Зображення"), i + 1))
                });
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.acts.push(if is_picture(to) || to.is_empty() {
                        Act::Picture(if to.is_empty() { url.clone() } else { to.clone() })
                    } else {
                        Act::Go(to.clone())
                    });
                }
            }
        });
    }
}

/// Whether a link leads to a picture the app may load itself.
fn is_picture(to: &str) -> bool {
    let end = to.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    kit::trusted_host(to) && [".jpg", ".jpeg", ".png", ".webp", ".gif"].iter().any(|x| end.ends_with(x))
}

fn line(ui: &mut Ui, th: &Theme) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, c(th.line));
}

/// One of a row of links; the open one is underlined.
pub(super) fn tab(ui: &mut Ui, th: &Theme, name: &str, on: bool) -> egui::Response {
    let accent = if th.accent.contrast(th.panel) >= 3.0 { th.accent } else { th.text };
    let ink = c(if on { th.text } else { accent });
    let font = if on { bold(14.0) } else { regular(14.0) };
    let g = kit::one_line(ui.painter(), name, font, ink, ui.max_rect().width() - 4.0);
    let (rect, r) = ui.allocate_exact_size(g.size() + vec2(0.0, 9.0), Sense::click());
    let edge = if on { Some(c(th.accent)) } else { (r.hovered() || r.has_focus()).then_some(ink) };
    ui.painter().galley(rect.min + vec2(0.0, 3.0), g, ink);
    if let Some(edge) = edge {
        ui.painter().hline(rect.x_range(), rect.bottom() - 2.0, Stroke::new(if on { 2.0 } else { 1.0 }, edge));
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Link, true, on, name));
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}
